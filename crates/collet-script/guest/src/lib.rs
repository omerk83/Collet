//! One evaluation of a script: a fresh QuickJS runtime and context with limits, no `Date`, no
//! `Performance`, and the `collet` module as the only thing a script can import.
//!
//! This runs inside WebAssembly. It can reach nothing but its own memory and the two functions
//! the host gives it: `host_call`, which carries one modelling request, and the WASI calls the C
//! library asks for, which the host answers with nothing.

use std::cell::Cell;
use std::rc::Rc;

use rquickjs::context::intrinsic;
use rquickjs::loader::{Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Context, Ctx, Exception, Function, Module, Runtime};
use serde_json::{Value, json};

const HOST_MODULE: &str = "collet";

#[link(wasm_import_module = "collet")]
unsafe extern "C" {
    /// Sends one request. The reply is a buffer got from [`alloc`], as `pointer << 32 | length`;
    /// its first byte is 0 for an answer and 1 for an error message, the rest is the text.
    fn host_call(op: *const u8, op_len: usize, args: *const u8, args_len: usize) -> u64;
}

/// Room for the host to write into. The buffer is taken back by [`take`].
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

fn take(packed: u64) -> Vec<u8> {
    let (ptr, len) = ((packed >> 32) as usize as *mut u8, packed as u32 as usize);
    // SAFETY: the host fills and returns only buffers it got from `alloc(len)`.
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) }.into_vec()
}

fn call_host(op: &str, args: &str) -> Result<String, String> {
    // SAFETY: both texts are read by the host before it returns.
    let packed = unsafe { host_call(op.as_ptr(), op.len(), args.as_ptr(), args.len()) };
    let mut reply = take(packed);
    let failed = reply.first() != Some(&0);
    reply.drain(..reply.len().min(1));
    let text = String::from_utf8_lossy(&reply).into_owned();
    if failed { Err(text) } else { Ok(text) }
}

/// Runs the request at `ptr` (JSON, from [`alloc`]) and returns the outcome the same way.
#[unsafe(no_mangle)]
pub extern "C" fn run(ptr: *mut u8, len: usize) -> u64 {
    let request = take(((ptr as usize as u64) << 32) | len as u64);
    let outcome = match serde_json::from_slice::<Value>(&request) {
        Ok(request) => evaluate(&request),
        Err(e) => json!({ "message": e.to_string() }),
    };
    let bytes = outcome.to_string().into_bytes().into_boxed_slice();
    let len = bytes.len() as u64;
    let ptr = Box::into_raw(bytes).cast::<u8>() as usize as u64;
    (ptr << 32) | len
}

struct OnlyCollet;

impl Resolver for OnlyCollet {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        _base: &str,
        name: &str,
        _attributes: Option<rquickjs::loader::ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if name == HOST_MODULE {
            Ok(name.to_owned())
        } else {
            Err(rquickjs::Error::new_resolving_message(
                "",
                name,
                format!("cannot import \"{name}\": a script can import only \"{HOST_MODULE}\""),
            ))
        }
    }
}

/// The host module is evaluated before the script, so nothing is ever loaded.
struct NothingToLoad;

impl Loader for NothingToLoad {
    fn load<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<rquickjs::loader::ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        Err(rquickjs::Error::new_loading_message(
            name,
            "a script can import only \"collet\"",
        ))
    }
}

fn math(name: &str, a: f64, b: f64) -> f64 {
    match name {
        "sin" => libm::sin(a),
        "cos" => libm::cos(a),
        "tan" => libm::tan(a),
        "asin" => libm::asin(a),
        "acos" => libm::acos(a),
        "atan" => libm::atan(a),
        "atan2" => libm::atan2(a, b),
        "exp" => libm::exp(a),
        "expm1" => libm::expm1(a),
        "log" => libm::log(a),
        "log2" => libm::log2(a),
        "log10" => libm::log10(a),
        "log1p" => libm::log1p(a),
        "pow" => libm::pow(a, b),
        "sinh" => libm::sinh(a),
        "cosh" => libm::cosh(a),
        "tanh" => libm::tanh(a),
        "asinh" => libm::asinh(a),
        "acosh" => libm::acosh(a),
        "atanh" => libm::atanh(a),
        "cbrt" => libm::cbrt(a),
        "hypot" => libm::hypot(a, b),
        _ => f64::NAN,
    }
}

fn failure(ctx: &Ctx<'_>, error: rquickjs::Error) -> Value {
    if let rquickjs::Error::Exception = error {
        let value = ctx.catch();
        let (mut message, mut stack) = (String::new(), String::new());
        if let Some(object) = value.as_object() {
            message = object.get::<_, String>("message").unwrap_or_default();
            stack = object.get::<_, String>("stack").unwrap_or_default();
        }
        if message.is_empty() {
            message = value
                .as_string()
                .and_then(|s| s.to_string().ok())
                .unwrap_or_else(|| "the script threw a value that is not an error".to_owned());
        }
        return json!({ "message": message, "stack": stack });
    }
    json!({ "message": error.to_string() })
}

/// The outcome is `{"ok": text}`, or `{"message", "stack", "interrupted"}`.
fn evaluate(request: &Value) -> Value {
    let text = |key: &str| request[key].as_str().unwrap_or_default();
    let number = |key: &str| request[key].as_u64().unwrap_or_default();
    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => return json!({ "message": e.to_string() }),
    };
    runtime.set_memory_limit(number("memory") as usize);
    runtime.set_loader(OnlyCollet, NothingToLoad);
    let interrupted = Rc::new(Cell::new(false));
    {
        let (flag, max) = (interrupted.clone(), number("steps"));
        let mut steps = 0u64;
        runtime.set_interrupt_handler(Some(Box::new(move || {
            steps += 1;
            if steps > max {
                flag.set(true);
                true
            } else {
                false
            }
        })));
    }
    // No Date, no Performance, no WeakRef (its timing depends on the collector), no DOMException.
    let context = match Context::custom::<(
        intrinsic::Eval,
        intrinsic::RegExpCompiler,
        intrinsic::RegExp,
        intrinsic::Json,
        intrinsic::Proxy,
        intrinsic::MapSet,
        intrinsic::TypedArrays,
        intrinsic::Promise,
    )>(&runtime)
    {
        Ok(context) => context,
        Err(e) => return json!({ "message": e.to_string() }),
    };

    let mut outcome = context.with(|ctx| {
        let attempt = || -> rquickjs::Result<String> {
            let globals = ctx.globals();
            globals.set(
                "__host",
                Function::new(ctx.clone(), |ctx: Ctx<'_>, op: String, args: String| {
                    call_host(&op, &args).map_err(|message| Exception::throw_message(&ctx, &message))
                }),
            )?;
            globals.set(
                "__math",
                Function::new(ctx.clone(), |name: String, a: f64, b: f64| {
                    math(&name, a, b)
                }),
            )?;
            Module::evaluate(ctx.clone(), HOST_MODULE, text("prelude"))?.finish::<()>()?;
            let describe: Function = globals.get("__describe")?;
            let run: Function = globals.get("__run")?;
            globals.remove("__describe")?;
            globals.remove("__run")?;
            Module::evaluate(ctx.clone(), text("file"), text("js"))?.finish::<()>()?;
            match request["params"].as_str() {
                None => describe.call(()),
                Some(params) => run.call((params,)),
            }
        };
        match attempt() {
            Ok(result) => json!({ "ok": result }),
            Err(e) => failure(&ctx, e),
        }
    });
    if outcome.get("ok").is_none() {
        outcome["interrupted"] = json!(interrupted.get());
    }
    outcome
}
