//! The journal: an append-only record of committed steps, for crash recovery and for
//! reproducing a session.
//!
//! One JSON object per line. Each line carries its number and the SHA-256 of the line before
//! it, so a damaged or reordered journal is detected. The journal is local working data; it is
//! never committed to version history.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use collet_core::IdSource;
use collet_doc::SaveError;
use serde::{Deserialize, Serialize};

use crate::bus::{Actor, Bus, BusError, Recorded};
use crate::registry::Registry;
use crate::snapshot::{Snapshot, sha256};

/// One journal record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    /// A committed transaction.
    Transaction {
        /// Who did it.
        actor: Actor,
        /// The undo label.
        label: String,
        /// The commands, with the ids they minted.
        commands: Vec<Recorded>,
        /// Digest of the document before.
        before: String,
        /// Digest of the document after.
        after: String,
    },
    /// An undo.
    Undo {
        /// Digest of the document before the undo.
        before: String,
        /// Digest after it.
        after: String,
    },
    /// A redo.
    Redo {
        /// Digest of the document before the redo.
        before: String,
        /// Digest after it.
        after: String,
    },
    /// The last `count` undo steps were folded into one step.
    Fold {
        /// How many steps.
        count: usize,
        /// The label of the folded step.
        label: String,
        /// Digest of the document (a fold does not change it).
        digest: String,
    },
    /// The document with this digest was written to the project files.
    Saved {
        /// Digest of the saved document.
        digest: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct Line {
    seq: u64,
    prev: String,
    #[serde(flatten)]
    entry: Entry,
}

/// Where journal lines go.
pub trait Sink: Send {
    /// Appends one line (without its line break) durably.
    fn append(&mut self, line: &str) -> io::Result<()>;
}

/// A journal file. Every line is flushed to disk before `append` returns.
#[derive(Debug)]
pub struct FileSink {
    file: std::fs::File,
}

impl FileSink {
    /// Creates a new journal file. Fails if it exists: each session writes its own journal.
    pub fn create(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(path)?;
        Ok(Self { file })
    }
}

impl Sink for FileSink {
    fn append(&mut self, line: &str) -> io::Result<()> {
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.file.sync_data()
    }
}

/// A journal in memory, for tests. Clones share the same text.
#[derive(Debug, Clone, Default)]
pub struct MemorySink {
    text: Arc<Mutex<String>>,
}

impl MemorySink {
    /// The journal text so far.
    pub fn text(&self) -> String {
        self.text.lock().map(|t| t.clone()).unwrap_or_default()
    }
}

impl Sink for MemorySink {
    fn append(&mut self, line: &str) -> io::Result<()> {
        let mut text = self
            .text
            .lock()
            .map_err(|_| io::Error::other("journal lock poisoned"))?;
        text.push_str(line);
        text.push('\n');
        Ok(())
    }
}

/// Numbers and chains the lines.
pub(crate) struct Writer {
    sink: Box<dyn Sink>,
    seq: u64,
    prev: String,
}

impl Writer {
    pub(crate) fn new(sink: Box<dyn Sink>) -> Self {
        Self {
            sink,
            seq: 0,
            prev: String::new(),
        }
    }

    pub(crate) fn append(&mut self, entry: &Entry) -> io::Result<()> {
        let line = Line {
            seq: self.seq,
            prev: self.prev.clone(),
            entry: entry.clone(),
        };
        let text = serde_json::to_string(&line).map_err(io::Error::other)?;
        self.sink.append(&text)?;
        self.seq += 1;
        self.prev = sha256(&text);
        Ok(())
    }
}

/// Why a journal cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JournalError {
    /// A line is not a journal record.
    #[error("journal line {line} is damaged: {message}")]
    Damaged {
        /// The line number, from 1.
        line: usize,
        /// What is wrong.
        message: String,
    },
    /// A line does not follow the one before it.
    #[error("journal line {line} does not continue the line before it")]
    BrokenChain {
        /// The line number, from 1.
        line: usize,
    },
}

/// A journal as read back.
#[derive(Debug, Clone, PartialEq)]
pub struct Journal {
    /// The records, in order.
    pub entries: Vec<Entry>,
    /// True if the last line was cut off (a crash while writing). That line is not in
    /// `entries`; everything before it is intact.
    pub truncated: bool,
}

/// Reads journal text and verifies the chain.
pub fn read(text: &str) -> Result<Journal, JournalError> {
    let complete = text.is_empty() || text.ends_with('\n');
    let lines: Vec<&str> = text.lines().collect();
    let mut entries = Vec::with_capacity(lines.len());
    let mut prev = String::new();
    let mut truncated = false;
    for (i, text) in lines.iter().enumerate() {
        let line: Line = match serde_json::from_str(text) {
            Ok(line) => line,
            Err(_) if i + 1 == lines.len() && !complete => {
                truncated = true;
                break;
            }
            Err(e) => {
                return Err(JournalError::Damaged {
                    line: i + 1,
                    message: e.to_string(),
                });
            }
        };
        if line.seq != i as u64 || line.prev != prev {
            return Err(JournalError::BrokenChain { line: i + 1 });
        }
        prev = sha256(text);
        entries.push(line.entry);
    }
    Ok(Journal { entries, truncated })
}

/// Why a replay stopped.
#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    /// The document at this record is not the one the journal expects.
    #[error("record {index}: the document does not match the journal ({what})")]
    Mismatch {
        /// The record's position in the journal, from 0.
        index: usize,
        /// Which digest differs: `before` or `after`.
        what: &'static str,
    },
    /// A record could not be applied.
    #[error("record {index}: {source}")]
    Failed {
        /// The record's position in the journal, from 0.
        index: usize,
        /// The cause.
        source: BusError,
    },
    /// The starting document cannot be stored.
    #[error(transparent)]
    Start(#[from] SaveError),
}

/// Hands back recorded id suffixes. When they run out it returns an empty suffix, which no id
/// accepts, so the command fails instead of minting something new.
struct Replayed(VecDeque<String>);

impl IdSource for Replayed {
    fn suffix(&mut self) -> String {
        self.0.pop_front().unwrap_or_default()
    }
}

/// Applies `entries` to `start` and returns the resulting document. Every record's digests
/// are checked, so a replay either reproduces the session exactly or stops with an error.
///
/// An undo can only be replayed if the step it undoes is among `entries`. Recovery therefore
/// starts from a [`Entry::Saved`] mark, and the application saves right after an undo or redo.
pub fn replay(
    registry: Arc<Registry>,
    start: Snapshot,
    entries: &[Entry],
) -> Result<Snapshot, ReplayError> {
    let mut bus = Bus::new(registry, start)?;
    let check = |bus: &Bus, expected: &str, index: usize, what: &'static str| {
        if bus.digest() == expected {
            Ok(())
        } else {
            Err(ReplayError::Mismatch { index, what })
        }
    };
    for (index, entry) in entries.iter().enumerate() {
        let failed = |source: BusError| ReplayError::Failed { index, source };
        match entry {
            Entry::Transaction {
                actor,
                label,
                commands,
                before,
                after,
            } => {
                check(&bus, before, index, "before")?;
                bus.begin(*actor, label).map_err(failed)?;
                for recorded in commands {
                    bus.set_ids(Box::new(Replayed(
                        recorded.minted.iter().cloned().collect(),
                    )));
                    bus.execute(&recorded.command, recorded.params.clone())
                        .map_err(failed)?;
                }
                bus.commit().map_err(failed)?;
                check(&bus, after, index, "after")?;
            }
            Entry::Undo { before, after } => {
                check(&bus, before, index, "before")?;
                bus.undo().map_err(failed)?;
                check(&bus, after, index, "after")?;
            }
            Entry::Redo { before, after } => {
                check(&bus, before, index, "before")?;
                bus.redo().map_err(failed)?;
                check(&bus, after, index, "after")?;
            }
            Entry::Fold {
                count,
                label,
                digest,
            } => {
                check(&bus, digest, index, "before")?;
                if !bus.fold(*count, label).map_err(failed)? {
                    return Err(ReplayError::Mismatch {
                        index,
                        what: "fold",
                    });
                }
            }
            Entry::Saved { digest } => check(&bus, digest, index, "saved")?,
        }
    }
    Ok(bus.committed().clone())
}
