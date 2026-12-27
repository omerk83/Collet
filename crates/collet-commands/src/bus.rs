//! Transactions, undo and redo.

use std::sync::Arc;

use collet_core::{IdSource, RandomIds};
use collet_doc::SaveError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::journal::{Entry, Sink, Writer};
use crate::registry::{CommandError, Ctx, Kind, Registry};
use crate::snapshot::Snapshot;

/// Who asked for a change. Shown in history and in the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Actor {
    /// The person at the keyboard.
    User,
    /// The AI agent.
    Agent,
    /// The command-line runner.
    Cli,
    /// A script.
    Script,
    /// A plugin.
    Plugin,
}

/// One command as it ran: enough to run it again with the same outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    /// The command's name.
    pub command: String,
    /// The parameters as they were given.
    pub params: Value,
    /// The id suffixes the command minted, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub minted: Vec<String>,
}

/// One step of undo history: a committed transaction.
#[derive(Debug, Clone)]
pub struct UndoEntry {
    /// What the step did, for the Edit menu and the history panel.
    pub label: String,
    /// Who did it.
    pub actor: Actor,
    /// The commands of the transaction.
    pub commands: Vec<Recorded>,
    before: Snapshot,
    before_digest: String,
    after: Snapshot,
    after_digest: String,
}

struct Transaction {
    actor: Actor,
    label: String,
    working: Snapshot,
    commands: Vec<Recorded>,
}

/// What a commit did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    /// False if the transaction changed nothing; then there is no undo entry.
    pub changed: bool,
    /// The transaction's label.
    pub label: String,
}

/// Why the bus refused.
#[derive(Debug, thiserror::Error)]
pub enum BusError {
    /// The command failed. Nothing changed.
    #[error(transparent)]
    Command(#[from] CommandError),
    /// There is no command with this name.
    #[error("there is no command named `{0}`")]
    UnknownCommand(String),
    /// A transaction is open; commit or abort it first.
    #[error("a transaction is open (`{0}`); commit or abort it first")]
    TransactionOpen(String),
    /// A mutation needs an open transaction.
    #[error("no transaction is open")]
    NoTransaction,
    /// Nothing to undo.
    #[error("there is nothing to undo")]
    NothingToUndo,
    /// Nothing to redo.
    #[error("there is nothing to redo")]
    NothingToRedo,
    /// Effects are run by the application session, not by the bus.
    #[error("`{0}` is an effect and must be run through the application session")]
    Effect(String),
    /// A handler broke the rules of its kind (a query that returned a new document, or a
    /// mutation that returned none). This is a bug in the command.
    #[error("command `{0}` did not behave as its kind requires")]
    BrokenCommand(String),
    /// The new document cannot be stored.
    #[error(transparent)]
    Save(#[from] SaveError),
    /// The journal could not be written. The change was not applied.
    #[error("the journal could not be written: {0}")]
    Journal(std::io::Error),
}

/// Records the ids a command mints.
struct Recorder<'a> {
    inner: &'a mut dyn IdSource,
    minted: Vec<String>,
}

impl IdSource for Recorder<'_> {
    fn suffix(&mut self) -> String {
        let suffix = self.inner.suffix();
        self.minted.push(suffix.clone());
        suffix
    }
}

/// Runs commands against a document.
///
/// The committed snapshot changes only in [`Bus::commit`], [`Bus::undo`] and [`Bus::redo`].
pub struct Bus {
    registry: Arc<Registry>,
    committed: Snapshot,
    digest: String,
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    open: Option<Transaction>,
    journal: Option<Writer>,
    ids: Box<dyn IdSource + Send>,
}

impl Bus {
    /// A bus over `snapshot`, with empty history and no journal.
    pub fn new(registry: Arc<Registry>, snapshot: Snapshot) -> Result<Self, SaveError> {
        let digest = snapshot.digest()?;
        Ok(Self {
            registry,
            committed: snapshot,
            digest,
            undo: Vec::new(),
            redo: Vec::new(),
            open: None,
            journal: None,
            ids: Box::new(RandomIds),
        })
    }

    /// Writes every committed step to `sink` from now on.
    pub fn with_journal(mut self, sink: Box<dyn Sink>) -> Self {
        self.journal = Some(Writer::new(sink));
        self
    }

    /// Writes every committed step to `sink` from now on, in place of the journal it had
    /// (the project moved to another folder: Save As).
    pub fn set_journal(&mut self, sink: Box<dyn Sink>) {
        self.journal = Some(Writer::new(sink));
    }

    /// Replaces the id source (tests, replay).
    pub fn set_ids(&mut self, ids: Box<dyn IdSource + Send>) {
        self.ids = ids;
    }

    /// The registry.
    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    /// The committed document: what is on screen and what gets saved.
    pub fn committed(&self) -> &Snapshot {
        &self.committed
    }

    /// The digest of the committed document.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// The open transaction's working copy, or the committed document. This is what a preview
    /// renders and what queries read.
    pub fn working(&self) -> &Snapshot {
        self.open.as_ref().map_or(&self.committed, |t| &t.working)
    }

    /// The label of the open transaction.
    pub fn open_label(&self) -> Option<&str> {
        self.open.as_ref().map(|t| t.label.as_str())
    }

    /// Undo history, oldest first.
    pub fn undo_stack(&self) -> &[UndoEntry] {
        &self.undo
    }

    /// Redo history; the next redo is last.
    pub fn redo_stack(&self) -> &[UndoEntry] {
        &self.redo
    }

    fn require_closed(&self) -> Result<(), BusError> {
        match &self.open {
            Some(t) => Err(BusError::TransactionOpen(t.label.clone())),
            None => Ok(()),
        }
    }

    /// Opens a transaction. Its commands become one undo step.
    pub fn begin(&mut self, actor: Actor, label: &str) -> Result<(), BusError> {
        self.require_closed()?;
        self.open = Some(Transaction {
            actor,
            label: label.to_owned(),
            working: self.committed.clone(),
            commands: Vec::new(),
        });
        Ok(())
    }

    /// Runs a command. A mutation needs an open transaction and changes only its working
    /// copy; a failed command changes nothing and leaves the transaction open.
    pub fn execute(&mut self, command: &str, params: Value) -> Result<Value, BusError> {
        let registry = Arc::clone(&self.registry);
        let spec = registry
            .get(command)
            .ok_or_else(|| BusError::UnknownCommand(command.to_owned()))?;
        let mut recorder = Recorder {
            inner: self.ids.as_mut(),
            minted: Vec::new(),
        };
        let mut ctx = Ctx {
            ids: &mut recorder,
            features: registry.catalog(),
        };
        match spec.kind {
            Kind::Effect => Err(BusError::Effect(command.to_owned())),
            Kind::Query => {
                let snapshot = self.open.as_ref().map_or(&self.committed, |t| &t.working);
                let output = spec.call(snapshot, params, &mut ctx)?;
                if output.snapshot.is_some() || !recorder.minted.is_empty() {
                    return Err(BusError::BrokenCommand(command.to_owned()));
                }
                Ok(output.result)
            }
            Kind::Mutation => {
                let transaction = self.open.as_mut().ok_or(BusError::NoTransaction)?;
                let output = spec.call(&transaction.working, params.clone(), &mut ctx)?;
                let Some(next) = output.snapshot else {
                    return Err(BusError::BrokenCommand(command.to_owned()));
                };
                crate::frozen::check(&transaction.working, &next)?;
                crate::order::check(&transaction.working, &next)?;
                transaction.working = next;
                transaction.commands.push(Recorded {
                    command: command.to_owned(),
                    params,
                    minted: recorder.minted,
                });
                Ok(output.result)
            }
        }
    }

    /// The document as it would be after the mutation `command` with `params`, without doing
    /// it: nothing is recorded, no id is taken from the bus's source, and the transaction (if
    /// one is open) is as it was. For showing what a tool would do before the user commits.
    pub fn preview(&self, command: &str, params: Value) -> Result<Snapshot, BusError> {
        let spec = self
            .registry
            .get(command)
            .ok_or_else(|| BusError::UnknownCommand(command.to_owned()))?;
        if spec.kind != Kind::Mutation {
            return Err(BusError::Effect(command.to_owned()));
        }
        let snapshot = self.open.as_ref().map_or(&self.committed, |t| &t.working);
        let mut ids = collet_core::RandomIds;
        let mut ctx = Ctx {
            ids: &mut ids,
            features: self.registry.catalog(),
        };
        let output = spec.call(snapshot, params, &mut ctx)?;
        let next = output
            .snapshot
            .ok_or_else(|| BusError::BrokenCommand(command.to_owned()))?;
        crate::frozen::check(snapshot, &next)?;
        crate::order::check(snapshot, &next)?;
        Ok(next)
    }

    /// Closes the transaction and makes its working copy the committed document, as one undo
    /// step. If the document cannot be stored or the journal cannot be written, nothing is
    /// committed and the transaction stays open.
    pub fn commit(&mut self) -> Result<Committed, BusError> {
        let transaction = self.open.take().ok_or(BusError::NoTransaction)?;
        if transaction.working == self.committed {
            return Ok(Committed {
                changed: false,
                label: transaction.label,
            });
        }
        let after_digest = match transaction.working.digest() {
            Ok(digest) => digest,
            Err(e) => {
                self.open = Some(transaction);
                return Err(e.into());
            }
        };
        if let Some(journal) = &mut self.journal {
            let entry = Entry::Transaction {
                actor: transaction.actor,
                label: transaction.label.clone(),
                commands: transaction.commands.clone(),
                before: self.digest.clone(),
                after: after_digest.clone(),
            };
            if let Err(e) = journal.append(&entry) {
                self.open = Some(transaction);
                return Err(BusError::Journal(e));
            }
        }
        let before = std::mem::replace(&mut self.committed, transaction.working.clone());
        let before_digest = std::mem::replace(&mut self.digest, after_digest.clone());
        self.undo.push(UndoEntry {
            label: transaction.label.clone(),
            actor: transaction.actor,
            commands: transaction.commands,
            before,
            before_digest,
            after: transaction.working,
            after_digest,
        });
        self.redo.clear();
        Ok(Committed {
            changed: true,
            label: transaction.label,
        })
    }

    /// Drops the open transaction. The committed document never saw it.
    pub fn abort(&mut self) -> Result<(), BusError> {
        self.open.take().map(|_| ()).ok_or(BusError::NoTransaction)
    }

    /// Runs one command as its own transaction (or directly, if it is a query).
    pub fn run(&mut self, actor: Actor, command: &str, params: Value) -> Result<Value, BusError> {
        let spec = self
            .registry
            .get(command)
            .ok_or_else(|| BusError::UnknownCommand(command.to_owned()))?;
        if spec.kind != Kind::Mutation {
            return self.execute(command, params);
        }
        let label = spec.label.clone();
        self.begin(actor, &label)?;
        let result = self
            .execute(command, params)
            .and_then(|value| self.commit().map(|_| value));
        if result.is_err() {
            self.open = None;
        }
        result
    }

    /// Restores the document from before the last step. Returns that step's label.
    pub fn undo(&mut self) -> Result<String, BusError> {
        self.require_closed()?;
        let entry = self.undo.pop().ok_or(BusError::NothingToUndo)?;
        if let Some(journal) = &mut self.journal {
            let record = Entry::Undo {
                before: self.digest.clone(),
                after: entry.before_digest.clone(),
            };
            if let Err(e) = journal.append(&record) {
                self.undo.push(entry);
                return Err(BusError::Journal(e));
            }
        }
        self.committed = entry.before.clone();
        self.digest = entry.before_digest.clone();
        let label = entry.label.clone();
        self.redo.push(entry);
        Ok(label)
    }

    /// Applies the last undone step again. Returns its label.
    pub fn redo(&mut self) -> Result<String, BusError> {
        self.require_closed()?;
        let entry = self.redo.pop().ok_or(BusError::NothingToRedo)?;
        if let Some(journal) = &mut self.journal {
            let record = Entry::Redo {
                before: self.digest.clone(),
                after: entry.after_digest.clone(),
            };
            if let Err(e) = journal.append(&record) {
                self.redo.push(entry);
                return Err(BusError::Journal(e));
            }
        }
        self.committed = entry.after.clone();
        self.digest = entry.after_digest.clone();
        let label = entry.label.clone();
        self.undo.push(entry);
        Ok(label)
    }

    /// Folds the last `count` undo steps into one step called `label`: undo then returns to
    /// before the first of them, and redo restores the state after the last. The document is
    /// untouched. Fewer than two steps, or more than there are, change nothing and return false.
    /// The redo stack is emptied, since steps redone after a fold would no longer line up.
    pub fn fold(&mut self, count: usize, label: &str) -> Result<bool, BusError> {
        self.require_closed()?;
        if count < 2 || count > self.undo.len() {
            return Ok(false);
        }
        if let Some(journal) = &mut self.journal {
            let record = Entry::Fold {
                count,
                label: label.to_owned(),
                digest: self.digest.clone(),
            };
            journal.append(&record).map_err(BusError::Journal)?;
        }
        self.fold_entries(count, label);
        Ok(true)
    }

    pub(crate) fn fold_entries(&mut self, count: usize, label: &str) {
        let tail = self.undo.split_off(self.undo.len() - count);
        let mut commands = Vec::new();
        let (mut first, mut last) = (None, None);
        let actor = tail[0].actor;
        for entry in tail {
            commands.extend(entry.commands);
            if first.is_none() {
                first = Some((entry.before, entry.before_digest));
            }
            last = Some((entry.after, entry.after_digest));
        }
        let ((before, before_digest), (after, after_digest)) =
            (first.expect("count >= 2"), last.expect("count >= 2"));
        self.undo.push(UndoEntry {
            label: label.to_owned(),
            actor,
            commands,
            before,
            before_digest,
            after,
            after_digest,
        });
        self.redo.clear();
    }

    /// Notes in the journal that the committed document is now on disk. Crash recovery replays
    /// from the last such mark.
    pub fn mark_saved(&mut self) -> Result<(), BusError> {
        if let Some(journal) = &mut self.journal {
            journal
                .append(&Entry::Saved {
                    digest: self.digest.clone(),
                })
                .map_err(BusError::Journal)?;
        }
        Ok(())
    }
}
