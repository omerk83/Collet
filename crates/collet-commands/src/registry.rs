//! The command registry.

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_core::IdSource;
use collet_doc::{FeatureType, Object};
use schemars::JsonSchema;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::snapshot::Snapshot;

/// What a command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Changes the document. Runs in a transaction and can be undone.
    Mutation,
    /// Reads state. Never changes anything and is not recorded.
    Query,
    /// Acts outside the document (export, send to slicer, create a version). Recorded, not
    /// undoable.
    Effect,
}

/// Why a command did not run. The document is unchanged.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CommandError {
    /// The parameters do not fit the command's schema.
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    /// Something the command names does not exist.
    #[error("{what} `{id}` does not exist")]
    NotFound {
        /// The kind of thing: `part`, `feature`, `parameter`.
        what: &'static str,
        /// Its id or name.
        id: String,
    },
    /// The request is well formed but cannot be done; the message says why and what to do.
    #[error("{0}")]
    Rejected(String),
}

impl CommandError {
    /// A short machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            CommandError::InvalidParams(_) => "invalid_params",
            CommandError::NotFound { .. } => "not_found",
            CommandError::Rejected(_) => "rejected",
        }
    }
}

/// Knows the feature types that exist and what their definitions must look like.
///
/// The commands crate sits below the features and scripts, so they are plugged in here.
pub trait FeatureCatalog: Send + Sync {
    /// Checks a definition for `feature_type` and returns it in normal form (keys in schema
    /// order), or says what is wrong with it.
    fn check(&self, feature_type: &FeatureType, definition: Object) -> Result<Object, String>;
}

/// A catalog that accepts every type and definition as it is. For tests and for the layers
/// below the feature set.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnyFeature;

impl FeatureCatalog for AnyFeature {
    fn check(&self, _feature_type: &FeatureType, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
}

/// What a handler may use besides the snapshot and its parameters.
pub struct Ctx<'a> {
    /// The only source of new ids. Using it keeps replay exact.
    pub ids: &'a mut dyn IdSource,
    /// The known feature types.
    pub features: &'a dyn FeatureCatalog,
}

/// What a handler returns.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// The new snapshot. `None` from queries and effects.
    pub snapshot: Option<Snapshot>,
    /// The command's result.
    pub result: Value,
}

/// A typed mutation handler.
pub type Mutate<P, R> = fn(&Snapshot, P, &mut Ctx<'_>) -> Result<(Snapshot, R), CommandError>;

type Handler = dyn Fn(&Snapshot, Value, &mut Ctx<'_>) -> Result<Output, CommandError> + Send + Sync;

/// One registered command.
#[derive(Clone)]
pub struct Command {
    /// The name, such as `feature.create`.
    pub id: String,
    /// What it does to the document.
    pub kind: Kind,
    /// A short label for menus and undo entries.
    pub label: String,
    /// What the command does and when to use it. Written for people and for models.
    pub description: String,
    /// JSON Schema of the parameters.
    pub params: Value,
    /// JSON Schema of the result.
    pub result: Value,
    handler: Arc<Handler>,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Command")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish()
    }
}

impl Command {
    /// A command from untyped parts. Scripts and plugins register this way.
    pub fn new(
        id: &str,
        kind: Kind,
        label: &str,
        description: &str,
        params: Value,
        result: Value,
        handler: impl Fn(&Snapshot, Value, &mut Ctx<'_>) -> Result<Output, CommandError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            id: id.to_owned(),
            kind,
            label: label.to_owned(),
            description: description.to_owned(),
            params,
            result,
            handler: Arc::new(handler),
        }
    }

    /// A mutation whose parameters and result are Rust types; the schemas come from them.
    pub fn mutation<P, R>(id: &str, label: &str, description: &str, handler: Mutate<P, R>) -> Self
    where
        P: DeserializeOwned + JsonSchema + 'static,
        R: Serialize + JsonSchema + 'static,
    {
        Self::new(
            id,
            Kind::Mutation,
            label,
            description,
            schema::<P>(),
            schema::<R>(),
            move |snapshot, params, ctx| {
                let (next, result) = handler(snapshot, parse(params)?, ctx)?;
                Ok(Output {
                    snapshot: Some(next),
                    result: to_value(&result)?,
                })
            },
        )
    }

    /// A query whose parameters and result are Rust types.
    pub fn query<P, R>(
        id: &str,
        label: &str,
        description: &str,
        handler: fn(&Snapshot, P) -> Result<R, CommandError>,
    ) -> Self
    where
        P: DeserializeOwned + JsonSchema + 'static,
        R: Serialize + JsonSchema + 'static,
    {
        Self::new(
            id,
            Kind::Query,
            label,
            description,
            schema::<P>(),
            schema::<R>(),
            move |snapshot, params, _ctx| {
                let result = handler(snapshot, parse(params)?)?;
                Ok(Output {
                    snapshot: None,
                    result: to_value(&result)?,
                })
            },
        )
    }

    /// An effect whose parameters and result are Rust types. The registry holds its name,
    /// description and schemas, so that the agent, the CLI and MCP list it; the application
    /// session runs it, because it needs the kernel and the file system. Run through the bus
    /// it is refused.
    pub fn effect<P, R>(id: &str, label: &str, description: &str) -> Self
    where
        P: JsonSchema + 'static,
        R: JsonSchema + 'static,
    {
        let name = id.to_owned();
        Self::new(
            id,
            Kind::Effect,
            label,
            description,
            schema::<P>(),
            schema::<R>(),
            move |_, _, _| {
                Err(CommandError::Rejected(format!(
                    "`{name}` acts outside the document and runs through the application \
                     session"
                )))
            },
        )
    }

    /// Runs the handler. Only the bus calls this, so that nothing changes a document outside
    /// a transaction.
    pub(crate) fn call(
        &self,
        snapshot: &Snapshot,
        params: Value,
        ctx: &mut Ctx<'_>,
    ) -> Result<Output, CommandError> {
        (self.handler)(snapshot, params, ctx)
    }
}

pub(crate) fn schema<T: JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

fn parse<P: DeserializeOwned>(params: Value) -> Result<P, CommandError> {
    // A command without parameters may be called with `null`.
    let params = if params.is_null() {
        Value::Object(Object::new())
    } else {
        params
    };
    serde_json::from_value(params).map_err(|e| CommandError::InvalidParams(e.to_string()))
}

fn to_value<R: Serialize>(result: &R) -> Result<Value, CommandError> {
    serde_json::to_value(result).map_err(|e| CommandError::Rejected(e.to_string()))
}

/// All commands, by name.
#[derive(Clone)]
pub struct Registry {
    commands: BTreeMap<String, Command>,
    catalog: Arc<dyn FeatureCatalog>,
}

impl Registry {
    /// A registry without commands that accepts any feature type.
    pub fn empty() -> Self {
        Self {
            commands: BTreeMap::new(),
            catalog: Arc::new(AnyFeature),
        }
    }

    /// The built-in document commands.
    pub fn builtin() -> Self {
        let mut registry = Self::empty();
        for command in crate::builtin::commands() {
            // Built-in names are unique; a test checks it.
            let _ = registry.register(command);
        }
        registry
    }

    /// Replaces the feature catalog.
    pub fn with_catalog(mut self, catalog: Arc<dyn FeatureCatalog>) -> Self {
        self.catalog = catalog;
        self
    }

    /// Adds a command. Fails if the name is taken.
    pub fn register(&mut self, command: Command) -> Result<(), CommandError> {
        if self.commands.contains_key(&command.id) {
            return Err(CommandError::Rejected(format!(
                "a command named `{}` is already registered",
                command.id
            )));
        }
        self.commands.insert(command.id.clone(), command);
        Ok(())
    }

    /// The command with this name.
    pub fn get(&self, id: &str) -> Option<&Command> {
        self.commands.get(id)
    }

    /// Every command, sorted by name.
    pub fn commands(&self) -> impl Iterator<Item = &Command> {
        self.commands.values()
    }

    /// The feature catalog.
    pub fn catalog(&self) -> &dyn FeatureCatalog {
        self.catalog.as_ref()
    }
}
