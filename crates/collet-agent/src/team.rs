//! One agent per part (task 19-3), for an unattended request that asks for an assembly.
//!
//! [`Team`] is a [`Provider`] around the real one, so the loop, the window and the benchmark
//! run it as they run one agent. It first asks the model for the list of parts. Each part is
//! then a conversation of its own, which sees only that part's brief: a small model keeps a
//! short history, and no part's mistakes are read by the next. When a part is done it is kept
//! on a branch `part-<name>-N` (the `part_branch` call, which only the team makes). Last, a
//! fresh conversation assembles the parts. The result of the whole request goes on the
//! unattended run's branch as always. A plan with fewer than two parts is not worth a team:
//! the request then goes to the model as it is.

use std::time::Instant;

use collet_app_core::{Session, Snapshot};
use collet_doc::Document;
use serde_json::{Value, json};

use crate::ToolResult;
use crate::provider::{Message, Provider, ProviderError, Reply, Request, Role, Stop, Usage};
use crate::unattended::free_branch;

/// The call that keeps a finished part on its own branch. It is not in the tool list.
pub const PART_BRANCH: &str = "part_branch";

/// The most parts a team builds; a longer list is one agent's work.
const MAX_PARTS: usize = 12;

/// The system prompt of the planning step.
pub const PLAN_SYSTEM: &str = "You plan an assembly for a CAD program. Do not call tools and \
    do not build anything. Answer with one JSON object and nothing else: {\"parts\": \
    [{\"name\": \"Base plate\", \"brief\": \"every dimension, hole position and material of \
    this part, with the parameter names the person asked for\"}], \"fit\": \"how the parts \
    go together: which faces meet, which holes line up, where each sits\"}. One entry per \
    different part; a part used several times is listed once, and `fit` says how many. Each \
    brief must be complete on its own, with mating sizes that agree between parts.";

/// Who the model is being asked as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Plan,
    /// Building part `.0`.
    Part(usize),
    /// Waiting for part `.0` to be kept on its branch.
    Kept(usize),
    Assemble,
    /// The request goes through unchanged.
    Through,
}

#[derive(Debug, Clone)]
struct PartPlan {
    name: String,
    brief: String,
}

/// The parts and how they fit, read from the model's answer.
fn plan_of(text: &str) -> Option<(Vec<PartPlan>, String)> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let value: Value = serde_json::from_str(text.get(start..=end)?).ok()?;
    let parts: Vec<PartPlan> = value["parts"]
        .as_array()?
        .iter()
        .filter_map(|p| {
            Some(PartPlan {
                name: p["name"].as_str()?.trim().to_owned(),
                brief: p["brief"].as_str()?.to_owned(),
            })
        })
        .filter(|p| !p.name.is_empty())
        .collect();
    let fit = value["fit"].as_str().unwrap_or_default().to_owned();
    ((2..=MAX_PARTS).contains(&parts.len())).then_some((parts, fit))
}

/// A team of agents behind one [`Provider`].
pub struct Team {
    inner: Box<dyn Provider>,
    stage: Stage,
    /// Where the current stage's own messages begin in the run's history.
    start: usize,
    /// The first message of the current stage.
    brief: Option<Message>,
    /// The person's request, as the run sent it.
    asked: Option<Message>,
    parts: Vec<PartPlan>,
    fit: String,
    /// What each finished part's agent said last.
    said: Vec<String>,
}

impl Team {
    /// A team that asks `inner`.
    pub fn new(inner: Box<dyn Provider>) -> Team {
        Team {
            inner,
            stage: Stage::Plan,
            start: 0,
            brief: None,
            asked: None,
            parts: Vec::new(),
            fit: String::new(),
            said: Vec::new(),
        }
    }

    /// True for a request a team is meant for.
    pub fn wanted(request: &str) -> bool {
        request.to_lowercase().contains("assembl")
    }

    fn part_brief(&self, index: usize) -> Message {
        let part = &self.parts[index];
        Message::user(&format!(
            "Build one part and nothing else. Make it with `part_create`, named exactly \
             `{}`.\n{}\nOther parts are built by others. When it is built and checked, say in \
             one or two lines what you made and the sizes that other parts must fit.",
            part.name, part.brief
        ))
    }

    fn assembly_brief(&self) -> Message {
        let mut text = String::from(
            "The parts are built. Put them together: make the assembly, insert each part as \
             often as needed, mate them, and check interference and mass.\n\nThe request was:\n",
        );
        for block in self.asked.iter().flat_map(|m| &m.content) {
            if let Some(piece) = block["text"].as_str() {
                text.push_str(piece);
                text.push('\n');
            }
        }
        text.push_str(&format!("\nHow they fit: {}\n\nParts:", self.fit));
        for (part, said) in self.parts.iter().zip(&self.said) {
            text.push_str(&format!("\n- {}: {}", part.name, said.trim()));
        }
        Message::user(&text)
    }

    /// Asks the model as the current stage's agent: its brief, then its own messages.
    fn ask(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        let mut messages: Vec<Message> = self.brief.iter().cloned().collect();
        messages.extend_from_slice(request.messages.get(self.start..).unwrap_or_default());
        self.inner.complete(
            &Request {
                system: request.system,
                tools: request.tools,
                messages: &messages,
            },
            on_text,
        )
    }

    fn begin(&mut self, stage: Stage, request: &Request<'_>) {
        self.stage = stage;
        self.start = request.messages.len();
        self.brief = Some(match stage {
            Stage::Part(index) => self.part_brief(index),
            _ => self.assembly_brief(),
        });
    }

    /// A part agent's reply: passed on while it works; when it stops, its part is kept.
    fn part_reply(&mut self, index: usize, reply: Reply) -> Reply {
        if reply.stop == Stop::ToolUse && !reply.tool_calls().is_empty() {
            return reply;
        }
        self.said.push(reply.text());
        self.stage = Stage::Kept(index);
        let mut content = reply.content;
        content.push(json!({
            "type": "tool_use",
            "id": format!("team_part_{index}"),
            "name": PART_BRANCH,
            "input": {"part": self.parts[index].name},
        }));
        Reply {
            content,
            stop: Stop::ToolUse,
        }
    }
}

impl Provider for Team {
    fn complete(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        match self.stage {
            Stage::Plan => {
                self.asked = request
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == Role::User)
                    .cloned();
                let plan = self.inner.complete(
                    &Request {
                        system: PLAN_SYSTEM,
                        tools: &[],
                        messages: request.messages,
                    },
                    &mut |_| {},
                )?;
                let Some((parts, fit)) = plan_of(&plan.text()) else {
                    self.stage = Stage::Through;
                    return self.inner.complete(request, on_text);
                };
                let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
                on_text(&format!("Parts, one agent each: {}.\n\n", names.join(", ")));
                self.parts = parts;
                self.fit = fit;
                self.begin(Stage::Part(0), request);
                let reply = self.ask(request, on_text)?;
                Ok(self.part_reply(0, reply))
            }
            Stage::Part(index) => {
                let reply = self.ask(request, on_text)?;
                Ok(self.part_reply(index, reply))
            }
            Stage::Kept(index) => {
                on_text("\n\n");
                if index + 1 < self.parts.len() {
                    self.begin(Stage::Part(index + 1), request);
                    let reply = self.ask(request, on_text)?;
                    Ok(self.part_reply(index + 1, reply))
                } else {
                    self.begin(Stage::Assemble, request);
                    self.ask(request, on_text)
                }
            }
            Stage::Assemble => self.ask(request, on_text),
            Stage::Through => self.inner.complete(request, on_text),
        }
    }

    fn set_deadline(&mut self, deadline: Instant) {
        self.inner.set_deadline(deadline);
    }

    fn usage(&self) -> Option<Usage> {
        self.inner.usage()
    }
}

/// The document as it was before the request, with one part the request made or changed.
fn with_part(session: &Session, wanted: &str) -> Option<(String, Snapshot)> {
    let working = session.working_snapshot();
    let part = working
        .project
        .documents
        .iter()
        .find(|d| {
            matches!(d, Document::Part(_))
                && (d.id().to_string() == wanted || d.name() == Some(wanted))
        })?
        .clone();
    let mut out = session.bus().committed().clone();
    out.project.parameters = working.project.parameters.clone();
    out.project.documents.retain(|d| d.id() != part.id());
    let name = part.name().unwrap_or(wanted).to_owned();
    out.project.documents.push(part);
    Some((name, out))
}

/// `part_branch`: records one part on a branch of its own.
pub(crate) fn keep_part(session: &mut Session, arguments: &Value) -> ToolResult {
    let wanted = arguments["part"].as_str().unwrap_or_default();
    let Some((name, snapshot)) = with_part(session, wanted) else {
        return ToolResult::error("not_found", format!("part `{wanted}` was not built"));
    };
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    let kept = session.branches().and_then(|branches| {
        let branch = free_branch(
            &format!("part-{}", if slug.is_empty() { "part" } else { slug }),
            branches.iter().map(|b| b.name.as_str()),
        );
        session.commit_to_branch(&branch, &format!("Agent: {name}"), &snapshot)?;
        Ok(branch)
    });
    match kept {
        Ok(branch) => ToolResult::ok(json!({"part": name, "branch": branch})),
        Err(e) => ToolResult::error("failed", e),
    }
}

#[cfg(test)]
mod tests {
    use super::plan_of;

    #[test]
    fn a_plan_is_read_from_the_words_around_it() {
        let said = "Here it is:\n```json\n{\"parts\": [{\"name\": \"Plate\", \"brief\": \"a\"}, \
                    {\"name\": \"Pin\", \"brief\": \"b\"}], \"fit\": \"pin in plate\"}\n```";
        let (parts, fit) = plan_of(said).expect("a plan");
        assert_eq!(parts.len(), 2);
        assert_eq!(fit, "pin in plate");
        assert!(plan_of("{\"parts\": [{\"name\": \"Plate\", \"brief\": \"a\"}]}").is_none());
        assert!(plan_of("no idea").is_none());
    }
}
