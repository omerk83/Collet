//! Quantities as a person reads them, in a document's unit of length. Values come in as
//! they are stored: millimetres, grams, and products of those. Inch and foot documents read
//! mass in pounds, metre documents in kilograms, the others in grams.

use crate::units::Unit;

/// Grams in a pound.
const POUND: f64 = 453.592_37;

/// A document's unit of length, and the units that go with it.
#[derive(Debug, Clone, Copy)]
pub struct Shown(pub Unit);

impl Shown {
    fn mass_unit(self) -> (f64, &'static str) {
        match self.0 {
            Unit::In | Unit::Ft => (POUND, "lb"),
            Unit::M => (1000.0, "kg"),
            _ => (1.0, "g"),
        }
    }

    /// `x`, already converted. A millimetre document writes `places` decimals; any other
    /// writes five significant figures, so that a small value in a large unit still shows.
    fn figures(self, x: f64, places: usize) -> String {
        if self.0 == Unit::Mm || !x.is_finite() {
            return format!("{x:.places$}");
        }
        if x.abs() < 1e-12 {
            return "0".to_owned();
        }
        let whole = x.abs().log10().floor().clamp(-12.0, 12.0) as i32;
        let places = (4 - whole).clamp(0, 12) as usize;
        let text = format!("{x:.places$}");
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text
        }
    }

    /// A number already in the document's units, written as the others here are.
    pub fn number(self, x: f64, places: usize) -> String {
        self.figures(x, places)
    }

    /// For a quantity stored in `stored` (`mm`, `mm²`, `mm³` or `g`): how much of that one
    /// unit of the document's is, and its symbol. Anything else is left as it is.
    pub fn factor(self, stored: &str) -> (f64, String) {
        let scale = self.0.scale();
        match stored {
            "mm" => (scale, self.symbol().to_owned()),
            "mm²" => (scale.powi(2), format!("{}²", self.symbol())),
            "mm³" => (scale.powi(3), format!("{}³", self.symbol())),
            "g" => (self.mass_unit().0, self.mass_symbol().to_owned()),
            other => (1.0, other.to_owned()),
        }
    }

    /// The symbol of the length unit.
    pub fn symbol(self) -> &'static str {
        self.0.symbol()
    }

    /// `mm` in the document's unit, without the symbol.
    pub fn length_number(self, mm: f64, places: usize) -> String {
        self.figures(mm / self.0.scale(), places)
    }

    /// A length with its unit.
    pub fn length(self, mm: f64, places: usize) -> String {
        format!("{} {}", self.length_number(mm, places), self.symbol())
    }

    /// An area given in mm².
    pub fn area(self, mm2: f64, places: usize) -> String {
        let x = mm2 / self.0.scale().powi(2);
        format!("{} {}²", self.figures(x, places), self.symbol())
    }

    /// A volume given in mm³.
    pub fn volume(self, mm3: f64, places: usize) -> String {
        let x = mm3 / self.0.scale().powi(3);
        format!("{} {}³", self.figures(x, places), self.symbol())
    }

    /// A mass given in grams.
    pub fn mass(self, grams: f64, places: usize) -> String {
        format!("{} {}", self.mass_number(grams, places), self.mass_symbol())
    }

    /// The unit of mass, such as `lb`.
    pub fn mass_symbol(self) -> &'static str {
        self.mass_unit().1
    }

    /// A mass given in grams, without the unit.
    pub fn mass_number(self, grams: f64, places: usize) -> String {
        self.figures(grams / self.mass_unit().0, places)
    }

    /// The unit of a moment of inertia, such as `lb in²`.
    pub fn inertia_unit(self) -> String {
        format!("{} {}²", self.mass_unit().1, self.symbol())
    }

    /// A moment of inertia given in g mm², without the unit.
    pub fn inertia_number(self, g_mm2: f64, places: usize) -> String {
        self.figures(g_mm2 / self.mass_unit().0 / self.0.scale().powi(2), places)
    }

    /// A density given in g/cm³.
    pub fn density(self, g_cm3: f64, places: usize) -> String {
        if matches!(self.0, Unit::In | Unit::Ft) {
            let x = g_cm3 / 1000.0 * self.0.scale().powi(3) / POUND;
            format!("{} lb/{}³", self.figures(x, places), self.symbol())
        } else {
            format!("{g_cm3:.places$} g/cm³")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_millimetre_document_reads_as_before_and_an_inch_one_in_inches_and_pounds() {
        let mm = Shown(Unit::Mm);
        assert_eq!(mm.volume(1000.0, 3), "1000.000 mm³");
        assert_eq!(mm.mass(2.5, 4), "2.5000 g");
        assert_eq!(mm.density(2.7, 3), "2.700 g/cm³");
        let inch = Shown(Unit::In);
        assert_eq!(inch.length(25.4, 4), "1 in");
        assert_eq!(inch.area(645.16, 3), "1 in²");
        assert_eq!(inch.volume(16_387.064, 3), "1 in³");
        assert_eq!(inch.mass(453.592_37, 4), "1 lb");
        assert_eq!(inch.density(27.679_904_710, 3), "1 lb/in³");
        assert_eq!(inch.inertia_number(453.592_37 * 645.16, 4), "1");
        assert_eq!(inch.inertia_unit(), "lb in²");
    }
}
