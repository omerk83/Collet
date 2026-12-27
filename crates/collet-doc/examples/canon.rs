//! Rewrites JSON files in the canonical layout: `cargo run -p collet-doc --example canon -- <files>`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for path in std::env::args().skip(1) {
        let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        std::fs::write(&path, collet_doc::json::to_canonical(&value))?;
    }
    Ok(())
}
