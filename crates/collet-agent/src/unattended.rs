//! Unattended runs (Block 6, 16-1): a request that works while nobody watches.
//!
//! The person switches them on in the agent's settings; they are off otherwise. A run has a
//! [`Budget`] of model messages and of time, and ends by keeping what it made on a new
//! branch of the project's history, never in the document: the person looks at it and
//! merges it, or not.

use std::time::Duration;

/// What one unattended run may spend. Either limit ends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Messages from the model.
    pub steps: usize,
    /// Minutes of wall-clock time.
    pub minutes: u32,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget {
            steps: 100,
            minutes: 60,
        }
    }
}

impl Budget {
    /// The same budget with each limit at least one.
    #[must_use]
    pub fn at_least_one(self) -> Budget {
        Budget {
            steps: self.steps.max(1),
            minutes: self.minutes.max(1),
        }
    }

    /// The time limit.
    pub fn time(self) -> Duration {
        Duration::from_secs(u64::from(self.minutes) * 60)
    }
}

/// Added to the system prompt of an unattended run.
pub const ADDENDUM: &str = "\n\nThis run is unattended: nobody will answer a question or \
    approve a step until it is over. Do not ask. Where the request leaves something open, \
    choose a sensible value, make it a named parameter, and go on. Finish with a short list \
    of what you assumed and what you could not do.";

/// The first of `agent-1`, `agent-2`, ... that is not in `branches`.
pub fn branch_name<'a>(branches: impl IntoIterator<Item = &'a str>) -> String {
    free_branch("agent", branches)
}

/// The first of `<prefix>-1`, `<prefix>-2`, ... that is not in `branches`.
pub fn free_branch<'a>(prefix: &str, branches: impl IntoIterator<Item = &'a str>) -> String {
    let taken: Vec<&str> = branches.into_iter().collect();
    (1..)
        .map(|n| format!("{prefix}-{n}"))
        .find(|name| !taken.contains(&name.as_str()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_name_is_the_first_free_one() {
        assert_eq!(branch_name(["main"]), "agent-1");
        assert_eq!(branch_name(["agent-1", "agent-3", "main"]), "agent-2");
    }

    #[test]
    fn a_budget_of_nothing_still_allows_one_step() {
        let none = Budget {
            steps: 0,
            minutes: 0,
        };
        assert_eq!(none.at_least_one().steps, 1);
        assert_eq!(none.at_least_one().time(), Duration::from_secs(60));
    }
}
