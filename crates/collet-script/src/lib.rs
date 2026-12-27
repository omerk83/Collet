//! Scripted features: TypeScript on QuickJS inside WebAssembly, bound to [`ModelingApi`].
//!
//! A script declares one feature with `defineFeature({id, params, build})` from the only module
//! it can import, `collet`. [`Script::load`] reads the declaration; [`Script`] is a
//! [`FeatureKind`], so the rebuild runs it like a built-in. Each evaluation gets a fresh
//! WebAssembly instance with its own runtime ([`sandbox`]); the script cannot reach files, the
//! network, time or randomness, and runs under limits for memory, stack and steps ([`Limits`]).
//!
//! The engine's arithmetic, `**` included, is the same on every platform, because it is part of
//! the module; `Math.*` functions are routed to `libm`.

mod host;
pub mod library;
mod sandbox;
mod transpile;

use std::fmt;

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::{Value, json};

use host::Host;
use sandbox::Task;
use transpile::Transpiled;

/// What a script may use. All are checked from outside the script. How deep it may recurse is not
/// set here: the WebAssembly stack bounds it ([`sandbox`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Heap the script may use, in bytes. Default 64 MB.
    pub memory_bytes: usize,
    /// Interrupt-handler calls the script may take (a count of work, not wall time; roughly
    /// one per ten thousand operations). Default 50 000.
    pub max_steps: u64,
    /// Calls to the host (modelling operations). Default 5 000.
    pub max_calls: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            memory_bytes: 64 << 20,
            max_steps: 50_000,
            max_calls: 5_000,
        }
    }
}

/// Which limit stopped a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    /// The heap.
    Memory,
    /// The stack.
    Stack,
    /// The step budget.
    Steps,
}

/// Why a script could not be read or run. The text names the script's own file and line.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ScriptError {
    /// The TypeScript does not parse.
    #[error("{file}:{line}:{column}: {message}")]
    Syntax {
        /// The script.
        file: String,
        /// 1-based line.
        line: u32,
        /// 1-based column.
        column: u32,
        /// What is wrong.
        message: String,
    },
    /// The script threw.
    #[error("{}", runtime_text(file, *line, message))]
    Runtime {
        /// The script.
        file: String,
        /// 1-based line in the script, if the stack named it.
        line: Option<u32>,
        /// The error's message.
        message: String,
    },
    /// A limit stopped the script.
    #[error("{message}")]
    Limit {
        /// Which limit.
        limit: LimitKind,
        /// What happened.
        message: String,
    },
    /// The declaration is not usable.
    #[error("{0}")]
    Definition(String),
}

fn runtime_text(file: &str, line: Option<u32>, message: &str) -> String {
    match line {
        Some(line) => format!("{file}:{line}: {message}"),
        None => format!("{file}: {message}"),
    }
}

/// One input of a scripted feature, as the script declared it.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamSpec {
    /// The key in the feature's definition.
    pub key: String,
    /// The words in front of the field (the key if the script gave none).
    pub label: String,
    /// A sentence of help.
    pub help: String,
    /// False if the definition may leave it out.
    pub required: bool,
    /// What is entered.
    pub kind: SpecKind,
    /// A lower limit, as an expression, for lengths and angles.
    pub min: Option<String>,
    /// An upper limit.
    pub max: Option<String>,
}

/// What a [`ParamSpec`] holds.
#[derive(Debug, Clone, PartialEq)]
pub enum SpecKind {
    /// A length expression.
    Length {
        /// What a new feature starts with.
        default: String,
    },
    /// An angle expression.
    Angle {
        /// What a new feature starts with.
        default: String,
    },
    /// One of a few words.
    Choice {
        /// The words.
        options: Vec<String>,
        /// The one meant when the key is left out.
        default: String,
    },
    /// Faces or edges.
    Select {
        /// Which.
        entity: EntityKind,
        /// Whether a face stands for its edges.
        faces_too: bool,
    },
}

/// A script's declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    /// The feature's id, lower-case words with dashes.
    pub id: String,
    /// The name for people.
    pub name: String,
    /// The ribbon group.
    pub group: String,
    /// A sentence for the agent and the tooltip.
    pub description: String,
    /// The script's version, part of the feature type.
    pub version: String,
    /// The inputs, in the order the script lists them.
    pub params: Vec<ParamSpec>,
}

/// A script that has been read: a feature type.
#[derive(Debug, Clone)]
pub struct Script {
    file: String,
    source: String,
    js: Transpiled,
    limits: Limits,
    definition: Definition,
    type_name: String,
    params: Vec<Param>,
}

impl Script {
    /// Reads a script: strips its types and runs it once, with no modelling API, to get what
    /// `defineFeature` declared. `package` becomes part of the type name,
    /// `script/<package>/<id>@<version>`. `file` names the script in error messages.
    pub fn load(
        package: &str,
        file: &str,
        source: &str,
        limits: Limits,
    ) -> Result<Script, ScriptError> {
        let js = transpile::transpile(file, source)?;
        let described = sandbox::run(&limits, file, &js, Task::Describe, &mut |_, _| {
            Err("modelling operations are not available while the script is being read; do them in build()".to_owned())
        })?;
        let definition = parse_definition(&described)?;
        let type_name = format!("script/{package}/{}@{}", definition.id, definition.version);
        let params = definition.params.iter().map(to_param).collect();
        Ok(Script {
            file: file.to_owned(),
            source: source.to_owned(),
            js,
            limits,
            definition,
            type_name,
            params,
        })
    }

    /// The file name the script was read under, as errors name it.
    pub fn file(&self) -> &str {
        &self.file
    }

    /// What the script declared.
    pub fn definition(&self) -> &Definition {
        &self.definition
    }

    /// Runs `build` against `api`.
    fn run(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let mut host = Host::new(api, feature);
        let mut values = serde_json::Map::new();
        for spec in &self.definition.params {
            let given = feature.definition.get(&spec.key);
            let value = resolve(spec, given, &mut host)?;
            values.insert(spec.key.clone(), value);
        }
        let params = Value::Object(values).to_string();
        let result = sandbox::run(
            &self.limits,
            &self.file,
            &self.js,
            Task::Run(params),
            &mut |op, args| host.call(op, args),
        );
        match result {
            Ok(_) => Ok(()),
            Err(error) => Err(host
                .first_error
                .take()
                .unwrap_or_else(|| FeatureError::invalid(error.to_string()))),
        }
    }
}

/// The value a script's `build` receives for one input.
fn resolve(
    spec: &ParamSpec,
    given: Option<&Value>,
    host: &mut Host<'_>,
) -> Result<Value, FeatureError> {
    let key = &spec.key;
    let expression = |default: &str| match given {
        None | Some(Value::Null) => Ok(default.to_owned()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(_) => Err(FeatureError::invalid(format!(
            "{key}: expected an expression such as \"10 mm\""
        ))),
    };
    match &spec.kind {
        SpecKind::Length { default } => {
            let text = expression(default)?;
            let mm = host.api.length(&text)?;
            check_limits(spec, mm, |e| host.api.length(e))?;
            Ok(json!({ "mm": mm }))
        }
        SpecKind::Angle { default } => {
            let text = expression(default)?;
            let rad = host.api.angle(&text)?;
            check_limits(spec, rad, |e| host.api.angle(e))?;
            Ok(json!({ "rad": rad }))
        }
        SpecKind::Choice { options, default } => match given {
            None | Some(Value::Null) => Ok(json!(default)),
            Some(Value::String(word)) if options.contains(word) => Ok(json!(word)),
            Some(_) => Err(FeatureError::invalid(format!(
                "{key}: expected one of {}",
                options.join(", ")
            ))),
        },
        SpecKind::Select { entity, .. } => {
            if given.is_none() && spec.required {
                return Err(FeatureError::invalid(format!("{key}: missing")));
            }
            let (items, lost) = host
                .select(given)
                .map_err(|e| FeatureError::new(e.kind, format!("{key}: {}", e.message)))?;
            if lost > 0 {
                host.api
                    .warn(format!("{key}: {lost} reference(s) were lost"));
            }
            if items.is_empty() && spec.required {
                return Err(FeatureError::lost(format!("{key}: nothing is selected")));
            }
            let entity = if *entity == EntityKind::Face {
                "face"
            } else {
                "edge"
            };
            Ok(json!({ "entity": entity, "items": items }))
        }
    }
}

fn check_limits(
    spec: &ParamSpec,
    value: f64,
    mut eval: impl FnMut(&str) -> Result<f64, FeatureError>,
) -> Result<(), FeatureError> {
    if let Some(min) = &spec.min {
        let lowest = eval(min)?;
        if value < lowest {
            return Err(FeatureError::invalid(format!(
                "{}: below the minimum of {min}",
                spec.key
            )));
        }
    }
    if let Some(max) = &spec.max {
        let highest = eval(max)?;
        if value > highest {
            return Err(FeatureError::invalid(format!(
                "{}: above the maximum of {max}",
                spec.key
            )));
        }
    }
    Ok(())
}

fn to_param(spec: &ParamSpec) -> Param {
    let kind = match &spec.kind {
        SpecKind::Length { default } => ParamKind::Length {
            default: default.clone(),
        },
        SpecKind::Angle { default } => ParamKind::Angle {
            default: default.clone(),
        },
        SpecKind::Choice { options, default } => ParamKind::Choice {
            options: options.clone(),
            default: default.clone(),
        },
        SpecKind::Select { entity, faces_too } => ParamKind::Select {
            entity: *entity,
            faces_too: *faces_too,
        },
    };
    let param = Param::new(&spec.key, &spec.label, &spec.help, kind);
    if spec.required {
        param
    } else {
        param.optional()
    }
}

impl FeatureKind for Script {
    fn type_name(&self) -> &str {
        &self.type_name
    }

    fn label(&self) -> &str {
        &self.definition.name
    }

    fn revision(&self) -> &str {
        &self.source
    }

    fn params(&self) -> Vec<Param> {
        self.params.clone()
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        if let Some(key) = definition
            .keys()
            .find(|k| !self.definition.params.iter().any(|p| &p.key == *k))
        {
            return Err(format!("unknown key `{key}`"));
        }
        for spec in &self.definition.params {
            let value = definition.get(&spec.key);
            match (&spec.kind, value) {
                (_, None | Some(Value::Null))
                    if spec.required && matches!(spec.kind, SpecKind::Select { .. }) =>
                {
                    return Err(format!("{}: missing", spec.key));
                }
                (
                    SpecKind::Length { .. } | SpecKind::Angle { .. },
                    Some(Value::String(_) | Value::Number(_)),
                ) => {}
                (SpecKind::Length { .. } | SpecKind::Angle { .. }, Some(Value::Null) | None) => {}
                (SpecKind::Length { .. } | SpecKind::Angle { .. }, Some(_)) => {
                    return Err(format!(
                        "{}: expected an expression such as \"10 mm\"",
                        spec.key
                    ));
                }
                (SpecKind::Choice { options, .. }, Some(Value::String(word)))
                    if options.contains(word) => {}
                (SpecKind::Choice { .. }, Some(Value::Null) | None) => {}
                (SpecKind::Choice { options, .. }, Some(_)) => {
                    return Err(format!(
                        "{}: expected one of {}",
                        spec.key,
                        options.join(", ")
                    ));
                }
                (SpecKind::Select { .. }, Some(Value::Array(list))) => {
                    for (i, item) in list.iter().enumerate() {
                        Selection::from_json(item)
                            .map_err(|e| format!("{}[{i}]: {e}", spec.key))?;
                    }
                }
                (SpecKind::Select { .. }, None | Some(Value::Null)) => {}
                (SpecKind::Select { .. }, Some(_)) => {
                    return Err(format!("{}: expected a list of selections", spec.key));
                }
            }
        }
        Ok(definition)
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        self.run(feature, api)
    }
}

impl fmt::Display for Definition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name, self.id)
    }
}

fn parse_definition(text: &str) -> Result<Definition, ScriptError> {
    let bad = |message: String| ScriptError::Definition(message);
    let value: Value = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
    let word = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let mut params = Vec::new();
    for p in value["params"].as_array().cloned().unwrap_or_default() {
        let key = p["key"].as_str().unwrap_or_default().to_owned();
        let has = |name: &str| p[name].as_str().map(str::to_owned);
        let default = has("default").unwrap_or_default();
        let kind = match p["kind"].as_str() {
            Some("length") => SpecKind::Length { default },
            Some("angle") => SpecKind::Angle { default },
            Some("choice") => SpecKind::Choice {
                options: p["options"]
                    .as_array()
                    .map(|l| {
                        l.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
                default,
            },
            Some("select") => SpecKind::Select {
                entity: if p["entity"] == "edge" {
                    EntityKind::Edge
                } else {
                    EntityKind::Face
                },
                faces_too: p["facesToo"] == json!(true),
            },
            other => return Err(bad(format!("params.{key}: unknown input kind {other:?}"))),
        };
        let label = has("label")
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| key.clone());
        params.push(ParamSpec {
            label,
            help: has("help").unwrap_or_default(),
            required: p["optional"] != json!(true),
            kind,
            min: has("min"),
            max: has("max"),
            key,
        });
    }
    Ok(Definition {
        id: word("id"),
        name: word("name"),
        group: word("group"),
        description: word("description"),
        version: word("version"),
        params,
    })
}
