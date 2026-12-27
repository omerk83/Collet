//! Sending a part to a slicer (ADR-0012): find OrcaSlicer, start it with a 3MF file, or say
//! that it is already open and the file only needs to be reloaded.
//!
//! Process level only. Nothing of OrcaSlicer is linked, copied or shipped (CLAUDE.md): this
//! crate looks for an executable the user installed and runs it with a file name.
//!
//! Detection is a pure function of a [`Search`] (the folders and variables of a computer), so
//! tests give it fake install trees; [`Search::from_system`] fills one from the real machine.

use std::path::{Path, PathBuf};
use std::process::Command;

use collet_core::process::hide_console;

mod headless;
mod packed;
mod presets;
pub use headless::{
    SliceError, SliceReport, SliceRequest, parse_gcode, parse_slice_info, slice, slice_spec,
};

/// The operating systems with their own places to look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Windows: Program Files, `%LOCALAPPDATA%\Programs`, the uninstall registry.
    Windows,
    /// macOS: `/Applications` and `~/Applications`.
    MacOs,
    /// Linux: `PATH`, AppImages, Flatpak.
    Linux,
}

impl Platform {
    /// The platform this program runs on.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Where to look: everything detection reads about the computer.
#[derive(Debug, Clone)]
pub struct Search {
    /// The operating system.
    pub platform: Platform,
    /// The folders of `PATH`.
    pub path: Vec<PathBuf>,
    /// The user's home folder.
    pub home: Option<PathBuf>,
    /// Windows: `%ProgramFiles%`, `%ProgramFiles(x86)%` and `%LOCALAPPDATA%\Programs`.
    pub program_dirs: Vec<PathBuf>,
    /// Windows: install folders the uninstall registry names.
    pub registry_dirs: Vec<PathBuf>,
    /// macOS: the folders that hold `.app` bundles.
    pub application_dirs: Vec<PathBuf>,
    /// Linux: the roots of Flatpak installations (system and user).
    pub flatpak_roots: Vec<PathBuf>,
}

impl Search {
    /// An empty search for `platform`: it finds nothing.
    pub fn empty(platform: Platform) -> Self {
        Self {
            platform,
            path: Vec::new(),
            home: None,
            program_dirs: Vec::new(),
            registry_dirs: Vec::new(),
            application_dirs: Vec::new(),
            flatpak_roots: Vec::new(),
        }
    }

    /// The search for the computer this program runs on.
    pub fn from_system() -> Self {
        let platform = Platform::current();
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let mut search = Self::empty(platform);
        search.path = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        search.home = var("HOME").or_else(|| var("USERPROFILE"));
        match platform {
            Platform::Windows => {
                search.program_dirs.extend(var("ProgramFiles"));
                search.program_dirs.extend(var("ProgramFiles(x86)"));
                search
                    .program_dirs
                    .extend(var("LOCALAPPDATA").map(|d| d.join("Programs")));
                search.registry_dirs = registry_install_dirs();
            }
            Platform::MacOs => {
                search.application_dirs.push(PathBuf::from("/Applications"));
                search
                    .application_dirs
                    .extend(search.home.as_ref().map(|h| h.join("Applications")));
            }
            Platform::Linux => {
                search.flatpak_roots.push(PathBuf::from("/var/lib/flatpak"));
                search
                    .flatpak_roots
                    .extend(search.home.as_ref().map(|h| h.join(".local/share/flatpak")));
            }
        }
        search
    }
}

/// The install folders that Windows' uninstall list names for OrcaSlicer. Asks `reg.exe`
/// so that no registry library is needed; any failure is "found nothing".
fn registry_install_dirs() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let mut dirs = Vec::new();
    for root in [
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        let Ok(out) = hide_console(&mut Command::new("reg"))
            .args(["query", root, "/s", "/f", "OrcaSlicer", "/d"])
            .output()
        else {
            continue;
        };
        dirs.extend(parse_reg_install_locations(&String::from_utf8_lossy(
            &out.stdout,
        )));
    }
    dirs
}

/// The `InstallLocation` values in the output of `reg query`.
pub fn parse_reg_install_locations(output: &str) -> Vec<PathBuf> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix("InstallLocation")?;
            let value = rest.trim_start().strip_prefix("REG_SZ")?.trim();
            (!value.is_empty()).then(|| PathBuf::from(value))
        })
        .collect()
}

/// How an installed OrcaSlicer is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launcher {
    /// Run this file with the 3MF as its argument.
    Executable(PathBuf),
    /// macOS: `open -a <bundle> <file>`, which reuses a running instance.
    MacApp(PathBuf),
    /// Linux: `flatpak run --file-forwarding <id> @@ <file> @@`.
    Flatpak,
}

/// One OrcaSlicer the search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlicerInstall {
    /// How to start it.
    pub launcher: Launcher,
    /// The file or folder it was found at, for showing to the person.
    pub location: PathBuf,
}

/// The Flatpak application id of OrcaSlicer.
pub const FLATPAK_ID: &str = "io.github.softfever.OrcaSlicer";

fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Every OrcaSlicer `search` finds, best first (a normal install before a Flatpak).
pub fn detect(search: &Search) -> Vec<SlicerInstall> {
    let mut found: Vec<SlicerInstall> = Vec::new();
    let mut add = |launcher: Launcher, location: PathBuf| {
        if !found.iter().any(|f| f.launcher == launcher) {
            found.push(SlicerInstall { launcher, location });
        }
    };
    match search.platform {
        Platform::Windows => {
            let mut dirs: Vec<PathBuf> = search
                .program_dirs
                .iter()
                .map(|d| d.join("OrcaSlicer"))
                .collect();
            dirs.extend(search.registry_dirs.iter().cloned());
            for dir in dirs {
                let exe = dir.join("orca-slicer.exe");
                if is_file(&exe) {
                    add(Launcher::Executable(exe.clone()), exe);
                }
            }
            for dir in &search.path {
                let exe = dir.join("orca-slicer.exe");
                if is_file(&exe) {
                    add(Launcher::Executable(exe.clone()), exe);
                }
            }
        }
        Platform::MacOs => {
            for dir in &search.application_dirs {
                let bundle = dir.join("OrcaSlicer.app");
                if bundle.join("Contents/MacOS/OrcaSlicer").is_file() {
                    add(Launcher::MacApp(bundle.clone()), bundle);
                }
            }
        }
        Platform::Linux => {
            for dir in &search.path {
                for name in ["orca-slicer", "OrcaSlicer"] {
                    let exe = dir.join(name);
                    if is_file(&exe) {
                        add(Launcher::Executable(exe.clone()), exe);
                    }
                }
            }
            // AppImages people keep in their home folder.
            if let Some(home) = &search.home {
                for dir in [home.clone(), home.join("Applications"), home.join("bin")] {
                    let Ok(entries) = std::fs::read_dir(&dir) else {
                        continue;
                    };
                    let mut images: Vec<PathBuf> = entries
                        .filter_map(Result::ok)
                        .map(|e| e.path())
                        .filter(|p| {
                            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                                n.starts_with("OrcaSlicer") && n.ends_with(".AppImage")
                            })
                        })
                        .collect();
                    images.sort();
                    for image in images {
                        add(Launcher::Executable(image.clone()), image);
                    }
                }
            }
            for root in &search.flatpak_roots {
                let app = root.join("app").join(FLATPAK_ID);
                if app.is_dir() {
                    add(Launcher::Flatpak, app);
                }
            }
        }
    }
    found
}

/// The program and arguments that start `install` with `file`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    /// The program to run.
    pub program: PathBuf,
    /// Its arguments, the file among them.
    pub args: Vec<std::ffi::OsString>,
}

/// How to start `install` with `file`.
pub fn launch_spec(install: &SlicerInstall, file: &Path) -> LaunchSpec {
    match &install.launcher {
        Launcher::Executable(exe) => LaunchSpec {
            program: exe.clone(),
            args: vec![file.as_os_str().to_owned()],
        },
        Launcher::MacApp(bundle) => LaunchSpec {
            program: PathBuf::from("open"),
            args: vec![
                "-a".into(),
                bundle.as_os_str().to_owned(),
                file.as_os_str().to_owned(),
            ],
        },
        Launcher::Flatpak => LaunchSpec {
            program: PathBuf::from("flatpak"),
            args: vec![
                "run".into(),
                "--file-forwarding".into(),
                FLATPAK_ID.into(),
                "@@".into(),
                file.as_os_str().to_owned(),
                "@@".into(),
            ],
        },
    }
}

/// Why OrcaSlicer could not be started.
#[derive(Debug, thiserror::Error)]
pub enum SlicerError {
    /// Detection found nothing.
    #[error("OrcaSlicer was not found on this computer; install it from orcaslicer.com")]
    NotFound,
    /// The process did not start.
    #[error("starting OrcaSlicer failed: {0}")]
    Start(String),
}

/// Starts `install` with `file` and returns at once; OrcaSlicer keeps running on its own.
pub fn launch(install: &SlicerInstall, file: &Path) -> Result<(), SlicerError> {
    let spec = launch_spec(install, file);
    hide_console(&mut Command::new(&spec.program))
        .args(&spec.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| SlicerError::Start(e.to_string()))
}

/// True if an OrcaSlicer process is running. Asks the system's own process tools; if they
/// are missing, the answer is "no" and the file is simply opened again.
pub fn is_running() -> bool {
    let out = if cfg!(windows) {
        hide_console(&mut Command::new("tasklist"))
            .args(["/FI", "IMAGENAME eq orca-slicer.exe", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase())
            .map(|text| text.contains("orca-slicer.exe"))
    } else {
        // `-x` matches the whole process name; the binary is `orca-slicer` or `OrcaSlicer`.
        let one = |name: &str| {
            Command::new("pgrep")
                .args(["-x", name])
                .output()
                .map(|o| o.status.success())
        };
        one("orca-slicer").and_then(|a| Ok(a || one("OrcaSlicer")?))
    };
    out.unwrap_or(false)
}

/// What to do after the file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Start OrcaSlicer with the file (first send, or OrcaSlicer was closed).
    Launch,
    /// OrcaSlicer is open and has this file: the person reloads it there.
    ReloadInSlicer,
}

/// The step for a send: `existed` if the file was there before this send, `running` if
/// OrcaSlicer is open. A re-send into an open OrcaSlicer only overwrites the file.
pub fn step(existed: bool, running: bool) -> Step {
    if existed && running {
        Step::ReloadInSlicer
    } else {
        Step::Launch
    }
}

/// What the person is told after a re-send into an open OrcaSlicer.
pub const RELOAD_HINT: &str = "Updated the file. In OrcaSlicer, right-click the model and choose \
     \"Reload from disk\". Paint-on supports and seams may be lost where the mesh changed.";

/// The file name for a part: its name with characters no file system accepts replaced, and
/// `.3mf` after it. Never empty, never ends in a dot or space before the extension.
pub fn file_name(part_name: &str) -> String {
    file_name_with(part_name, "3mf")
}

/// [`file_name`] with another extension (`step`, `3mf`), without the dot.
pub fn file_name_with(part_name: &str, extension: &str) -> String {
    let mut stem: String = part_name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    stem = stem.trim().trim_end_matches('.').trim().to_owned();
    if stem.is_empty() {
        stem = "part".to_owned();
    }
    // Windows reserved device names.
    let upper = stem.to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str())
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit()));
    if reserved {
        stem.push('_');
    }
    format!("{stem}.{extension}")
}

/// The fixed path of a part's slicer file: `<base>/.collet/slicer/<part>.3mf`.
pub fn slicer_path(base: &Path, part_name: &str) -> PathBuf {
    slicer_path_with(base, part_name, "3mf")
}

/// [`slicer_path`] with another extension: `<base>/.collet/slicer/<part>.step`.
pub fn slicer_path_with(base: &Path, part_name: &str, extension: &str) -> PathBuf {
    base.join(".collet")
        .join("slicer")
        .join(file_name_with(part_name, extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("collet-slicer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(path, b"x").expect("file");
    }

    #[test]
    fn windows_finds_program_files_local_app_data_and_registry() {
        let root = tree("win");
        let mut s = Search::empty(Platform::Windows);
        s.program_dirs = vec![root.join("Program Files"), root.join("Local/Programs")];
        s.registry_dirs = vec![root.join("D/Custom")];
        assert!(detect(&s).is_empty());
        touch(&root.join("Program Files/OrcaSlicer/orca-slicer.exe"));
        touch(&root.join("D/Custom/orca-slicer.exe"));
        let found = detect(&s);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].launcher,
            Launcher::Executable(root.join("Program Files/OrcaSlicer/orca-slicer.exe"))
        );
    }

    #[test]
    fn a_folder_without_the_executable_is_not_an_install() {
        let root = tree("win-empty");
        std::fs::create_dir_all(root.join("Program Files/OrcaSlicer")).expect("dir");
        let mut s = Search::empty(Platform::Windows);
        s.program_dirs = vec![root.join("Program Files")];
        assert!(detect(&s).is_empty());
    }

    #[test]
    fn macos_finds_the_bundle_in_either_applications_folder() {
        let root = tree("mac");
        let mut s = Search::empty(Platform::MacOs);
        s.application_dirs = vec![root.join("Applications"), root.join("home/Applications")];
        touch(&root.join("home/Applications/OrcaSlicer.app/Contents/MacOS/OrcaSlicer"));
        let found = detect(&s);
        assert_eq!(
            found[0].launcher,
            Launcher::MacApp(root.join("home/Applications/OrcaSlicer.app"))
        );
        let spec = launch_spec(&found[0], Path::new("/tmp/a.3mf"));
        assert_eq!(spec.program, PathBuf::from("open"));
        assert_eq!(spec.args.len(), 3);
    }

    #[test]
    fn linux_finds_path_appimage_and_flatpak_in_that_order() {
        let root = tree("linux");
        let mut s = Search::empty(Platform::Linux);
        s.path = vec![root.join("bin")];
        s.home = Some(root.join("home"));
        s.flatpak_roots = vec![root.join("flatpak")];
        touch(&root.join("bin/orca-slicer"));
        touch(&root.join("home/Applications/OrcaSlicer_Linux_V2.AppImage"));
        touch(&root.join("home/Applications/Other.AppImage"));
        std::fs::create_dir_all(root.join("flatpak/app").join(FLATPAK_ID)).expect("dir");
        let found = detect(&s);
        assert_eq!(found.len(), 3);
        assert_eq!(
            found[0].launcher,
            Launcher::Executable(root.join("bin/orca-slicer"))
        );
        assert_eq!(found[2].launcher, Launcher::Flatpak);
        let spec = launch_spec(&found[2], Path::new("/tmp/a.3mf"));
        assert_eq!(spec.program, PathBuf::from("flatpak"));
        assert_eq!(spec.args[3], std::ffi::OsString::from("@@"));
    }

    #[test]
    fn nothing_installed_finds_nothing() {
        for platform in [Platform::Windows, Platform::MacOs, Platform::Linux] {
            assert!(detect(&Search::empty(platform)).is_empty());
        }
    }

    #[test]
    fn registry_output_gives_install_locations() {
        let out = "HKEY_LOCAL_MACHINE\\SOFTWARE\\...\\OrcaSlicer\r\n    DisplayName    REG_SZ    OrcaSlicer\r\n    InstallLocation    REG_SZ    C:\\Apps\\OrcaSlicer\r\n";
        assert_eq!(
            parse_reg_install_locations(out),
            vec![PathBuf::from(r"C:\Apps\OrcaSlicer")]
        );
        assert!(parse_reg_install_locations("nothing").is_empty());
    }

    #[test]
    fn executable_launch_passes_the_file() {
        let install = SlicerInstall {
            launcher: Launcher::Executable(PathBuf::from("/x/orca")),
            location: PathBuf::from("/x/orca"),
        };
        let spec = launch_spec(&install, Path::new("/p/a.3mf"));
        assert_eq!(spec.program, PathBuf::from("/x/orca"));
        assert_eq!(spec.args, vec![std::ffi::OsString::from("/p/a.3mf")]);
    }

    #[test]
    fn a_resend_into_an_open_slicer_does_not_launch_again() {
        assert_eq!(step(false, false), Step::Launch);
        assert_eq!(step(false, true), Step::Launch);
        assert_eq!(step(true, false), Step::Launch);
        assert_eq!(step(true, true), Step::ReloadInSlicer);
    }

    #[test]
    fn file_names_are_safe_and_stable() {
        assert_eq!(file_name("Bracket"), "Bracket.3mf");
        assert_eq!(file_name("a/b:c"), "a_b_c.3mf");
        assert_eq!(file_name("  "), "part.3mf");
        assert_eq!(file_name("CON"), "CON_.3mf");
        assert_eq!(file_name("x."), "x.3mf");
        assert_eq!(
            slicer_path(Path::new("/p"), "Bracket"),
            Path::new("/p/.collet/slicer/Bracket.3mf")
        );
    }

    #[test]
    fn launching_a_missing_program_reports_it() {
        let install = SlicerInstall {
            launcher: Launcher::Executable(PathBuf::from("/definitely/not/here")),
            location: PathBuf::new(),
        };
        assert!(matches!(
            launch(&install, Path::new("a.3mf")),
            Err(SlicerError::Start(_))
        ));
    }
}
