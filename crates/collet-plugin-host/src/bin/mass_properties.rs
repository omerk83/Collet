//! The sample plugin: mass of every body from a density.
//!
//! `mass.compute` with `density` (g/cm³) reads the model and returns, for every body, its
//! volume (mm³) and mass (g), and the totals and the centre of mass of the whole.

use collet_plugin_host::sdk::{Link, serve};
use serde_json::{Value, json};

fn compute(params: &Value, link: &mut Link<'_>) -> Result<Value, String> {
    let density = params
        .get("density")
        .and_then(Value::as_f64)
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or("`density` (g/cm³) must be a number above 0")?;
    let model = link.model()?;
    let mut bodies = Vec::new();
    let (mut volume, mut moment) = (0.0_f64, [0.0_f64; 3]);
    for part in model["parts"].as_array().into_iter().flatten() {
        for body in part["bodies"].as_array().into_iter().flatten() {
            let Some(v) = body["volume"].as_f64() else {
                continue;
            };
            let centre: Vec<f64> = body["centre_of_mass"]
                .as_array()
                .map(|c| c.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default();
            if centre.len() == 3 {
                for (sum, c) in moment.iter_mut().zip(&centre) {
                    *sum += c * v;
                }
            }
            volume += v;
            // g/cm³ × mm³ = 1e-3 g.
            bodies.push(json!({
                "part": part["part"], "feature": body["feature"],
                "volume_mm3": v, "mass_g": v * density * 1e-3,
            }));
        }
    }
    let mut out = json!({
        "density_g_cm3": density,
        "bodies": bodies,
        "total_volume_mm3": volume,
        "total_mass_g": volume * density * 1e-3,
    });
    if volume > 0.0 {
        out["centre_of_mass_mm"] = json!(moment.map(|m| m / volume));
    }
    Ok(out)
}

fn main() {
    serve("Mass properties", |command, params, link| match command {
        "mass.compute" => compute(params, link),
        other => Err(format!("unknown command `{other}`")),
    });
}
