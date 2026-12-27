//! The MCP side: the `rmcp` server handler, which runs each tool call in the Collet window
//! that has the project open, or on the project folder itself when no window has it.
//!
//! Each call decides afresh where it goes:
//!
//! 1. A window serves the project (`collet_agent::live`): the call is forwarded to it and
//!    runs on the window's session. Nothing here touches the folder.
//! 2. No window: the call takes the project's lock for its duration
//!    (`collet_app_core::ProjectLock`), runs on this server's own session and saves. If the
//!    files changed since this session last saw them (a window had the project open in
//!    between), the session is opened again from the files first. An edit is refused while
//!    there is unsaved work to recover, which only the window can settle.
//!
//! The project is a folder, a `.colletprt` or a `.colletasm` file.
//!
//! If the window closes while a client is connected to it, the next call is not run and says
//! so; the calls after it work on the folder.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use collet_agent::live::{Client, LiveError};
use collet_agent::{INSTRUCTIONS, ToolLayer, ToolResult, WINDOW_INSTRUCTIONS};
use collet_app_core::{
    KernelChoice, LockError, Modeler, ProjectLock, Session, SessionError, has_recovery, is_package,
    registry,
};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;

/// Where the project is and how to build it.
pub struct Project {
    /// The project folder or file.
    pub folder: PathBuf,
    /// The kernel for calls that run here.
    pub kernel: KernelChoice,
    /// Whether calls that run here may change anything. No window is there to ask the
    /// person, so the person says it once, where they set this server up.
    pub allow_edits: bool,
}

/// The connection to the window, or this server's own session, and the tools.
struct State {
    project: Project,
    /// The window serving the project, while connected.
    window: Option<Client>,
    /// This server's session, for calls that run here. `None` until one does.
    session: Option<Session>,
    /// The tools as they run here.
    layer: ToolLayer,
    /// The client's name, once known.
    client: Option<String>,
    /// True once the window was told the client's name.
    introduced: bool,
}

/// The server handler.
#[derive(Clone)]
pub struct Server {
    state: Arc<Mutex<Option<State>>>,
    tools: Arc<Vec<Tool>>,
    instructions: &'static str,
}

/// How the server starts: driving a window, or on the folder.
pub enum Start {
    /// A window serves the project.
    Window(Client),
    /// No window: the session opened on the folder.
    Folder(Box<Session>),
}

impl Server {
    /// A server for `project`, started as `start` says.
    pub fn new(project: Project, start: Start) -> Result<Self, String> {
        let kinds = match &start {
            // A session knows its project's scripts as well.
            Start::Folder(session) => session.kinds(),
            Start::Window(_) => Modeler::new(project.kernel)
                .ok_or_else(|| format!("this build has no `{}` kernel", project.kernel.name()))?
                .kinds(),
        };
        let mut layer = ToolLayer::from_parts(&registry(), kinds);
        layer.set_origin("mcp");
        let (window, session, tools, instructions) = match start {
            Start::Window(mut client) => {
                let (tools, _) = client.tools().map_err(|e| e.to_string())?;
                (Some(client), None, tools, WINDOW_INSTRUCTIONS)
            }
            Start::Folder(session) => (None, Some(*session), layer.tools().to_vec(), INSTRUCTIONS),
        };
        let tools = tools.iter().map(mcp_tool).collect();
        Ok(Self {
            state: Arc::new(Mutex::new(Some(State {
                project,
                window,
                session,
                layer,
                client: None,
                introduced: false,
            }))),
            tools: Arc::new(tools),
            instructions,
        })
    }

    /// Ends the session: removes the journal if everything is saved, as it always is after
    /// a call that ran here.
    pub fn close(&self) -> Result<(), String> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match state.and_then(|state| state.session) {
            Some(session) => end(session),
            None => Ok(()),
        }
    }
}

/// A tool as MCP lists it.
fn mcp_tool(tool: &collet_agent::Tool) -> Tool {
    let schema: JsonObject = match &tool.input_schema {
        Value::Object(map) => map.clone(),
        _ => JsonObject::new(),
    };
    let annotations = ToolAnnotations::new()
        .read_only(!tool.mutating)
        .destructive(false);
    let mut out = Tool::new(tool.name.clone(), tool.description.clone(), schema);
    out.annotations = Some(annotations);
    out
}

fn error(code: &str, message: &str) -> ToolResult {
    ToolResult::error(code, message)
}

impl State {
    /// Runs one call where it belongs (see the module documentation).
    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        if self.window.is_none()
            && let Some(client) = Client::connect(&self.project.folder)
        {
            // A window has opened the project since the last call: this session's view of
            // the files is about to go stale.
            self.window = Some(client);
            self.introduced = false;
            if let Some(session) = self.session.take() {
                let _ = end(session);
            }
        }
        match self.window.as_mut() {
            Some(window) => {
                if !self.introduced
                    && let Some(name) = &self.client
                {
                    self.introduced = window.hello(name).is_ok();
                }
                match window.call(tool, arguments) {
                    Ok(result) => result,
                    Err(LiveError::Closed) => {
                        self.window = None;
                        error(
                            "window_closed",
                            &format!(
                                "The Collet window that had the project open has closed, so \
                                 `{tool}` was not run. Changes the user did not save in the \
                                 window are not in the project files. Calls from now on work \
                                 on {} directly: read `model_tree` again first.",
                                self.project.folder.display()
                            ),
                        )
                    }
                    Err(e) => error("window_error", &e.to_string()),
                }
            }
            None => self.call_here(tool, arguments),
        }
    }

    /// Runs a call on this server's own session, holding the project's lock meanwhile.
    fn call_here(&mut self, tool: &str, arguments: Value) -> ToolResult {
        let location = self.project.folder.clone();
        let edit = self.layer.tool(tool).is_some_and(|t| t.mutating);
        if edit && !self.project.allow_edits {
            return read_only();
        }
        if edit && has_recovery(&location) {
            return unsaved_work();
        }
        // A folder is locked here; a package's session locks its working copy itself.
        let _lock = match (!is_package(&location)).then(|| ProjectLock::acquire(&location)) {
            None => None,
            Some(Ok(lock)) => Some(lock),
            Some(Err(LockError::Busy(_))) => return busy(),
            Some(Err(e)) => return error("lock_failed", &e.to_string()),
        };
        let current = match self.session.as_mut() {
            None => false,
            Some(session) => match session.resume() {
                Ok(true) => is_package(&location) || session.matches_disk().unwrap_or(false),
                Ok(false) => false,
                Err(SessionError::Lock(LockError::Busy(_))) => return busy(),
                Err(e) => return error("open_failed", &e.to_string()),
            },
        };
        if !current {
            // Dropped, not closed: closing a stale package session would remove the working
            // copy that the next one opens.
            self.session = None;
            match open(&self.project) {
                Ok(session) => self.session = Some(session),
                Err(SessionError::Lock(LockError::Busy(_))) => return busy(),
                Err(e) => return error("open_failed", &format!("{}: {e}", location.display())),
            }
        }
        let Some(session) = self.session.as_mut() else {
            return error("open_failed", "no session");
        };
        if let Err(e) = session.resume() {
            return error("open_failed", &e.to_string());
        }
        // A save that never reached the file leaves the session unsaved as it opens.
        let result = if edit && !current && session.is_dirty() {
            unsaved_work()
        } else {
            self.layer.call(session, tool, arguments)
        };
        session.pause();
        result
    }
}

fn busy() -> ToolResult {
    error(
        "busy",
        "The project is open in another program that does not take calls from here (another \
         collet-mcp in the middle of a call, or a Collet window that could not serve it). \
         Nothing was changed; try again later.",
    )
}

fn read_only() -> ToolResult {
    error(
        "read_only",
        "No Collet window has the project open, so nobody can be asked, and this server was \
         not set up to change it on its own. Nothing was changed. Ask the user to open the \
         project in Collet, or to add --allow-edits to the server's arguments.",
    )
}

fn unsaved_work() -> ToolResult {
    error(
        "unsaved_work",
        "This project has unsaved work left by a session that stopped before saving, so it \
         was not changed. Ask the user to open it in Collet and recover or discard that work, \
         then try again.",
    )
}

/// Ends a session: closes it, unless another program has taken the project since.
fn end(mut session: Session) -> Result<(), String> {
    match session.resume() {
        Ok(true) => session.close().map_err(|e| e.to_string()),
        _ => Ok(()),
    }
}

/// Opens the project for calls that run here; a package is left unlocked until a call.
pub fn open(project: &Project) -> Result<Session, SessionError> {
    let mut session = Session::open(&project.folder)?;
    if let Err(e) = session.use_kernel(project.kernel) {
        let _ = session.discard();
        return Err(e);
    }
    Ok(session)
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("collet", env!("CARGO_PKG_VERSION")))
            .with_instructions(self.instructions)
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
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(state) = guard.as_mut() else {
            return Err(ErrorData::internal_error("the session has ended", None));
        };
        if state.client.is_none()
            && let Some(peer) = context.peer.peer_info()
        {
            let name = peer.client_info.name.clone();
            state.layer.set_origin(&format!("mcp/{name}"));
            state.client = Some(name);
        }
        let arguments = request.arguments.map_or(Value::Null, Value::Object);
        let result = state.call(&request.name, arguments);
        let images = result.images;
        let mut out = if result.is_error {
            CallToolResult::structured_error(result.value)
        } else {
            CallToolResult::structured(result.value)
        };
        // Pictures follow the text as image content.
        out.content.extend(
            images
                .iter()
                .map(|i| ContentBlock::image(i.base64(), i.media_type.clone())),
        );
        Ok(out.into())
    }
}

/// Serves until the client closes the pipe.
pub fn serve(server: Server) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| format!("starting the runtime: {e}"))?;
    let handle = server.clone();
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
    let closed = handle.close();
    served.and(closed)
}
