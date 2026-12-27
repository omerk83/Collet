//! Projects saved by a released Collet open in this one and give the same model. Each file in
//! `compat/<version>/` holds a project's files as that release wrote them, and what its own
//! rebuild reported. Never edit or regenerate them; a new release adds a folder of its own.
//! Needs OpenCASCADE: without it the test skips unless `COLLET_REQUIRE_KERNELS` names `occt`.

use std::fs;
use std::path::{Path, PathBuf};

use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

fn run(args: &[&str]) -> Value {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let outcome = collet_cli::run(&args);
    serde_json::from_str(&outcome.stdout)
        .unwrap_or_else(|e| panic!("{args:?}: {e}: {}", outcome.stderr))
}

/// What has to stay the same: names, feature states, and each body's volume and face count.
fn summary(rebuild: &Value) -> Value {
    let mut parts: Vec<Value> = rebuild["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .map(|p| {
            let each = |key: &str| p[key].as_array().cloned().unwrap_or_default();
            json!({
                "name": p["name"],
                "clean": p["clean"],
                "status": each("features").iter().map(|f| f["status"].clone()).collect::<Vec<_>>(),
                "bodies": each("bodies").iter().map(|b| json!({
                    "volume": b["volume"], "faces": b["faces"],
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    parts.sort_by_key(|p| p["name"].to_string());
    json!({"clean": rebuild["clean"], "parts": parts})
}

/// Equal, with numbers compared to a part in a million.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (
                a.as_f64().unwrap_or(f64::NAN),
                b.as_f64().unwrap_or(f64::NAN),
            );
            (a - b).abs() <= 1e-6 * a.abs().max(1.0) + 1e-3
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn check(case: &Path, work: &Path) -> Result<(), String> {
    let saved: Value = serde_json::from_slice(&fs::read(case).expect("reads")).expect("parses");
    let folder = work.join(case.file_stem().expect("a name"));
    for (name, text) in saved["files"].as_object().expect("files") {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().expect("a parent")).expect("creates");
        fs::write(path, text.as_str().expect("text")).expect("writes");
    }
    let project = folder.to_str().expect("a path");
    let mut session = Session::open_exclusive(&folder).expect("opens");
    session
        .use_kernel(KernelChoice::Occt)
        .expect("has the kernel");
    // These scripts are part of the test; a person is asked before theirs run.
    session.trust_scripts();
    let rebuild = session.rebuild();
    session.discard().expect("closes");
    let mut now = summary(&rebuild);
    if let Some((_, text)) = saved["files"]
        .as_object()
        .expect("files")
        .iter()
        .find(|(name, _)| name.ends_with("assembly.json"))
    {
        let assembly: Value = serde_json::from_str(text.as_str().expect("text")).expect("parses");
        let script = work.join("mass.json");
        let steps = json!([{"command": "assembly.mass_properties",
                            "params": {"assembly": assembly["id"]}}]);
        fs::write(&script, steps.to_string()).expect("writes");
        let out = run(&[
            "run",
            script.to_str().expect("a path"),
            "--project",
            project,
        ]);
        now["assembly_mass"] = out["steps"][0]["result"]["mass"].clone();
    }
    if same(&saved["expect"], &now) {
        Ok(())
    } else {
        Err(format!(
            "{}: saved {}\n now {now}",
            case.display(),
            saved["expect"]
        ))
    }
}

#[test]
fn projects_saved_by_0_2_0_give_the_same_model() {
    if !KernelChoice::Occt.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names `occt`, but this build does not have it"
        );
        eprintln!("skipped: this build has no `occt` kernel (see docs/building.md)");
        return;
    }
    let cases: Vec<PathBuf> =
        fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compat/0.2.0"))
            .expect("the saved projects")
            .map(|entry| entry.expect("an entry").path())
            .collect();
    assert!(cases.len() >= 50, "{} cases", cases.len());
    let work = std::env::temp_dir().join(format!("collet-compat-{}", std::process::id()));
    let failed: Vec<String> = cases
        .iter()
        .filter_map(|case| check(case, &work).err())
        .collect();
    let _ = fs::remove_dir_all(&work);
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
