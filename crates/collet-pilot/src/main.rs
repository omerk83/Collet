//! `collet-pilot`: serves the headless window to an MCP client (an agent) over stdio, so
//! it can click through Collet and run the plain-language scripts in `tests/pilot/`.
//!
//! ```text
//! collet-pilot --project <folder> [--kernel occt|solidcore|mock] [--shots <folder>]
//! ```
//!
//! Needs a graphics adapter (a software one will do). The window lives on its own thread;
//! calls reach it through a channel. Standard output carries protocol messages only.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use collet_app_core::KernelChoice;
use collet_pilot::{Pilot, ToolInfo};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, JsonObject,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;

const USAGE: &str = "usage: collet-pilot --project <folder> [--kernel occt|solidcore|mock] \
                     [--shots <folder>] [--agent-script <file.json>]";

const INSTRUCTIONS: &str = "You are testing the Collet window. Start with `ui_tree` (use \
`filter`) to see what is on screen, act with ui_click / ui_drag / ui_type / ui_key, and check \
with `ui_screenshot` and the model tools (`model_tree`, `mass_properties`). Find elements by \
label; the 3D view has several nodes labelled `3D view`: click it by x,y. Report each step \
as pass or fail with what you saw.";

type Job = (String, Value, Sender<Result<Value, String>>);

#[derive(Clone)]
struct Server {
    jobs: Arc<Mutex<Sender<Job>>>,
    tools: Arc<Vec<Tool>>,
}

fn mcp_tool(info: &ToolInfo) -> Tool {
    let schema: JsonObject = match &info.schema {
        Value::Object(map) => map.clone(),
        _ => JsonObject::new(),
    };
    let mut tool = Tool::new(info.name.clone(), info.description.clone(), schema);
    tool.annotations = Some(
        ToolAnnotations::new()
            .read_only(info.read_only)
            .destructive(false),
    );
    tool
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "collet-pilot",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.as_ref().clone()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|t| t.name == name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let (reply, answer) = channel();
        let arguments = request.arguments.map_or(Value::Null, Value::Object);
        self.jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send((request.name.to_string(), arguments, reply))
            .map_err(|_| ErrorData::internal_error("the window has stopped", None))?;
        let result = answer
            .recv()
            .map_err(|_| ErrorData::internal_error("the window has stopped", None))?;
        let out = match result {
            Ok(value) => CallToolResult::structured(value),
            Err(message) => CallToolResult::structured_error(serde_json::json!({"error": message})),
        };
        Ok(out.into())
    }
}

type ParsedArgs = (PathBuf, Option<KernelChoice>, PathBuf, Option<PathBuf>);

fn parse(args: &[String]) -> Result<ParsedArgs, String> {
    let (mut project, mut kernel, mut shots, mut agent_script) = (None, None, None, None);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--project" => project = Some(PathBuf::from(iter.next().ok_or(USAGE)?)),
            "--shots" => shots = Some(PathBuf::from(iter.next().ok_or(USAGE)?)),
            "--agent-script" => agent_script = Some(PathBuf::from(iter.next().ok_or(USAGE)?)),
            "--kernel" => {
                let name = iter.next().ok_or(USAGE)?;
                kernel = Some(
                    KernelChoice::named(name)
                        .ok_or("--kernel: expected `occt`, `solidcore` or `mock`")?,
                );
            }
            "--help" | "-h" => return Err(USAGE.to_owned()),
            _ => return Err(format!("unexpected argument `{arg}`\n\n{USAGE}")),
        }
    }
    let project = project.ok_or(USAGE)?;
    let shots = shots.unwrap_or_else(|| project.join("pilot-shots"));
    Ok((project, kernel, shots, agent_script))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--probe") {
        // Exit 0 if this machine has a graphics adapter (for the tests).
        return if collet_pilot::can_draw() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    let (project, kernel, shots, agent_script) = match parse(&args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let provider: Option<Arc<dyn collet_agent::provider::ProviderFactory>> = match agent_script {
        Some(path) => match collet_pilot::script::FileScriptFactory::load(&path) {
            Ok(factory) => Some(Arc::new(factory)),
            Err(message) => {
                eprintln!("collet-pilot: {message}");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    let (jobs, inbox) = channel::<Job>();
    let (ready, started) = channel();
    // The window and everything it holds stay on this one thread.
    let window = std::thread::spawn(move || {
        let mut pilot = match Pilot::with_provider(project, kernel, shots, provider) {
            Ok(pilot) => pilot,
            Err(message) => {
                let _ = ready.send(Err(message));
                return;
            }
        };
        let tools: Vec<Tool> = pilot.tools().iter().map(mcp_tool).collect();
        let _ = ready.send(Ok(tools));
        while let Ok((tool, args, reply)) = inbox.recv() {
            let _ = reply.send(pilot.call(&tool, &args));
        }
    });
    let tools = match started.recv() {
        Ok(Ok(tools)) => tools,
        Ok(Err(message)) => {
            eprintln!("collet-pilot: {message}");
            return ExitCode::from(2);
        }
        Err(_) => {
            eprintln!("collet-pilot: the window thread ended");
            return ExitCode::from(2);
        }
    };
    let server = Server {
        jobs: Arc::new(Mutex::new(jobs)),
        tools: Arc::new(tools),
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("collet-pilot: starting the runtime: {e}");
            return ExitCode::from(1);
        }
    };
    let served = runtime.block_on(async move {
        let running = server
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| format!("starting: {e}"))?;
        running
            .waiting()
            .await
            .map(|_| ())
            .map_err(|e| format!("serving: {e}"))
    });
    drop(runtime);
    let _ = window.join();
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("collet-pilot: {message}");
            ExitCode::from(1)
        }
    }
}
