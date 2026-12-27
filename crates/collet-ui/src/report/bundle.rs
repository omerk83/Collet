//! The report as a file: one zip the person can open and read, and the text of the issue.
//! Nothing here sends anything.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

/// Folders of a project that are never part of a report: local state, history and builds.
const SKIPPED_FOLDERS: [&str; 3] = [".collet", ".git", "target"];
/// The files a report takes from a project folder, by ending: what Collet itself writes and
/// reads. Anything else a person keeps beside them (keys, spreadsheets, notes) stays.
const PROJECT_ENDINGS: [&str; 8] = [
    "json",
    "ts",
    "step",
    "stp",
    "colletprt",
    "colletasm",
    "colletdrw",
    "colletfmt",
];
/// Names that say a file holds a secret, whatever its ending.
const SECRET_NAMES: [&str; 3] = ["secret", "credential", "password"];
/// A file bigger than this is left out and named in the report.
const MAX_FILE: u64 = 20 * 1024 * 1024;
/// The project files of one report together.
const MAX_TOTAL: u64 = 100 * 1024 * 1024;

/// What the report is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    /// Something is broken.
    Bug,
    /// Something to add or change.
    Idea,
    /// A modelling operation the kernel could not do.
    KernelLimit,
}

impl Kind {
    /// Every kind, in the order the list shows them.
    pub const ALL: [Kind; 3] = [Kind::Bug, Kind::Idea, Kind::KernelLimit];

    /// As the person reads it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Bug => "Bug",
            Kind::Idea => "Idea",
            Kind::KernelLimit => "Kernel limit",
        }
    }

    /// The label the issue gets.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Bug => "bug",
            Kind::Idea => "idea",
            Kind::KernelLimit => "kernel-limit",
        }
    }
}

/// Where and with what the report was made.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// Collet's version.
    pub version: String,
    /// The kernel the project builds with.
    pub kernel: Option<String>,
    /// The operating system.
    pub os: String,
    /// The last problem the problem dialog told, if any.
    pub last_problem: Option<String>,
    /// The project's name, if one is open.
    pub project: Option<String>,
}

impl Environment {
    /// What this build knows about itself; the caller adds the kernel and the project.
    pub fn here() -> Environment {
        Environment {
            version: crate::BUILD.to_owned(),
            os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            ..Environment::default()
        }
    }
}

/// Everything the person wrote and drew.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// The title of the issue.
    pub kind: Kind,
    /// What the person wrote.
    pub title: String,
    /// The text of each pin.
    pub description: String,
    /// The text of each pin, in order; the picture numbers them from 1.
    pub pins: Vec<String>,
    /// The screenshot with the marks drawn in, as a PNG.
    pub annotated: Vec<u8>,
    /// The screenshot as it was, as a PNG.
    pub original: Vec<u8>,
    /// The project folder, if one is open.
    pub project: Option<PathBuf>,
    /// The screenshot with the marks, as a PNG.
    pub environment: Environment,
}

/// A project file that goes into the zip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    /// Its path inside the project, with `/`.
    pub name: String,
    /// Its path inside the project, with `/`.
    pub path: PathBuf,
    /// Where it is on disk.
    pub size: u64,
}

/// What a project folder contributes: its files, and the ones left out for size.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    /// The files that go into the zip.
    pub kept: Vec<ProjectFile>,
    /// Files left out for size.
    pub left_out: Vec<String>,
}

impl Files {
    /// The bytes of the kept files.
    pub fn bytes(&self) -> u64 {
        self.kept.iter().map(|f| f.size).sum()
    }
}

/// The files of a project folder that a report carries, in a fixed order.
pub fn project_files(folder: &Path) -> Files {
    let mut files = Files::default();
    if folder.is_file() {
        // A part file (`.colletprt`) is itself the project.
        if let (Some(name), Ok(meta)) = (folder.file_name(), folder.metadata()) {
            files.kept.push(ProjectFile {
                name: name.to_string_lossy().into_owned(),
                path: folder.to_owned(),
                size: meta.len(),
            });
        }
        return files;
    }
    walk(folder, "", &mut files);
    files.kept.sort_by(|a, b| a.name.cmp(&b.name));
    files.left_out.sort();
    files
}

fn walk(folder: &Path, prefix: &str, files: &mut Files) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let inner = format!("{prefix}{name}");
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if !SKIPPED_FOLDERS.contains(&name.as_str()) {
                walk(&entry.path(), &format!("{inner}/"), files);
            }
        } else if kind.is_file() {
            // A file that holds a secret by its name never goes into a report.
            let lower = name.to_ascii_lowercase();
            let ours = Path::new(&lower)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| PROJECT_ENDINGS.contains(&e));
            if !ours || SECRET_NAMES.iter().any(|word| lower.contains(word)) {
                continue;
            }
            let size = entry.metadata().map_or(0, |m| m.len());
            if size > MAX_FILE || files.bytes() + size > MAX_TOTAL {
                files.left_out.push(inner);
            } else {
                files.kept.push(ProjectFile {
                    name: inner,
                    path: entry.path(),
                    size,
                });
            }
        }
    }
}

/// The report's text: what the person wrote and what we need to reproduce it.
pub fn markdown(report: &Report, files: Option<&Files>) -> String {
    let mut text = format!("# {}\n\n", or(&report.title, "(no title)"));
    text.push_str(&format!("Kind: {}\n\n", report.kind.name()));
    text.push_str(&format!(
        "{}\n\n",
        or(&report.description, "(no description)")
    ));
    if !report.pins.is_empty() {
        text.push_str("## Pins in the picture\n\n");
        for (i, pin) in report.pins.iter().enumerate() {
            text.push_str(&format!("{}. {}\n", i + 1, or(pin, "(no text)")));
        }
        text.push('\n');
    }
    let env = &report.environment;
    text.push_str("## Where\n\n");
    text.push_str(&format!("- Collet {}\n- {}\n", env.version, env.os));
    if let Some(kernel) = &env.kernel {
        text.push_str(&format!("- Kernel: {kernel}\n"));
    }
    if let Some(project) = &env.project {
        text.push_str(&format!("- Project: {project}\n"));
    }
    if let Some(problem) = &env.last_problem {
        text.push_str(&format!(
            "\n## Last problem the window showed\n\n{problem}\n"
        ));
    }
    text.push_str("\n## Files\n\n- screenshot.png (with the marks), screenshot-original.png\n");
    match files {
        Some(files) => {
            text.push_str(&format!(
                "- project/: {} files, {} KB\n",
                files.kept.len(),
                files.bytes() / 1024
            ));
            for name in &files.left_out {
                text.push_str(&format!("- left out for size: {name}\n"));
            }
        }
        None => text.push_str("- The project files were not included.\n"),
    }
    text
}

fn or<'a>(text: &'a str, otherwise: &'a str) -> &'a str {
    if text.trim().is_empty() {
        otherwise
    } else {
        text.trim()
    }
}

/// Writes the zip and says which project files went in.
pub fn write_zip(path: &Path, report: &Report, include_project: bool) -> Result<Files, String> {
    let (bytes, files) = zip_bytes(report, include_project)?;
    std::fs::write(path, bytes.as_slice())
        .map_err(|e| format!("saving {}: {e}", path.display()))?;
    Ok(files)
}

/// The zip's bytes and which project files went in.
pub fn zip_bytes(report: &Report, include_project: bool) -> Result<(Vec<u8>, Files), String> {
    let files = match (&report.project, include_project) {
        (Some(folder), true) => Some(project_files(folder)),
        _ => None,
    };
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let failed = |e: &dyn std::fmt::Display| format!("writing the report: {e}");
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut add = |name: &str, bytes: &[u8]| -> Result<(), String> {
        zip.start_file(name, options).map_err(|e| failed(&e))?;
        zip.write_all(bytes).map_err(|e| failed(&e))
    };
    add("report.md", markdown(report, files.as_ref()).as_bytes())?;
    add("screenshot.png", &report.annotated)?;
    add("screenshot-original.png", &report.original)?;
    if let Some(files) = &files {
        for file in &files.kept {
            // A file that changed or vanished since the walk is skipped, not fatal.
            if let Ok(bytes) = std::fs::read(&file.path) {
                add(&format!("project/{}", file.name), &bytes)?;
            }
        }
    }
    let bytes = zip.finish().map_err(|e| failed(&e))?.into_inner();
    Ok((bytes, files.unwrap_or_default()))
}

/// Who and where the person is, as far as the system says: what a public report must not show.
#[derive(Debug, Clone, Default)]
pub struct Identity {
    /// The account name.
    pub user: String,
    /// The home folder.
    pub home: String,
    /// The computer's name.
    pub machine: String,
}

impl Identity {
    /// Read from the environment of this process.
    pub fn here() -> Identity {
        let var = |names: &[&str]| {
            names
                .iter()
                .find_map(|n| std::env::var(n).ok())
                .unwrap_or_default()
        };
        Identity {
            user: var(&["USERNAME", "USER", "LOGNAME"]),
            home: var(&["USERPROFILE", "HOME"]),
            machine: var(&["COMPUTERNAME", "HOSTNAME"]),
        }
    }
}

/// `text` without the person's home folder, account name or computer name. Folder separators
/// are matched either way round, and the longer thing first (the machine `DESKTOP-JDOE`
/// before the user `jdoe`), so `C:\Users\jdoe\x` becomes
/// `<home>\x` and not `C:\Users\<user>\x`.
pub fn scrub(text: &str, who: &Identity) -> String {
    let mut text = text.to_owned();
    let home = who.home.trim_end_matches(['/', '\\']);
    for (secret, shown) in [
        (home, "<home>"),
        (&who.machine, "<machine>"),
        (&who.user, "<user>"),
    ] {
        if secret.len() < 3 {
            continue;
        }
        let flipped = if secret.contains('\\') {
            secret.replace('\\', "/")
        } else {
            secret.replace('/', "\\")
        };
        for variant in [secret.to_owned(), flipped] {
            text = replace_ignoring_case(&text, &variant, shown);
        }
    }
    text
}

fn replace_ignoring_case(text: &str, find: &str, with: &str) -> String {
    let (lower, needle) = (text.to_lowercase(), find.to_lowercase());
    // Lower-casing can change a character's length; then fall back to an exact match.
    if lower.len() != text.len() {
        return text.replace(find, with);
    }
    let mut out = String::new();
    let mut at = 0;
    while let Some(found) = lower[at..].find(&needle) {
        out.push_str(&text[at..at + found]);
        out.push_str(with);
        at += found + needle.len();
    }
    out.push_str(&text[at..]);
    out
}

impl Report {
    /// The same report with the person's identity taken out of every text, for a public
    /// issue. The screenshot cannot be scrubbed; the project is not part of a public report.
    pub fn scrubbed(&self, who: &Identity) -> Report {
        let clean = |t: &str| scrub(t, who);
        Report {
            title: clean(&self.title),
            description: clean(&self.description),
            pins: self.pins.iter().map(|p| clean(p)).collect(),
            project: None,
            environment: Environment {
                last_problem: self.environment.last_problem.as_deref().map(clean),
                project: None,
                ..self.environment.clone()
            },
            ..self.clone()
        }
    }
}

/// The issue's title.
pub fn issue_title(report: &Report) -> &str {
    cut(or(&report.title, "Report from Collet"), MAX_TITLE)
}

/// The longest title and text the relay takes.
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 19_000;

/// The start of `text` that the relay counts as at most `max`: it counts UTF-16 units, so an
/// emoji is two.
fn cut(text: &str, max: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > max
    });
    end.map_or(text, |(end, _)| &text[..end])
}

/// `text` with every file path replaced by `(path)`.
///
/// A path may hold spaces, so it runs to its closing quote if it is quoted, and otherwise to
/// the next `: ` or the end of the line: losing a few words beats publishing a folder's name.
pub fn without_paths(text: &str) -> String {
    text.split('\n')
        .map(line_without_paths)
        .collect::<Vec<_>>()
        .join("\n")
}

fn line_without_paths(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = path_start(rest) {
        let before = rest[..start].chars().next_back();
        let path = &rest[start..];
        let end = match before {
            Some(quote @ ('"' | '\'' | '`')) => path.rfind(quote),
            _ => path.find(": "),
        };
        out.push_str(&rest[..start]);
        out.push_str("(path)");
        rest = &path[end.unwrap_or(path.len())..];
    }
    out + rest
}

/// Where the first file path in `line` starts: a drive, a network share, `~/` or a rooted
/// Unix path. A web address is not one.
fn path_start(line: &str) -> Option<usize> {
    line.char_indices().map(|(at, _)| at).find(|&at| {
        let rest = &line[at..];
        let before = line[..at].chars().next_back();
        let apart = before.is_none_or(|c| !c.is_alphanumeric());
        let mut chars = rest.chars();
        let (first, second, third) = (chars.next(), chars.next(), chars.next());
        let drive = apart
            && first.is_some_and(|c| c.is_ascii_alphabetic())
            && second == Some(':')
            && matches!(third, Some('\\' | '/'));
        let share = rest.starts_with("\\\\");
        let home = apart && (rest.starts_with("~/") || rest.starts_with("~\\"));
        let word = rest.split_whitespace().next().unwrap_or_default();
        let unix = first == Some('/')
            && before.is_none_or(|c| c.is_whitespace() || "\"'`(=[<".contains(c))
            && second.is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_')
            && (word[1..].contains('/') || word.contains('.'));
        let file_url = rest.starts_with("file://");
        drive || share || home || unix || file_url
    })
}

/// What a public issue says, with the person's identity taken out: its title and its text.
///
/// The last problem the window showed stays private, since it can name files. The pin notes
/// describe the picture, so they go only with it.
pub fn public_words(report: &Report, who: &Identity, picture: bool) -> (String, String) {
    let mut clean = report.clone();
    // Paths go first and whole: the names inside them are private too, not only the user's.
    clean.title = without_paths(&clean.title);
    clean.description = without_paths(&clean.description);
    clean.pins = clean.pins.iter().map(|p| without_paths(p)).collect();
    let mut clean = clean.scrubbed(who);
    clean.environment.last_problem = None;
    if !picture {
        clean.pins.clear();
    }
    (issue_title(&clean).to_owned(), issue_body(&clean))
}

/// The issue's text: the person's words and where they were.
pub fn issue_body(report: &Report) -> String {
    let mut body = format!("{}\n\n", or(&report.description, "(no description)"));
    for (i, pin) in report.pins.iter().enumerate() {
        body.push_str(&format!("{}. {}\n", i + 1, pin));
    }
    let env = &report.environment;
    body.push_str(&format!("\nCollet {} on {}", env.version, env.os));
    if let Some(kernel) = &env.kernel {
        body.push_str(&format!(", kernel {kernel}"));
    }
    if let Some(problem) = &env.last_problem {
        body.push_str(&format!("\n\nLast problem the window showed:\n\n{problem}"));
    }
    cut(&body, MAX_BODY).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report {
            kind: Kind::Bug,
            title: "Fillet fails".into(),
            description: "It says 5 & more".into(),
            pins: vec!["this edge".into()],
            annotated: vec![1, 2, 3],
            original: vec![4, 5, 6],
            project: None,
            environment: Environment {
                version: "0.1.0".into(),
                os: "windows x86_64".into(),
                ..Environment::default()
            },
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("collet-report-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("makes");
        folder
    }

    #[test]
    fn the_zip_holds_the_report_both_pictures_and_the_project_without_local_state() {
        let folder = scratch("project");
        std::fs::write(folder.join("project.json"), "{}").expect("writes");
        std::fs::create_dir_all(folder.join(".collet")).expect("makes");
        std::fs::write(folder.join(".collet/journal"), "private").expect("writes");
        std::fs::write(folder.join(".env"), "SECRET=1").expect("writes");
        std::fs::write(folder.join("id_rsa"), "KEY").expect("writes");
        std::fs::write(folder.join("credentials.json"), "{}").expect("writes");
        std::fs::create_dir_all(folder.join("parts")).expect("makes");
        std::fs::write(folder.join("parts/a.json"), "[]").expect("writes");
        let mut r = report();
        r.project = Some(folder.clone());
        let zip = folder.join("out.zip");

        let files = write_zip(&zip, &r, true).expect("writes");
        assert_eq!(
            files
                .kept
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            ["parts/a.json", "project.json"]
        );
        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(&zip).expect("opens")).expect("zip");
        let mut names: Vec<_> = archive
            .file_names()
            .filter_map(Result::ok)
            .map(|n| n.into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "project/parts/a.json",
                "project/project.json",
                "report.md",
                "screenshot-original.png",
                "screenshot.png"
            ]
        );
        let mut shot = Vec::new();
        std::io::Read::read_to_end(
            &mut archive.by_name("screenshot.png").expect("entry"),
            &mut shot,
        )
        .expect("reads");
        assert_eq!(shot, [1, 2, 3]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_part_file_is_its_own_project() {
        let folder = scratch("file");
        let part = folder.join("bracket.colletprt");
        std::fs::write(&part, "zip").expect("writes");
        let files = project_files(&part);
        assert_eq!(files.kept.len(), 1);
        assert_eq!(files.kept[0].name, "bracket.colletprt");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn leaving_the_project_out_leaves_it_out() {
        let folder = scratch("without");
        std::fs::write(folder.join("project.json"), "{}").expect("writes");
        let mut r = report();
        r.project = Some(folder.clone());
        let zip = folder.join("out.zip");
        write_zip(&zip, &r, false).expect("writes");
        let archive = zip::ZipArchive::new(std::fs::File::open(&zip).expect("opens")).expect("zip");
        assert!(
            archive
                .file_names()
                .filter_map(Result::ok)
                .all(|n| !n.starts_with("project/"))
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_issue_text_has_the_words_the_pins_and_the_version() {
        let body = issue_body(&report());
        assert!(body.contains("It says 5 & more") && body.contains("1. this edge"));
        assert!(body.contains("Collet 0.1.0 on windows"));
        assert_eq!(issue_title(&report()), "Fillet fails");
    }

    fn who() -> Identity {
        Identity {
            user: "jdoe".into(),
            home: "C:\\Users\\jdoe".into(),
            machine: "DESKTOP-JDOE".into(),
        }
    }

    #[test]
    fn a_public_report_loses_the_user_the_home_folder_and_the_machine() {
        let text =
            "Failed in C:\\Users\\jdoe\\Parts\\a.json on desktop-jdoe for Jdoe; /c:/users/jdoe/x";
        let clean = scrub(text, &who());
        assert_eq!(
            clean,
            "Failed in <home>\\Parts\\a.json on <machine> for <user>; /<home>/x"
        );
    }

    #[test]
    fn a_scrubbed_report_has_no_project_and_clean_texts() {
        let mut r = report();
        r.description = "see C:\\Users\\jdoe\\x".into();
        r.project = Some(PathBuf::from("C:\\Users\\jdoe\\proj"));
        r.environment.project = Some("jdoe-secret-part".into());
        let s = r.scrubbed(&who());
        assert!(s.project.is_none() && s.environment.project.is_none());
        assert!(!s.description.contains("jdoe"));
    }

    #[test]
    fn the_public_words_leave_out_the_error_and_the_pins_unless_the_picture_goes() {
        let mut r = report();
        r.environment.last_problem = Some("cannot open /secret/part.json".into());
        let (_, words) = public_words(&r, &who(), false);
        assert!(
            !words.contains("secret") && !words.contains("this edge"),
            "{words}"
        );
        let (_, words) = public_words(&r, &who(), true);
        assert!(
            !words.contains("secret") && words.contains("this edge"),
            "{words}"
        );
        assert!(
            issue_body(&r).contains("secret"),
            "the private report keeps it"
        );
    }

    #[test]
    fn file_paths_never_reach_the_public_words() {
        for (text, shown) in [
            (
                "reading C:\\Users\\jdoe\\My Parts\\secret bracket.json: not found",
                "reading (path): not found",
            ),
            (
                "open \"D:/work/client x/a.step\" failed",
                "open \"(path)\" failed",
            ),
            ("no such file /mnt/acme/wing.json", "no such file (path)"),
            ("see \\\\server\\share\\x and ~/secret/y", "see (path)"),
            ("at file:///home/a/b.json", "at (path)"),
            (
                "https://example.com/a/b and/or 3 m/s, width / 2",
                "https://example.com/a/b and/or 3 m/s, width / 2",
            ),
        ] {
            assert_eq!(without_paths(text), shown, "{text}");
        }
        let mut r = report();
        r.title = "Cannot open /srv/acme/wing.json".into();
        r.description = "Open failed\nE:\\Acme\\wing.json\nTo try: again".into();
        let (title, body) = public_words(&r, &who(), true);
        assert!(
            !title.contains("acme") && !body.contains("Acme"),
            "{title} {body}"
        );
        assert!(body.contains("To try: again"));
        assert!(
            issue_body(&r).contains("Acme"),
            "the private report keeps it"
        );
    }

    #[test]
    fn the_public_words_are_cut_to_what_the_server_takes() {
        let mut long = report();
        long.title = "t".repeat(500);
        long.description = "é".repeat(30_000);
        let (title, body) = public_words(&long, &who(), false);
        assert_eq!(title.chars().count(), 200);
        assert_eq!(body.chars().count(), 19_000);
        long.title = "🔧".repeat(150);
        assert_eq!(
            public_words(&long, &who(), false).0.encode_utf16().count(),
            200
        );
    }

    #[test]
    fn the_text_says_where_it_came_from() {
        let text = markdown(&report(), None);
        assert!(text.contains("Collet 0.1.0"));
        assert!(text.contains("1. this edge"));
        assert!(text.contains("project files were not included"));
    }
}
