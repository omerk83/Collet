//! The built-in material library (ADR-0040): a short table of engineering materials with a
//! typical density each. The values are rounded handbook figures for design estimates, not
//! certified data; a part that needs a certified number gives its own density.

use crate::model::{Material, Object};

/// One row of the library.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LibraryMaterial {
    /// The group it is listed under.
    pub category: &'static str,
    /// Its name.
    pub name: &'static str,
    /// Density in g/cm3.
    pub density: f64,
    /// The colour it is drawn in, `#rrggbb`.
    pub color: &'static str,
    /// Where the density comes from.
    pub source: &'static str,
}

/// The groups of [`LIBRARY`], in menu order.
pub const CATEGORIES: [&str; 6] = [
    "Aluminium",
    "Steel",
    "Titanium and nickel",
    "Copper and magnesium",
    "Plastics",
    "Composites",
];

const WROUGHT: &str = "typical value for the wrought alloy, rounded";
const FILAMENT: &str = "typical value for the unfilled polymer, rounded";

macro_rules! row {
    ($category:expr, $name:literal, $density:literal, $color:literal, $source:expr) => {
        LibraryMaterial {
            category: CATEGORIES[$category],
            name: $name,
            density: $density,
            color: $color,
            source: $source,
        }
    };
}

/// Every built-in material.
pub const LIBRARY: [LibraryMaterial; 27] = [
    row!(0, "Aluminium 2024-T3", 2.78, "#b9bec4", WROUGHT),
    row!(0, "Aluminium 5052-H32", 2.68, "#bfc4ca", WROUGHT),
    row!(0, "Aluminium 6061-T6", 2.70, "#bcc2c8", WROUGHT),
    row!(0, "Aluminium 7075-T6", 2.81, "#b3b8be", WROUGHT),
    row!(1, "Steel AISI 1018", 7.87, "#8a8f96", WROUGHT),
    row!(1, "Steel AISI 4140", 7.85, "#7f848b", WROUGHT),
    row!(1, "Steel ASTM A36", 7.85, "#868b91", WROUGHT),
    row!(1, "Stainless steel 304", 8.00, "#a9adb2", WROUGHT),
    row!(1, "Stainless steel 316", 8.00, "#a4a9ae", WROUGHT),
    row!(1, "Stainless steel 17-4PH", 7.80, "#9da2a8", WROUGHT),
    row!(2, "Titanium Ti-6Al-4V", 4.43, "#8d8a84", WROUGHT),
    row!(2, "Titanium grade 2", 4.51, "#96938d", WROUGHT),
    row!(2, "Inconel 718", 8.19, "#8f8c80", WROUGHT),
    row!(3, "Brass C36000", 8.50, "#c9a54a", WROUGHT),
    row!(3, "Copper C11000", 8.89, "#b8734a", WROUGHT),
    row!(3, "Magnesium AZ31B", 1.77, "#a7a9a6", WROUGHT),
    row!(4, "PLA", 1.24, "#5f87b4", FILAMENT),
    row!(4, "PETG", 1.27, "#4f9fb0", FILAMENT),
    row!(4, "ABS", 1.04, "#d8d3c4", FILAMENT),
    row!(4, "ASA", 1.07, "#cfcabb", FILAMENT),
    row!(4, "Nylon PA12", 1.01, "#e3e0d6", FILAMENT),
    row!(4, "Polycarbonate", 1.20, "#c6d4dc", FILAMENT),
    row!(4, "TPU 95A", 1.21, "#55595f", FILAMENT),
    row!(4, "Acetal (POM)", 1.41, "#ece9e0", FILAMENT),
    row!(4, "PEEK", 1.30, "#c2ab85", FILAMENT),
    row!(
        5,
        "Carbon fibre epoxy",
        1.55,
        "#2f3236",
        "typical quasi-isotropic laminate, rounded"
    ),
    row!(
        5,
        "Glass fibre epoxy (FR-4)",
        1.85,
        "#9fae5f",
        "typical laminate, rounded"
    ),
];

/// The library material called `name`, in any case.
pub fn find(name: &str) -> Option<&'static LibraryMaterial> {
    let name = name.trim();
    LIBRARY.iter().find(|m| m.name.eq_ignore_ascii_case(name))
}

impl LibraryMaterial {
    /// The material as a part stores it.
    pub fn material(&self) -> Material {
        Material {
            name: self.name.to_owned(),
            density: self.density,
            color: Some(self.color.to_owned()),
            source: Some(self.source.to_owned()),
            extra: Object::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_every_category_has_a_material() {
        for (i, m) in LIBRARY.iter().enumerate() {
            assert!(m.density > 0.0, "{}", m.name);
            assert!(
                LIBRARY[..i]
                    .iter()
                    .all(|o| !o.name.eq_ignore_ascii_case(m.name)),
                "{}",
                m.name
            );
        }
        for category in CATEGORIES {
            assert!(LIBRARY.iter().any(|m| m.category == category), "{category}");
        }
    }
}
