//! The rebuild cache.
//!
//! The state after a feature is identified by a key that chains: the key of the state before
//! it, the feature's own content, and every value the feature read from outside while it was
//! built (expressions, whether another feature is present). A feature is reused when all
//! three are unchanged. Kernel id and version and the project units start the chain, so
//! caches of different kernels never mix.

use std::collections::HashMap;
use std::sync::Arc;

use collet_core::FeatureId;
use collet_naming::Presence;
use sha2::{Digest, Sha256};

use crate::api::Sketch;
use crate::state::{Body, Reference, Status};

pub(crate) type Key = [u8; 32];

/// SHA-256 over length-prefixed parts.
pub(crate) fn hash(parts: &[&[u8]]) -> Key {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// What kind of value an expression was evaluated as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValueKind {
    Length,
    Angle,
    Number,
}

/// Something a feature read from outside itself and the state before it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Input {
    /// An expression and what it evaluated to (the bits of the `f64`, or the error).
    Value {
        kind: ValueKind,
        expr: String,
        result: Result<u64, String>,
    },
    /// Whether a feature was built before this one.
    Presence {
        feature: FeatureId,
        presence: Presence,
    },
}

impl Input {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Input::Value { kind, expr, result } => {
                let mut out = vec![b'v', *kind as u8];
                out.extend(expr.as_bytes());
                out.push(0);
                match result {
                    Ok(bits) => out.extend(bits.to_le_bytes()),
                    Err(message) => {
                        out.push(b'!');
                        out.extend(message.as_bytes());
                    }
                }
                out
            }
            Input::Presence { feature, presence } => {
                let mut out = vec![b'p', *presence as u8];
                out.extend(feature.as_str().as_bytes());
                out
            }
        }
    }
}

/// What building one feature produced.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub status: Status,
    pub warnings: Vec<String>,
    pub references: Vec<Reference>,
    /// The part's bodies after the feature.
    pub bodies: Vec<Arc<Body>>,
    pub sketch: Option<Arc<Sketch>>,
}

struct Entry {
    inputs: Vec<Input>,
    outcome: Arc<Outcome>,
    key: Key,
    used: u64,
}

/// How many rebuilds an unused entry survives.
const KEEP_GENERATIONS: u64 = 16;

#[derive(Default)]
pub(crate) struct Cache {
    /// By the key of the state before the feature combined with the feature's content.
    entries: HashMap<Key, Vec<Entry>>,
    generation: u64,
}

impl Cache {
    /// Starts a rebuild and forgets entries that have not been used for a while.
    pub fn next_generation(&mut self) {
        self.generation += 1;
        let oldest = self.generation.saturating_sub(KEEP_GENERATIONS);
        self.entries.retain(|_, entries| {
            entries.retain(|e| e.used >= oldest);
            !entries.is_empty()
        });
    }

    /// An earlier result for the same feature on the same state before it, all of whose
    /// inputs are still what they were. Returns it with the key of the state after it.
    pub fn find(
        &mut self,
        base: &Key,
        still: impl Fn(&Input) -> bool,
    ) -> Option<(Arc<Outcome>, Key)> {
        let generation = self.generation;
        let entry = self
            .entries
            .get_mut(base)?
            .iter_mut()
            .find(|e| e.inputs.iter().all(&still))?;
        entry.used = generation;
        Some((entry.outcome.clone(), entry.key))
    }

    /// Remembers a result. Returns the key of the state after the feature.
    pub fn store(&mut self, base: Key, inputs: Vec<Input>, outcome: Arc<Outcome>) -> Key {
        let parts: Vec<Vec<u8>> = inputs.iter().map(Input::bytes).collect();
        let mut refs: Vec<&[u8]> = vec![&base];
        refs.extend(parts.iter().map(Vec::as_slice));
        let key = hash(&refs);
        let entries = self.entries.entry(base).or_default();
        entries.retain(|e| e.inputs != inputs);
        entries.push(Entry {
            inputs,
            outcome,
            key,
            used: self.generation,
        });
        key
    }

    /// How many results are held.
    pub fn len(&self) -> usize {
        self.entries.values().map(Vec::len).sum()
    }
}
