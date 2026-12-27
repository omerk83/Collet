# ADR-0011: The agent is a client of the command bus; provider trait; MCP from the same tool layer

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §11](../architecture.md#11-agent).

## Context

The agent must use the same commands as the UI, be undoable as one step per turn, support
preview with Accept/Reject, work with Anthropic (default), OpenAI and local models, keep keys in
the OS keychain, and be reachable by external agents over MCP.

## Options

- **Embed an agent framework or SDK.** No official Rust SDK for the Claude API exists; generic
  frameworks hide the provider details that matter (thinking blocks, caching, tool results).
- **Run an external agent only (MCP), no built-in loop.** SolidCraft's approach. Cannot give the
  integrated preview, plan and undo experience the brief describes.
- **Own small loop** over a provider trait, with tools generated from the command registry, and
  the same tool layer served over MCP.

## Decision

The last option. `ModelProvider` trait with an Anthropic implementation (Messages API over raw
HTTP with streaming; default model `claude-opus-5-5`; adaptive thinking; strict tool schemas;
append-only history with thinking blocks passed back unchanged; all results of parallel tool
calls returned in one message; `refusal` handled; stable prefix for prompt caching) and an
OpenAI-compatible implementation that also covers Ollama and LM Studio. `ToolLayer` is generated
from the command registry. The loop is plan, act, verify, report, and the system prompt requires
numeric verification before reporting. Each turn runs in one transaction (ADR-0005). The MCP
server (`rmcp`) exposes the same `ToolLayer`. Keys live in the OS keychain (`keyring`) and never
in project files, logs or transcripts.

## Consequences

- A new command or scripted feature is an agent and MCP tool with no extra work.
- `feature_create {type, definition}` instead of one tool per built-in keeps the tool list small
  and cache-stable.
- Provider APIs change; the provider implementation must be re-checked against current
  documentation whenever a model id changes. Agent tests replay recorded responses through a
  mock provider, so they are deterministic and free.
- Tool results must stay compact and structured. That is a design rule for every query command.

## Amendment, 2026-11-16 (R7-4)

The local provider speaks Ollama's own chat API (`/api/chat`), not the OpenAI-compatible
one: tool arguments arrive as whole objects instead of pieces of JSON text. Everything above
the provider is unchanged.
