//! Reports kept on disk until there is a connection to send them.
//!
//! Each waiting report is a folder under the outbox (next to the settings file): `report.json`
//! with what the person wrote and chose, `screenshot.png` with the marks, and `report.zip` as
//! it would have been sent then, with the project files as they were at that moment. A folder
//! is written under a temporary name and renamed when it is complete, so a crash never leaves
//! half a report. No token or key is ever written here.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::bundle::{Environment, Kind, Report};
use crate::settings::ReportTo;

/// A report waiting to be sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The folder's name.
    pub id: String,
    /// When it was written, in seconds since 1970.
    pub created: u64,
    /// Where the person chose to send it.
    pub to: ReportTo,
    /// What sort of report.
    pub kind: Kind,
    /// Its title.
    pub title: String,
    /// Its text.
    pub description: String,
    /// The notes on the numbered pins.
    pub pins: Vec<String>,
    /// The Collet version that wrote it.
    pub version: String,
    /// The geometry kernel then in use.
    pub kernel: Option<String>,
    /// The operating system.
    pub os: String,
    /// The last problem Collet showed.
    pub last_problem: Option<String>,
    /// The project's name.
    pub project: Option<String>,
    /// Stays the same however often the report is sent, so that it is filed once.
    pub report_id: String,
    /// True to show the screenshot on the public issue too.
    pub picture: bool,
}

impl Entry {
    /// What `report` looks like when it is put by.
    pub fn new(report: &Report, to: ReportTo, report_id: String, created: u64) -> Entry {
        let env = &report.environment;
        Entry {
            id: String::new(),
            created,
            to,
            kind: report.kind,
            title: report.title.clone(),
            description: report.description.clone(),
            pins: report.pins.clone(),
            version: env.version.clone(),
            kernel: env.kernel.clone(),
            os: env.os.clone(),
            last_problem: env.last_problem.clone(),
            project: env.project.clone(),
            report_id,
            picture: false,
        }
    }

    /// The report as it is sent, with the marked screenshot. The plain screenshot and the
    /// project files are already inside the zip kept next to it.
    pub fn report(&self, screenshot: Vec<u8>) -> Report {
        Report {
            kind: self.kind,
            title: self.title.clone(),
            description: self.description.clone(),
            pins: self.pins.clone(),
            annotated: screenshot,
            original: Vec::new(),
            project: None,
            environment: Environment {
                version: self.version.clone(),
                kernel: self.kernel.clone(),
                os: self.os.clone(),
                last_problem: self.last_problem.clone(),
                project: self.project.clone(),
            },
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "created": self.created,
            "to": self.to.id(),
            "kind": self.kind.label(),
            "title": self.title,
            "description": self.description,
            "pins": self.pins,
            "version": self.version,
            "kernel": self.kernel,
            "os": self.os,
            "last_problem": self.last_problem,
            "project": self.project,
            "report_id": self.report_id,
            "picture": self.picture,
        })
    }

    fn from_json(id: &str, value: &Value) -> Option<Entry> {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        // Kept by an older build whose public issue was already opened in the browser.
        let opened = value["opened"].as_bool().unwrap_or(false);
        Some(Entry {
            id: id.to_owned(),
            created: value["created"].as_u64()?,
            to: ReportTo::ALL
                .into_iter()
                .find(|t| Some(t.id()) == value["to"].as_str())
                .map(|t| if opened { ReportTo::Private } else { t })?,
            kind: Kind::ALL
                .into_iter()
                .find(|k| Some(k.label()) == value["kind"].as_str())?,
            title: text("title")?,
            description: text("description")?,
            pins: value["pins"]
                .as_array()?
                .iter()
                .map(|p| p.as_str().unwrap_or_default().to_owned())
                .collect(),
            version: text("version")?,
            kernel: text("kernel"),
            os: text("os")?,
            last_problem: text("last_problem"),
            project: text("project"),
            report_id: text("report_id").unwrap_or_else(super::random_id),
            picture: value["picture"].as_bool().unwrap_or(false),
        })
    }
}

/// True for a report an older build kept after it had delivered everything the person chose:
/// the public issue opened in the browser, and the private copy sent if there was to be one.
fn delivered_by_an_older_build(value: &Value) -> bool {
    value["opened"].as_bool() == Some(true)
        && (value["public_id"].is_null() || value["private_sent"].as_bool() == Some(true))
}

/// The folder of waiting reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbox {
    folder: PathBuf,
}

impl Outbox {
    /// The outbox in `folder`; it is made when the first report is put in it.
    pub fn new(folder: impl Into<PathBuf>) -> Outbox {
        Outbox {
            folder: folder.into(),
        }
    }

    /// Where it is.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Puts a report by; returns it with its id.
    pub fn put(&self, mut entry: Entry, screenshot: &[u8], zip: &[u8]) -> Result<Entry, String> {
        let failed =
            |e: std::io::Error| format!("keeping the report in {}: {e}", self.folder.display());
        std::fs::create_dir_all(&self.folder).map_err(failed)?;
        // Two reports in the same second get different names.
        let mut n = 1;
        entry.id = format!("{}-{n}", entry.created);
        while self.folder.join(&entry.id).exists() {
            n += 1;
            entry.id = format!("{}-{n}", entry.created);
        }
        let partial = self.folder.join(format!(".partial-{}", entry.id));
        let _ = std::fs::remove_dir_all(&partial);
        std::fs::create_dir_all(&partial).map_err(failed)?;
        std::fs::write(partial.join("screenshot.png"), screenshot).map_err(failed)?;
        std::fs::write(partial.join("report.zip"), zip).map_err(failed)?;
        std::fs::write(partial.join("report.json"), entry.to_json().to_string()).map_err(failed)?;
        std::fs::rename(&partial, self.folder.join(&entry.id)).map_err(failed)?;
        Ok(entry)
    }

    /// The waiting reports, oldest first. A folder that is not a whole report is left alone.
    pub fn list(&self) -> Vec<Entry> {
        let Ok(folders) = std::fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let mut entries: Vec<Entry> = folders
            .flatten()
            .filter_map(|folder| {
                let id = folder.file_name().to_string_lossy().into_owned();
                if id.starts_with('.') {
                    return None;
                }
                let text = std::fs::read_to_string(folder.path().join("report.json")).ok()?;
                let value: Value = serde_json::from_str(&text).ok()?;
                if delivered_by_an_older_build(&value) {
                    let _ = std::fs::remove_dir_all(folder.path());
                    return None;
                }
                Entry::from_json(&id, &value)
            })
            .collect();
        entries.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));
        entries
    }

    /// The marked screenshot and the zip of a waiting report.
    pub fn files(&self, id: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
        let read = |name: &str| {
            std::fs::read(self.folder.join(id).join(name))
                .map_err(|e| format!("reading the waiting report: {e}"))
        };
        Ok((read("screenshot.png")?, read("report.zip")?))
    }

    /// Deletes a waiting report.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        std::fs::remove_dir_all(self.folder.join(id))
            .map_err(|e| format!("removing the waiting report: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("collet-outbox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn report() -> Report {
        Report {
            kind: Kind::Idea,
            title: "Offline".into(),
            description: "on a plane".into(),
            pins: vec!["here".into()],
            environment: Environment::here(),
            ..Report::default()
        }
    }

    #[test]
    fn a_report_put_by_comes_back_whole_after_a_restart() {
        let folder = scratch("round");
        let entry = Outbox::new(&folder)
            .put(
                Entry::new(&report(), ReportTo::Public, "ab12cd34".into(), 100),
                b"png",
                b"zip",
            )
            .expect("put");
        // A new value, as after Collet is closed and opened again.
        let again = Outbox::new(&folder);
        assert_eq!(again.list(), vec![entry.clone()]);
        assert_eq!(
            again.files(&entry.id).expect("files"),
            (b"png".to_vec(), b"zip".to_vec())
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn two_reports_in_one_second_do_not_overwrite_each_other_and_remove_takes_one() {
        let folder = scratch("two");
        let outbox = Outbox::new(&folder);
        let make = || Entry::new(&report(), ReportTo::Private, "ab12cd34".into(), 7);
        let a = outbox.put(make(), b"a", b"a").expect("put");
        let b = outbox.put(make(), b"b", b"b").expect("put");
        assert_ne!(a.id, b.id);
        outbox.remove(&a.id).expect("remove");
        assert_eq!(outbox.list(), vec![b]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn reports_kept_by_an_older_build_still_send() {
        let folder = scratch("old");
        let write = |name: &str, extra: &str| {
            std::fs::create_dir_all(folder.join(name)).expect("makes");
            let json = format!(
                r#"{{"created":5,"kind":"bug","title":"{name}","description":"","pins":[],"version":"0.1.0","os":"windows",{extra}}}"#
            );
            std::fs::write(folder.join(name).join("report.json"), json).expect("writes");
        };
        write("private", r#""to":"private","public_id":null"#);
        write(
            "public",
            r#""to":"public","public_id":"0badcafe","opened":false"#,
        );
        write(
            "copy-owed",
            r#""to":"public","public_id":"0badcafe","opened":true,"private_sent":false"#,
        );
        write(
            "done",
            r#""to":"public","public_id":"0badcafe","opened":true,"private_sent":true"#,
        );
        write(
            "done-public-only",
            r#""to":"public","public_id":null,"opened":true"#,
        );
        let list = Outbox::new(&folder).list();
        let found: Vec<_> = list.iter().map(|e| (e.title.as_str(), e.to)).collect();
        assert_eq!(
            found,
            [
                // Its public issue exists, so only the private copy is owed.
                ("copy-owed", ReportTo::Private),
                ("private", ReportTo::Private),
                ("public", ReportTo::Public),
            ]
        );
        assert!(list.iter().all(|e| e.report_id.len() >= 8 && !e.picture));
        assert!(!folder.join("done").exists(), "nothing left to send");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_half_written_or_foreign_folder_is_not_a_report() {
        let folder = scratch("half");
        std::fs::create_dir_all(folder.join(".partial-1-1")).expect("makes");
        std::fs::create_dir_all(folder.join("junk")).expect("makes");
        std::fs::write(folder.join("junk/report.json"), "{not json").expect("writes");
        assert!(Outbox::new(&folder).list().is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
