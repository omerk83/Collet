//! Slicing without a window: `orca-slicer --slice 0 ... model.3mf`, then reading the print
//! time and filament from what it wrote (ADR-0012, ADR-0043).
//!
//! Every run has a time limit: a slicer that hangs is stopped, never waited for.

use collet_core::process::hide_console;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::packed;
use crate::presets::{self, Kind};
use crate::{FLATPAK_ID, LaunchSpec, Launcher, SlicerInstall};

/// The sliced project OrcaSlicer is asked to write into the output folder.
const SLICED: &str = "sliced.gcode.3mf";
/// Where the slicer's own output goes, for the error message.
const LOG: &str = "slicer.log";
/// The slicer's account of the run, in the output folder.
const RESULT: &str = "result.json";

/// One slicing run.
#[derive(Debug, Clone)]
pub struct SliceRequest {
    /// The model to slice (3MF).
    pub model: PathBuf,
    /// A folder for what the slicer writes. It is emptied first.
    pub out_dir: PathBuf,
    /// Printer preset (`machine.json`); left out, a generic 250 mm printer. [`slice`] merges
    /// in what the preset inherits.
    pub machine: Option<PathBuf>,
    /// Process preset (`process.json`); left out, 0.2 mm layers.
    pub process: Option<PathBuf>,
    /// Filament preset (`filament.json`); left out, a generic PLA.
    pub filament: Option<PathBuf>,
    /// The slicer is stopped after this long.
    pub time_limit: Duration,
}

/// What slicing found. A value is `None` when the slicer's output did not say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SliceReport {
    /// Print time, seconds, all plates.
    pub time_s: Option<f64>,
    /// Filament weight, grams.
    pub filament_g: Option<f64>,
    /// Filament length, metres.
    pub filament_m: Option<f64>,
    /// Plates sliced.
    pub plates: usize,
}

/// Why slicing gave no numbers.
#[derive(Debug, thiserror::Error)]
pub enum SliceError {
    /// A file or folder could not be written or read.
    #[error("{0}")]
    Io(String),
    /// The process did not start.
    #[error("starting OrcaSlicer failed: {0}")]
    Start(String),
    /// A preset could not be read, or what it inherits was not found.
    #[error("{0}")]
    Preset(String),
    /// A preset builds on one that is in no profile file.
    #[error(
        "the {kind} preset `{preset}` is built on `{parent}`, which is not in your \
         OrcaSlicer's profiles. Open OrcaSlicer and check that printer or filament is still \
         installed"
    )]
    MissingParent {
        /// Printer, process or filament.
        kind: &'static str,
        /// The preset that was chosen.
        preset: String,
        /// The one it inherits from.
        parent: String,
    },
    /// It ran past the time limit and was stopped.
    #[error("OrcaSlicer did not finish in {0} s and was stopped")]
    TimedOut(u64),
    /// It ran and reported failure.
    #[error("OrcaSlicer could not slice the part: {reason}")]
    Failed {
        /// What it said, in words.
        reason: String,
    },
    /// It reported success but wrote nothing with a print time or a weight in it.
    #[error("OrcaSlicer finished but wrote no print time or filament amount in {0}")]
    NoResult(String),
}

/// The program and arguments of a slicing run.
pub fn slice_spec(install: &SlicerInstall, request: &SliceRequest) -> LaunchSpec {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    let program = match &install.launcher {
        Launcher::Executable(exe) => exe.clone(),
        Launcher::MacApp(bundle) => bundle.join("Contents/MacOS/OrcaSlicer"),
        Launcher::Flatpak => {
            // The sandbox must be able to see the files we pass.
            args.push("run".into());
            let mut share = |dir: &Path| {
                let mut arg = std::ffi::OsString::from("--filesystem=");
                arg.push(dir);
                args.push(arg);
            };
            share(&request.out_dir);
            let inputs = [&request.machine, &request.process, &request.filament];
            for file in std::iter::once(&request.model).chain(inputs.into_iter().flatten()) {
                if let Some(dir) = file.parent() {
                    share(dir);
                }
            }
            args.push(FLATPAK_ID.into());
            PathBuf::from("flatpak")
        }
    };
    args.extend(["--slice", "0", "--arrange", "1", "--orient", "0"].map(Into::into));
    let settings: Vec<&PathBuf> = [&request.machine, &request.process]
        .into_iter()
        .flatten()
        .collect();
    if !settings.is_empty() {
        let mut joined = std::ffi::OsString::new();
        for (i, file) in settings.iter().enumerate() {
            if i > 0 {
                joined.push(";");
            }
            joined.push(file);
        }
        args.push("--load-settings".into());
        args.push(joined);
    }
    if let Some(filament) = &request.filament {
        args.push("--load-filaments".into());
        args.push(filament.into());
    }
    args.push("--export-3mf".into());
    args.push(SLICED.into());
    args.push("--outputdir".into());
    args.push(request.out_dir.clone().into());
    args.push(request.model.clone().into());
    LaunchSpec { program, args }
}

/// Slices `request.model` with `install` and reads the result. Blocks until the slicer ends
/// or the time limit is reached.
///
/// The slicer runs in a temporary folder of its own, with its own data folder, and with
/// complete presets written there: it depends on nothing the user's OrcaSlicer has open and
/// leaves nothing behind outside `request.out_dir`.
pub fn slice(install: &SlicerInstall, request: &SliceRequest) -> Result<SliceReport, SliceError> {
    let io = |what: &Path, e: std::io::Error| SliceError::Io(format!("`{}`: {e}", what.display()));
    let absolute = |path: &Path| std::path::absolute(path).map_err(|e| io(path, e));
    let mut run = SliceRequest {
        model: absolute(&request.model)?,
        out_dir: absolute(&request.out_dir)?,
        ..request.clone()
    };
    if run.out_dir.exists() {
        std::fs::remove_dir_all(&run.out_dir).map_err(|e| io(&run.out_dir, e))?;
    }
    std::fs::create_dir_all(&run.out_dir).map_err(|e| io(&run.out_dir, e))?;

    // A Flatpak cannot see the system's temporary folder, so its work folder is in ours.
    let work = WorkDir::new(match install.launcher {
        Launcher::Flatpak => run.out_dir.join("work"),
        _ => unique_temp_dir(),
    })
    .map_err(|e| io(&run.out_dir, e))?;
    let data = work.0.join("data");
    let write = |kind: Kind, chosen: Option<&Path>| {
        let preset = match (presets::preset(install, kind, chosen), chosen) {
            // Packed profiles can only be read by OrcaSlicer itself.
            (Err(e @ SliceError::MissingParent { .. }), Some(file)) => {
                let file = absolute(file)?;
                let roots = presets::profile_roots(install, &file);
                if !packed::available(&roots) {
                    return Err(e);
                }
                return packed::stage(kind, &file, &roots, &data).map(Some);
            }
            (preset, _) => preset?,
        };
        let path = work.0.join(format!("{}.json", kind.key()));
        std::fs::write(&path, format!("{preset:#}")).map_err(|e| io(&path, e))?;
        Ok::<_, SliceError>(Some(path))
    };
    run.machine = write(Kind::Machine, request.machine.as_deref())?;
    run.process = write(Kind::Process, request.process.as_deref())?;
    run.filament = write(Kind::Filament, request.filament.as_deref())?;

    let log_path = run.out_dir.join(LOG);
    let log = File::create(&log_path).map_err(|e| io(&log_path, e))?;
    let log_too = log.try_clone().map_err(|e| io(&log_path, e))?;
    let mut spec = slice_spec(install, &run);
    // Before the model, which stays last.
    let at = spec.args.len() - 1;
    spec.args
        .splice(at..at, ["--datadir".into(), data.clone().into()]);
    let mut child = hide_console(&mut Command::new(&spec.program))
        .args(&spec.args)
        .current_dir(&work.0)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_too)
        .spawn()
        .map_err(|e| SliceError::Start(e.to_string()))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < run.time_limit => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                // Ends it; a failure means it already ended on its own.
                let _ = child.kill();
                let _ = child.wait();
                return Err(SliceError::TimedOut(run.time_limit.as_secs()));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(SliceError::Start(e.to_string()));
            }
        }
    };
    if !status.success() {
        return Err(SliceError::Failed {
            reason: reason(&run.out_dir, status.code(), &log_path),
        });
    }
    read_result(&run.out_dir).ok_or_else(|| SliceError::NoResult(run.out_dir.display().to_string()))
}

/// A folder that is removed when the run is over.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new(path: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        // What cannot be removed stays in the temporary folder.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn unique_temp_dir() -> PathBuf {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!(
        "collet-slice-{}-{nanos}-{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Why a run failed, in words: what `result.json` says, else what the exit code means, else
/// the end of the output.
fn reason(out_dir: &Path, code: Option<i32>, log: &Path) -> String {
    let result: Option<serde_json::Value> = std::fs::read(out_dir.join(RESULT))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let number = |v: &serde_json::Value| v.get("return_code").and_then(serde_json::Value::as_i64);
    // OrcaSlicer's codes are negative; Linux and macOS report them modulo 256.
    let code = result.as_ref().and_then(number).or_else(|| {
        code.map(|c| {
            let c = i64::from(c);
            if (128..256).contains(&c) { c - 256 } else { c }
        })
    });
    let said = result
        .as_ref()
        .and_then(|r| r.get("error_string"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "Success.");
    let known = code.and_then(|c| match c {
        -5 => Some("it could not read one of the presets"),
        -17 => Some("the process preset does not fit the printer preset"),
        -50 => Some("the part does not fit on the printer's bed"),
        -52 => Some("part of the model is over the edge of the printer's bed"),
        -100 => Some("slicing failed; try opening the part in OrcaSlicer to see why"),
        _ => None,
    });
    match (known, said) {
        (Some(known), Some(said)) => format!("{known}. OrcaSlicer says: {said}"),
        (Some(known), None) => known.to_owned(),
        (None, Some(said)) => said.to_owned(),
        (None, None) => format!(
            "it ended with code {}: {}",
            code.map_or_else(|| "unknown".to_owned(), |c| c.to_string()),
            tail(log)
        ),
    }
}

/// The last lines of the log, on one line.
fn tail(log: &Path) -> String {
    let bytes = std::fs::read(log).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(5)..].join(" | ")
}

/// The numbers in an output folder: the sliced 3MF's `slice_info.config`, and for what that
/// leaves out, the comments of the G-code files.
fn read_result(out_dir: &Path) -> Option<SliceReport> {
    let mut report = SliceReport::default();
    if let Ok(file) = File::open(out_dir.join(SLICED))
        && let Ok(mut archive) = zip::ZipArchive::new(file)
    {
        if let Some(text) = entry(&mut archive, "Metadata/slice_info.config") {
            report = parse_slice_info(&text);
        }
        if report.time_s.is_none() || report.filament_g.is_none() {
            let gcodes: Vec<String> = archive
                .file_names()
                .filter_map(Result::ok)
                .filter(|n| n.ends_with(".gcode"))
                .map(|n| n.into_owned())
                .collect();
            let texts: Vec<String> = gcodes
                .iter()
                .filter_map(|n| entry(&mut archive, n))
                .collect();
            fill(&mut report, &texts);
        }
    }
    if report.time_s.is_none() || report.filament_g.is_none() {
        let texts: Vec<String> = std::fs::read_dir(out_dir)
            .ok()?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "gcode"))
            .filter_map(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .collect();
        fill(&mut report, &texts);
    }
    (report.time_s.is_some() || report.filament_g.is_some()).then_some(report)
}

fn entry(archive: &mut zip::ZipArchive<File>, name: &str) -> Option<String> {
    let mut bytes = Vec::new();
    archive.by_name(name).ok()?.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Adds the G-code files' numbers to the values `report` does not have.
fn fill(report: &mut SliceReport, gcodes: &[String]) {
    let parsed: Vec<SliceReport> = gcodes.iter().map(|g| parse_gcode(g)).collect();
    let sum = |get: fn(&SliceReport) -> Option<f64>| {
        parsed
            .iter()
            .filter_map(get)
            .fold(None, |a: Option<f64>, v| Some(a.unwrap_or(0.0) + v))
    };
    report.time_s = report.time_s.or_else(|| sum(|r| r.time_s));
    report.filament_g = report.filament_g.or_else(|| sum(|r| r.filament_g));
    report.filament_m = report.filament_m.or_else(|| sum(|r| r.filament_m));
    report.plates = report.plates.max(gcodes.len());
}

/// The value of attribute `name` in one XML tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let rest = &tag[start..];
    rest.find('"').map(|end| &rest[..end])
}

/// Reads `Metadata/slice_info.config`: per plate, `prediction` (seconds), `weight` (grams)
/// and one `<filament used_m=".." used_g=".."/>` per filament. Summed over plates.
pub fn parse_slice_info(xml: &str) -> SliceReport {
    let mut report = SliceReport::default();
    let add = |total: &mut Option<f64>, text: Option<&str>| {
        if let Some(v) = text.and_then(|t| t.trim().parse::<f64>().ok())
            && v > 0.0
        {
            *total = Some(total.unwrap_or(0.0) + v);
        }
    };
    let mut used_g = None;
    for tag in xml.split('<') {
        if tag.starts_with("plate>") {
            report.plates += 1;
        } else if tag.starts_with("metadata ") {
            match attribute(tag, "key") {
                Some("prediction") => add(&mut report.time_s, attribute(tag, "value")),
                Some("weight") => add(&mut report.filament_g, attribute(tag, "value")),
                _ => {}
            }
        } else if tag.starts_with("filament ") {
            add(&mut report.filament_m, attribute(tag, "used_m"));
            add(&mut used_g, attribute(tag, "used_g"));
        }
    }
    report.filament_g = report.filament_g.or(used_g);
    report
}

/// `1d 2h 3m 4s` as seconds.
fn duration_seconds(text: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut seen = false;
    for word in text.split_whitespace() {
        let (number, unit) = word.split_at(word.len().checked_sub(1)?);
        let factor = match unit {
            "d" => 86_400.0,
            "h" => 3600.0,
            "m" => 60.0,
            "s" => 1.0,
            _ => return None,
        };
        total += number.parse::<f64>().ok()? * factor;
        seen = true;
    }
    seen.then_some(total)
}

/// Reads the summary comments of a G-code file.
pub fn parse_gcode(text: &str) -> SliceReport {
    let mut report = SliceReport {
        plates: 1,
        ..SliceReport::default()
    };
    // Several filaments are listed as `1.2, 3.4`.
    let total = |value: &str| {
        value
            .split(',')
            .map(|v| v.trim().parse::<f64>().ok())
            .try_fold(0.0, |a, v| v.map(|v| a + v))
    };
    for line in text.lines().filter_map(|l| l.trim().strip_prefix(';')) {
        // Bambu style puts two values on a line: `model printing time: ..; total estimated
        // time: ..`.
        for part in line.split(';') {
            let part = part.trim();
            if let Some(v) = part
                .strip_prefix("total estimated time:")
                .or_else(|| part.strip_prefix("estimated printing time (normal mode) ="))
            {
                report.time_s = duration_seconds(v).or(report.time_s);
            } else if let Some(v) = part
                .strip_prefix("total filament used [g] =")
                .or_else(|| part.strip_prefix("filament used [g] ="))
            {
                report.filament_g = total(v).or(report.filament_g);
            } else if let Some(v) = part.strip_prefix("filament used [mm] =") {
                report.filament_m = total(v).map(|mm| mm / 1000.0).or(report.filament_m);
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(dir: &Path) -> SliceRequest {
        SliceRequest {
            model: dir.join("part.3mf"),
            out_dir: dir.join("out"),
            machine: Some(dir.join("m.json")),
            process: Some(dir.join("p.json")),
            filament: Some(dir.join("f.json")),
            time_limit: Duration::from_secs(20),
        }
    }

    #[test]
    fn the_command_line_has_the_settings_and_ends_with_the_model() {
        let install = SlicerInstall {
            launcher: Launcher::Executable("/x/orca".into()),
            location: "/x/orca".into(),
        };
        let spec = slice_spec(&install, &request(Path::new("/w")));
        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(
            args,
            [
                "--slice",
                "0",
                "--arrange",
                "1",
                "--orient",
                "0",
                "--load-settings",
                "/w/m.json;/w/p.json",
                "--load-filaments",
                "/w/f.json",
                "--export-3mf",
                "sliced.gcode.3mf",
                "--outputdir",
                "/w/out",
                "/w/part.3mf",
            ]
        );
    }

    #[test]
    fn slice_info_sums_the_plates() {
        let xml = r#"<config><plate><metadata key="prediction" value="3600"/>
            <metadata key="weight" value="12.5"/>
            <filament id="1" used_m="4.0" used_g="12.5"/></plate>
            <plate><metadata key="prediction" value="60"/>
            <filament id="1" used_m="1.0" used_g="3.0"/></plate></config>"#;
        let r = parse_slice_info(xml);
        assert_eq!(r.plates, 2);
        assert_eq!(r.time_s, Some(3660.0));
        assert_eq!(r.filament_g, Some(12.5));
        assert_eq!(r.filament_m, Some(5.0));
    }

    /// OrcaSlicer compresses the sliced 3MF; reading it needs more than stored entries.
    #[test]
    fn a_compressed_sliced_3mf_is_read() {
        use std::io::Write as _;
        let dir = std::env::temp_dir().join(format!("collet-sliced-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let mut zip = zip::ZipWriter::new(File::create(dir.join(SLICED)).expect("file"));
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("Metadata/slice_info.config", deflated)
            .expect("entry");
        zip.write_all(
            br#"<config><plate><metadata key="prediction" value="90"/></plate></config>"#,
        )
        .expect("written");
        zip.start_file("Metadata/plate_1.gcode", deflated)
            .expect("entry");
        zip.write_all(b"; total filament used [g] = 2.5\n")
            .expect("written");
        zip.finish().expect("closed");
        let report = read_result(&dir).expect("read");
        assert_eq!(report.time_s, Some(90.0));
        assert_eq!(report.filament_g, Some(2.5));
    }

    #[test]
    fn gcode_comments_of_both_styles() {
        let a = parse_gcode(
            "G1 X0\n; filament used [mm] = 1500.00, 500\n; total filament used [g] = 6.1\n\
             ; estimated printing time (normal mode) = 1h 2m 3s\n",
        );
        assert_eq!(a.time_s, Some(3723.0));
        assert_eq!(a.filament_g, Some(6.1));
        assert_eq!(a.filament_m, Some(2.0));
        let b = parse_gcode("; model printing time: 50m 0s; total estimated time: 1d 0h 0m 5s\n");
        assert_eq!(b.time_s, Some(86_405.0));
        assert_eq!(parse_gcode("; nothing").time_s, None);
    }

    /// A run with no presets chosen, so that no preset file is read.
    #[cfg(unix)]
    fn bare(dir: &Path) -> SliceRequest {
        SliceRequest {
            machine: None,
            process: None,
            filament: None,
            ..request(dir)
        }
    }

    /// A stand-in slicer written as a shell script (not on Windows).
    #[cfg(unix)]
    fn fake(dir: &Path, script: &str) -> SlicerInstall {
        use std::os::unix::fs::PermissionsExt;
        let exe = dir.join("orca");
        std::fs::write(&exe, format!("#!/bin/sh\n{script}\n")).expect("script");
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).expect("mode");
        SlicerInstall {
            launcher: Launcher::Executable(exe.clone()),
            location: exe,
        }
    }

    #[cfg(unix)]
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("collet-slice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    // One test for the three runs: starting a freshly written script while another thread
    // forks can fail with "text file busy".
    #[cfg(unix)]
    #[test]
    fn a_run_reads_the_output_reports_a_failure_and_stops_a_hang() {
        let dir = folder("ok");
        // The output folder is the argument before the model.
        let script = "prev=; for a in \"$@\"; do [ \"$prev\" = --outputdir ] && out=$a; prev=$a; done\n\
                      echo '; total estimated time: 2m 5s' > \"$out/plate_1.gcode\"";
        let report = slice(&fake(&dir, script), &bare(&dir)).expect("sliced");
        assert_eq!(report.time_s, Some(125.0));

        let dir = folder("fail");
        let e = slice(&fake(&dir, "echo no printer profile; exit 3"), &bare(&dir));
        assert!(matches!(&e, Err(SliceError::Failed { reason }) if reason.contains("no printer")));

        // What the slicer writes about its own failure is passed on.
        let dir = folder("result");
        let said = "prev=; for a in \"$@\"; do [ \"$prev\" = --outputdir ] && out=$a; prev=$a; done\n\
                    echo '{\"error_string\":\"Too tall.\",\"return_code\":-50}' > \"$out/result.json\"; exit 206";
        let e = slice(&fake(&dir, said), &bare(&dir)).expect_err("fails");
        assert_eq!(
            e.to_string(),
            "OrcaSlicer could not slice the part: the part does not fit on the printer's bed. \
             OrcaSlicer says: Too tall."
        );

        let dir = folder("hang");
        let mut hang = bare(&dir);
        hang.time_limit = Duration::from_millis(300);
        let started = Instant::now();
        let e = slice(&fake(&dir, "exec sleep 30"), &hang);
        assert!(matches!(e, Err(SliceError::TimedOut(_))));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
