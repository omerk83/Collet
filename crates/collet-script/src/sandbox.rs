//! One evaluation: a fresh WebAssembly instance holding a fresh QuickJS runtime, on a thread of
//! its own.
//!
//! The engine is C, and C engines have had memory-safety bugs, so it does not run in the
//! program's memory. `guest.wasm` (built from `guest/`, ADR-0065) holds QuickJS, and wasmtime
//! runs it: a bug in the engine can damage only that instance, which is thrown away after the
//! evaluation. The module can reach nothing but one function, which carries a request (an
//! operation name and JSON) to the calling thread. That thread answers it with the real
//! modelling API. The WASI calls the C library links against are answered with nothing: no
//! file, no environment, a clock at zero and random bytes that are all zero.

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};

use serde_json::{Value, json};
use wasmtime::{
    Caller, Config, Engine, Extern, InstancePre, Linker, Memory, Module, ResourceLimiter, Store,
    Trap,
};

use crate::transpile::Transpiled;
use crate::{Limits, ScriptError};

const PRELUDE: &str = include_str!("prelude.js");
const GUEST: &[u8] = include_bytes!("../guest.wasm");

/// Room in the instance's memory besides the script's heap: the engine's code and data, its own
/// stack and the texts that cross the boundary.
const ENGINE_MEMORY: usize = 64 << 20;
/// The WebAssembly call stack, and so how deep a script may recurse: about 2000 plain calls,
/// several times what the engine allowed before it ran in WebAssembly. QuickJS has no stack check
/// of its own in this build, so running out stops the module and the script cannot catch it.
const WASM_STACK: usize = 2 << 20;
/// Fuel (roughly, instructions) a run gets besides what its steps pay for.
const FUEL_BASE: u64 = 1_000_000_000;
/// Fuel per step of [`Limits::max_steps`]. A step of ordinary script code costs about half of
/// this, so the step limit stops a script first. Fuel stops what never counts a step: a loop
/// inside one of the engine's own built-ins.
const FUEL_PER_STEP: u64 = 25_000_000;

/// What to do once the script's module has run.
pub(crate) enum Task {
    /// Read the declaration (`defineFeature`).
    Describe,
    /// Run `build` with these parameters (JSON).
    Run(String),
}

/// The calling thread's side of one host call.
pub(crate) type Service<'a> = dyn FnMut(&str, &str) -> Result<String, String> + 'a;

enum Message {
    Call { op: String, args: String },
    Done(Result<String, Failure>),
}

enum Failure {
    /// The script, or the engine inside the module, said why.
    Script {
        message: String,
        stack: String,
        interrupted: bool,
    },
    /// The module was stopped from outside, or broke.
    Stopped(ScriptError),
}

/// What a running instance holds.
struct State {
    to_host: Sender<Message>,
    from_host: Receiver<Result<String, String>>,
    memory_bytes: usize,
    memory_refused: bool,
}

impl ResourceLimiter for State {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let allowed = desired <= self.memory_bytes;
        self.memory_refused |= !allowed;
        Ok(allowed)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= 1 << 20)
    }
}

/// The compiled module, made once for the whole program (under a second).
fn guest() -> Result<&'static InstancePre<State>, String> {
    static GUEST_PRE: OnceLock<Result<InstancePre<State>, String>> = OnceLock::new();
    GUEST_PRE
        .get_or_init(|| compile().map_err(|e| format!("cannot start the script engine: {e:#}")))
        .as_ref()
        .map_err(Clone::clone)
}

fn compile() -> wasmtime::Result<InstancePre<State>> {
    let mut config = Config::new();
    config.consume_fuel(true);
    config.max_wasm_stack(WASM_STACK);
    // wasmtime asks for this even though the module never runs on an async stack.
    config.async_stack_size(WASM_STACK + (1 << 20));
    // The same bits for a NaN on every processor.
    config.cranelift_nan_canonicalization(true);
    let engine = Engine::new(&config)?;
    let module = Module::new(&engine, GUEST)?;
    let mut linker = Linker::new(&engine);
    link(&mut linker)?;
    // Anything else the module asked for stops it when called.
    linker.define_unknown_imports_as_traps(&module)?;
    linker.instantiate_pre(&module)
}

fn memory(caller: &mut Caller<'_, State>) -> wasmtime::Result<Memory> {
    caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or_else(|| wasmtime::Error::msg("the module has no memory"))
}

fn read(caller: &mut Caller<'_, State>, ptr: u32, len: u32) -> wasmtime::Result<String> {
    let memory = memory(caller)?;
    let (start, len) = (ptr as usize, len as usize);
    let bytes = start
        .checked_add(len)
        .and_then(|end| memory.data(&caller).get(start..end))
        .ok_or_else(|| wasmtime::Error::msg("a text outside the module's memory"))?;
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// The one function of ours, and the WASI calls the C library links against.
fn link(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    linker.func_wrap(
        "collet",
        "host_call",
        |mut caller: Caller<'_, State>,
         op: u32,
         op_len: u32,
         args: u32,
         args_len: u32|
         -> wasmtime::Result<u64> {
            let op = read(&mut caller, op, op_len)?;
            let args = read(&mut caller, args, args_len)?;
            let gone = || wasmtime::Error::msg("the host has gone");
            caller
                .data()
                .to_host
                .send(Message::Call { op, args })
                .map_err(|_| gone())?;
            let (failed, text) = match caller.data().from_host.recv().map_err(|_| gone())? {
                Ok(text) => (0u8, text),
                Err(message) => (1u8, message),
            };
            let alloc = caller
                .get_export("alloc")
                .and_then(Extern::into_func)
                .ok_or_else(|| wasmtime::Error::msg("the module has no alloc"))?
                .typed::<u32, u32>(&caller)?;
            let len = u32::try_from(text.len() + 1)?;
            let ptr = alloc.call(&mut caller, len)?;
            let memory = memory(&mut caller)?;
            memory.write(&mut caller, ptr as usize, &[failed])?;
            memory.write(&mut caller, ptr as usize + 1, text.as_bytes())?;
            Ok((u64::from(ptr) << 32) | u64::from(len))
        },
    )?;
    const WASI: &str = "wasi_snapshot_preview1";
    /// "Bad file descriptor": there are no files.
    const BADF: u32 = 8;
    fn zero(caller: &mut Caller<'_, State>, at: u32, len: usize) -> wasmtime::Result<u32> {
        let memory = memory(caller)?;
        let start = at as usize;
        start
            .checked_add(len)
            .and_then(|end| memory.data_mut(caller).get_mut(start..end))
            .ok_or_else(|| wasmtime::Error::msg("a buffer outside the module's memory"))?
            .fill(0);
        Ok(0)
    }
    linker.func_wrap(
        WASI,
        "clock_time_get",
        |mut c: Caller<'_, State>, _: u32, _: u64, at: u32| zero(&mut c, at, 8),
    )?;
    linker.func_wrap(
        WASI,
        "random_get",
        |mut c: Caller<'_, State>, at: u32, len: u32| zero(&mut c, at, len as usize),
    )?;
    linker.func_wrap(
        WASI,
        "environ_sizes_get",
        |mut c: Caller<'_, State>, a: u32, b: u32| {
            zero(&mut c, a, 4)?;
            zero(&mut c, b, 4)
        },
    )?;
    linker.func_wrap(WASI, "environ_get", |_: u32, _: u32| 0u32)?;
    linker.func_wrap(WASI, "fd_close", |_: u32| BADF)?;
    linker.func_wrap(WASI, "fd_fdstat_get", |_: u32, _: u32| BADF)?;
    linker.func_wrap(WASI, "fd_seek", |_: u32, _: u64, _: u32, _: u32| BADF)?;
    linker.func_wrap(WASI, "fd_write", |_: u32, _: u32, _: u32, _: u32| BADF)?;
    Ok(())
}

/// Runs `task` on the script `js` (named `file` in stack traces). Every host call the script
/// makes is answered by `service` on this thread.
pub(crate) fn run(
    limits: &Limits,
    file: &str,
    js: &Transpiled,
    task: Task,
    service: &mut Service<'_>,
) -> Result<String, ScriptError> {
    let broken = |message: String| ScriptError::Runtime {
        file: file.to_owned(),
        line: None,
        message,
    };
    let guest = guest().map_err(broken)?;
    let (to_host, from_js) = mpsc::channel::<Message>();
    let (to_js, from_host) = mpsc::channel::<Result<String, String>>();
    let request = json!({
        "memory": limits.memory_bytes,
        "steps": limits.max_steps,
        "file": file,
        "prelude": PRELUDE,
        "js": js.js,
        "params": match task {
            Task::Describe => Value::Null,
            Task::Run(params) => Value::String(params),
        },
    })
    .to_string();
    let state = State {
        to_host: to_host.clone(),
        from_host,
        memory_bytes: limits.memory_bytes.saturating_add(ENGINE_MEMORY),
        memory_refused: false,
    };
    let fuel = FUEL_BASE.saturating_add(limits.max_steps.saturating_mul(FUEL_PER_STEP));

    let outcome = std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("collet-script".to_owned())
            // The module's call stack, and room for wasmtime around it.
            .stack_size(WASM_STACK + (2 << 20))
            .spawn_scoped(scope, move || {
                let result = evaluate(guest, state, fuel, &request);
                // The host may have gone; nothing more to do then.
                let _ = to_host.send(Message::Done(result));
            })
            .map_err(|e| broken(format!("cannot start the script thread: {e}")))?;
        let outcome = serve(&from_js, &to_js, service, limits.max_calls);
        drop(to_js);
        let _ = worker.join();
        outcome
    })?;

    outcome.map_err(|failure| failure.into_error(file, js))
}

fn evaluate(
    guest: &InstancePre<State>,
    state: State,
    fuel: u64,
    request: &str,
) -> Result<String, Failure> {
    let mut store = Store::new(guest.module().engine(), state);
    store.limiter(|state| state);
    let reply = store
        .set_fuel(fuel)
        .and_then(|()| call(guest, &mut store, request));
    let reply =
        reply.map_err(|error| Failure::Stopped(stopped(&error, store.data().memory_refused)))?;
    if let Some(ok) = reply["ok"].as_str() {
        return Ok(ok.to_owned());
    }
    let text = |key: &str| reply[key].as_str().unwrap_or_default().to_owned();
    Err(Failure::Script {
        message: text("message"),
        stack: text("stack"),
        interrupted: reply["interrupted"] == json!(true),
    })
}

/// Makes an instance, hands it the request and reads its answer.
fn call(
    guest: &InstancePre<State>,
    store: &mut Store<State>,
    request: &str,
) -> wasmtime::Result<Value> {
    let instance = guest.instantiate(&mut *store)?;
    if let Some(start) = instance.get_func(&mut *store, "_initialize") {
        start.typed::<(), ()>(&*store)?.call(&mut *store, ())?;
    }
    let alloc = instance.get_typed_func::<u32, u32>(&mut *store, "alloc")?;
    let run = instance.get_typed_func::<(u32, u32), u64>(&mut *store, "run")?;
    let memory = instance
        .get_memory(&mut *store, "memory")
        .ok_or_else(|| wasmtime::Error::msg("the module has no memory"))?;
    let len = u32::try_from(request.len())?;
    let ptr = alloc.call(&mut *store, len)?;
    memory.write(&mut *store, ptr as usize, request.as_bytes())?;
    let packed = run.call(&mut *store, (ptr, len))?;
    let (start, len) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
    let bytes = start
        .checked_add(len)
        .and_then(|end| memory.data(&*store).get(start..end))
        .ok_or_else(|| wasmtime::Error::msg("an answer outside the module's memory"))?;
    Ok(serde_json::from_slice(bytes)?)
}

fn too_long() -> ScriptError {
    ScriptError::Limit {
        limit: crate::LimitKind::Steps,
        message: "the script ran too long (step limit)".to_owned(),
    }
}

fn out_of_memory() -> ScriptError {
    ScriptError::Limit {
        limit: crate::LimitKind::Memory,
        message: "the script used too much memory".to_owned(),
    }
}

fn too_deep() -> ScriptError {
    ScriptError::Limit {
        limit: crate::LimitKind::Stack,
        message: "the script recursed too deeply (stack limit)".to_owned(),
    }
}

/// Why the module was stopped from outside.
fn stopped(error: &wasmtime::Error, memory_refused: bool) -> ScriptError {
    match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => too_long(),
        Some(Trap::StackOverflow) => too_deep(),
        _ if memory_refused => out_of_memory(),
        _ => ScriptError::Runtime {
            file: String::new(),
            line: None,
            message: format!("the script engine stopped: {}", error.root_cause()),
        },
    }
}

fn serve(
    from_js: &Receiver<Message>,
    to_js: &Sender<Result<String, String>>,
    service: &mut Service<'_>,
    max_calls: u64,
) -> Result<Result<String, Failure>, ScriptError> {
    let mut calls = 0u64;
    loop {
        match from_js.recv() {
            Ok(Message::Call { op, args }) => {
                calls += 1;
                let reply = if calls > max_calls {
                    Err(format!(
                        "the script made more than {max_calls} calls to the host; it is stopped"
                    ))
                } else {
                    service(&op, &args)
                };
                if to_js.send(reply).is_err() {
                    break;
                }
            }
            Ok(Message::Done(result)) => return Ok(result),
            Err(_) => break,
        }
    }
    Err(ScriptError::Runtime {
        file: String::new(),
        line: None,
        message: "the script thread ended without a result".to_owned(),
    })
}

impl Failure {
    fn into_error(self, file: &str, js: &Transpiled) -> ScriptError {
        let (message, stack, interrupted) = match self {
            Failure::Stopped(ScriptError::Runtime { message, .. }) => {
                return ScriptError::Runtime {
                    file: file.to_owned(),
                    line: None,
                    message,
                };
            }
            Failure::Stopped(error) => return error,
            Failure::Script {
                message,
                stack,
                interrupted,
            } => (message, stack, interrupted),
        };
        let lower = message.to_lowercase();
        if interrupted || lower.contains("interrupted") {
            return too_long();
        }
        if lower.contains("out of memory") {
            return out_of_memory();
        }
        if lower.contains("stack overflow") || lower.contains("call stack") {
            return too_deep();
        }
        let line = first_position(&stack, file).and_then(|(l, c)| js.original(l, c));
        ScriptError::Runtime {
            file: file.to_owned(),
            line: line.map(|(l, _)| l),
            message,
        }
    }
}

/// The first `file:line:column` in a QuickJS stack trace.
fn first_position(stack: &str, file: &str) -> Option<(u32, u32)> {
    let needle = format!("{file}:");
    stack.lines().find_map(|line| {
        let rest = &line[line.find(&needle)? + needle.len()..];
        let mut parts = rest.trim_end_matches(')').split(':');
        let l = parts.next()?.trim().parse().ok()?;
        let c = parts
            .next()
            .and_then(|c| c.trim().parse().ok())
            .unwrap_or(1);
        Some((l, c))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything the module can reach. A rebuilt module that asks for more must be noticed:
    /// there is no file, socket or thread call here, and an unknown one would trap.
    #[test]
    fn the_module_asks_for_these_and_nothing_else() {
        let engine = Engine::default();
        let module = Module::new(&engine, GUEST).expect("the module compiles");
        let mut names: Vec<String> = module
            .imports()
            .map(|i| format!("{}::{}", i.module(), i.name()))
            .collect();
        names.sort();
        let wasi = [
            "clock_time_get",
            "environ_get",
            "environ_sizes_get",
            "fd_close",
            "fd_fdstat_get",
            "fd_seek",
            "fd_write",
            "proc_exit",
            "random_get",
        ];
        let mut expected = vec!["collet::host_call".to_owned()];
        expected.extend(wasi.map(|n| format!("wasi_snapshot_preview1::{n}")));
        assert_eq!(names, expected);
    }
}
