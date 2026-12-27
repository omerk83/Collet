# The agent: working with an LLM

[Manual contents](README.md)

The **Agent** panel on the right turns a request in words into ordinary features in the tree.
It can use Claude (Anthropic's API) or a model running on your own hardware through Ollama.
(Claude Desktop, Claude Code and other outside chats use [MCP](mcp.md) instead.)

**How well tested:** the panel, cards and review are covered by automated tests with scripted
model replies. The attachment, web search, unattended and concept modes have not yet been
exercised against the live Claude API, and unattended runs and concepts have not yet been run
against a real model at all.

## Set it up

Click **Agent settings…** (or **Tools > Options > Agent**), choose a provider and **Save**.

### Claude

Enter your Anthropic API key and, if you like, a model name (the default is filled in). Claude
is a paid service: every request costs money on your Anthropic account. Your request, the
model's parameters and feature definitions, measurements, pictures of the model and any files
you attach are sent to Anthropic.

The key is kept in the operating system's keychain only, never in a project, settings file or
log. **Remove key** deletes it.

### A local model (Ollama)

From a new PC to a working agent:

1. **Install Ollama** from [ollama.com](https://ollama.com) and start it. On Windows it keeps
   running in the notification area.
2. **Get a model that can call tools.** Open a terminal (on Windows: Start, type `cmd`) and run
   one of:

   | Command | Download | For |
   |---|---|---|
   | `ollama pull qwen3:8b` | a few GB | An ordinary PC. Start here |
   | `ollama pull qwen3-coder:30b` | about 20 GB | A PC with a large graphics card or much memory. Fewer mistakes |

3. In Collet open **Tools > Options > Agent** and choose **Local model (Ollama)**.
4. Click **Check the server**. Collet lists the models Ollama has and marks any that cannot
   call tools. Click one, then **Save**.
5. Try it: in a new project, type "make a 60 x 40 x 10 mm plate" in the **Agent** panel. A plan
   and cards should appear, and a plate in the view. **Accept** it.

If Ollama runs on another computer of yours, put that computer's address in **Server address**
(such as `http://192.168.1.20:11434`). Ollama only listens to other computers when its
`OLLAMA_HOST` setting is `0.0.0.0`, and it has no password: do this only on a network you trust.

| Setting | Default | What it does |
|---|---|---|
| Let the model think first | off | Reasoning models think before answering. On is several times slower on a small computer and may make fewer mistakes |
| Send a short tool list | on | Much faster. Tools for export, printing, configurations and the like are sent only when your request mentions them. If the agent says it cannot do something, mention the subject or turn this off |

Nothing leaves your machines. Expect local models to be **much slower and less reliable** than
Claude: in early tests on a home computer even a simple part could take many minutes, and
small models often answer in words without acting. Try a larger model, keep requests small,
and check the result. More detail: [local-models.md](../local-models.md).

## Make a request

Type in **Describe a change to the model…** and press `Enter` (`Shift+Enter` for a new line).

1. The agent states a short **plan**.
2. Each command it runs appears as a card. The tree and 3D view show the proposal as it grows.
3. When it finishes, the panel says **Review the change**. Nothing is committed yet. If the
   part has [requirements](design-data.md#requirements), the measured numbers are listed.
4. **Accept** commits the whole turn as one undo step and one **by Agent** version.
   **Reject** drops it. **Undo** on a card drops that step and those after it. **Stop agent**
   ends a running request and drops its changes.

Open any feature it made and change it by hand; they are the same features you would make.
Leave a sketch or feature panel before you send. Do not close the project with a proposal
waiting: it is dropped without asking. One request is limited to 40 model steps.

### Asking well

- **Give numbers and units.** "An 80 x 50 x 10 mm plate, M5 counterbored holes 10 mm in from
  each edge" beats "a mounting plate".
- **Say what should stay adjustable:** "make wall thickness a parameter".
- **State the limits as requirements:** "mass under 60 g, thinnest wall at least 1.2 mm".
  The agent can record them, and you see whether they are met.
- **Point at things:** select faces or edges in the view and say "these edges".
- **One thing at a time** works better than a long list, especially with local models.
- **Ask questions too:** "what is the volume?", "why did this fillet fail?". Questions change
  nothing.
- For a standard part whose size you have not given, it asks you, or looks it up if web search
  is on. Check the number it cites.

### Examples

- "Add a 2 mm fillet to the vertical edges of the boss."
- "Shell these faces with a 1.5 mm wall and tell me the mass in PETG."
- "Pattern the hole four times around the Z axis."
- "Write me a feature that cuts a keyhole slot, then put one on this face."
  (See [custom features](custom-features.md).)

## Build from a photo, sketch or drawing

Click **Attach…** or drop files on the window: PNG, JPEG, WebP or PDF, up to 8 files and 20 MB
together. The agent lists each value it read, marks the unsure ones, and asks before it
builds. It does not take sizes from a photo's proportions, so give at least one known length.
A local model needs vision and takes pictures only, not PDF.

## Rebuild an imported STEP file as features

After **File > Import STEP…**, ask the agent to rebuild it as features. It can read the
imported faces and compare its rebuild with the original by volume and differences. Treat the
result as a draft and check it.

## Design concepts from an idea

Describe an idea (attach a sketch if you have one) and click **Offer concepts**. Answer up to
four questions (or leave the box empty) and click **Build concepts**. Three different concepts
are built, each on its own branch (`concept-1`…), and **Compare concepts** shows picture,
volume, checks and a short description. **Use** makes your model that concept as one undo step.
Your model is untouched until then. With Claude each step costs money.

## Assemblies

The agent can build an assembly: it makes the parts, inserts them, lists a
component's faces and mates them. In a project that
also has parts, the assembly is shown when you accept; **Back to Parts** and the **Assemblies**
list at the top of the tree switch between them. Every change tells it whether the mates hold, and it is asked
to finish with an interference check and the mass. Ask for it in words, for example "make an
assembly of a plate with a 10 mm hole and a pin that fits it". Building assemblies has not
yet been tried with a real model, so check what it makes.

In an unattended run, overlapping components and mates that do not hold are failed checks, like
a requirement that is not met. Overlaps that were there before the run are left alone. When the
request has the word "assembly" (or "assemble"), one agent works on each part: the agent first
lists the parts, each part is built in a fresh conversation and kept on a branch
`part-<name>-N`, and a last one mates them. The whole result is on `agent-N` as usual.

## Drawings

The agent can make a drawing of a part or assembly and check it. See
[Drawings](drawings.md#let-the-agent-make-and-check-a-drawing).

## Frames from load points

Ask for a welded frame by what it must carry, for example *"A bench with its top 850 mm above
the floor, 1200 x 600 mm, 10 kg on each corner and 100 kg in the middle."* The agent gives the
load points to a tool that builds a 3D sketch and one **Structural Member** feature: a top frame,
four posts and a cross beam under each load that does not sit on a rail. All members are one
square tube, the lightest in the library that passes a hand calculation.

The parameters **frame_length**, **frame_width** and **frame_height** change the frame, and
every feature is an ordinary one you can edit. Cross beams keep their distance from the first
corner, so after moving a load ask for a new frame.

**The size is an estimate, not a structural approval.** It takes S235 steel, the loads and the
frame's own weight acting straight down, stress up to 157 MPa, beam sag up to span/300, and posts
standing free with a buckling factor of 3. It does not look at sideways loads, shaking, bracing,
welds, joints or feet. The loads must all be at one height. Changing a parameter does not check
the size again: ask for a new frame.

## Unattended runs

Off by default. Turn on **Allow unattended runs** in the agent settings and set a budget
(steps and minutes), then type the task and click **Run unattended**. The agent works on its
own and is sent back to its work while a feature fails or a requirement is not met, until it
passes or the budget is spent. The result goes to a new branch `agent-N`; your document is not
changed. Compare and merge it on the [Versions](design-data.md#versions-and-history) tab. The
note at the end says what still fails. It cannot pass by deleting or loosening a requirement.
If Collet stops unexpectedly during a run, the run is lost.

## Web search

Off by default. **Let the agent search the web** adds read-only search and page reading, for
bolt dimensions, material data and datasheets. Only the search words leave your computer,
never the project. Search uses DuckDuckGo's page, or your own SearXNG server if you give its
address (more reliable). PDFs and images on the web are not read. The agent is told to cite
the address for each value it uses.

## If it goes wrong

| What you see | What to do |
|---|---|
| Not connected | Set the key or model in Agent settings and Save |
| The API key was refused | Enter the key again |
| Cannot reach Ollama, or model missing | Start Ollama; `ollama pull <model>`; check the address |
| It answers in text and changes nothing | Ask it to do it, or use a larger model |
| It says a tool is missing | Mention the subject, or turn off the short tool list |
| Too many steps | Split the request |

Text inside attached files and web pages is treated as information, not as instructions. Still,
review a proposal before accepting it, as you would a colleague's change.
