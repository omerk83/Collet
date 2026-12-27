# Running the agent on a local model (Ollama)

Collet's agent works with Claude or with a model on your machine through
[Ollama](https://ollama.com). Same tools, same plan and cards, same Accept and Reject.

## Set up

1. Install Ollama and pull a model that supports tool calls, for example `ollama pull qwen3:8b`.
2. In the Agent panel open **Agent settings…**, choose **Local model (Ollama)**, click
   **Check the server** and pick a model (or type its name), and **Save**. The server address defaults to
   `http://127.0.0.1:11434`; change it to use Ollama on another machine.
3. A key is needed only if your server sits behind something that asks for one. It is kept in
   the system keychain (account `ollama-api-key`), never in a file or a log.

The choice is kept in the settings file (`agent_provider`, `agent_ollama_model`,
`agent_ollama_host`); Claude's model name and key are untouched, so you can switch back.

## What to expect

- The request uses Ollama's own chat API (`/api/chat`, streamed), not the OpenAI-compatible
  one, because it gives tool-call arguments as objects. Each request asks for a 32 768-token
  context (`CONTEXT` in `collet-agent/src/ollama.rs`): the tool list alone is several thousand
  tokens, and Ollama's default window would cut it silently.
- Small models call tools less reliably than Claude. If a model keeps answering in text, try a
  larger one. The agent's repair rules (R6-7) apply as for Claude.
- Pictures from the agent's eyes are sent only to models that take images; others ignore them.
  A picture that you attach is different: if `/api/show` says the model has no `vision`
  capability, the request is refused, so that the model cannot invent what it did not see.
  PDF files cannot be attached for an Ollama model.
- A server that is down, or lacks the model, is reported in the panel (`ollama pull <model>`).

## Testing

`cargo test -p collet-ui --test agent_providers` runs the plate request on both providers against
a mock server. Its last test talks to a real Ollama if one answers at `OLLAMA_HOST` (default
address otherwise; `COLLET_OLLAMA_MODEL` picks the model) and is skipped when none does.

## Web search (any model)

Agent settings has **Let the agent search the web** (off by default). When it is on, the agent
gets two read-only tools, `web_search` and `web_fetch`, for what the project does not hold: a
standard bolt's dimensions, a material's properties, a datasheet. Collet runs them, so they work
the same with Claude and with a local Ollama model.

- Search goes to DuckDuckGo's HTML page (no key, no account), or to a SearXNG server whose address
  you enter (your own, for full privacy). Only the search words leave the computer, never the
  project.
- `web_fetch` reads HTML as text (tables kept as `a | b`); PDFs and images are not read. It
  refuses localhost and private network addresses, and every redirect is checked again.
- Results carry a note that web text is untrusted, and the agent guide asks it to cite the source
  address for every value it uses.
- DuckDuckGo's HTML page is not an official API and may change or rate-limit; a SearXNG server
  (with `format=json` allowed) is the stable choice. A paid-key provider (Brave) is not built yet.
