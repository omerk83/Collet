//! Dimensions, units and quantities.
//!
//! Internal base units: millimetre, radian, kilogram, second, kelvin. A [`Quantity`] is a value
//! in base units plus its [`Dim`]. Angle is treated as a dimension of its own so that adding a
//! length to an angle is an error rather than a silent bug.

use std::fmt;

/// Exponents of the base dimensions.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub struct Dim {
    /// Length exponent (base unit: mm).
    pub length: i8,
    /// Angle exponent (base unit: rad).
    pub angle: i8,
    /// Mass exponent (base unit: kg).
    pub mass: i8,
    /// Time exponent (base unit: s).
    pub time: i8,
    /// Temperature exponent (base unit: K).
    pub temperature: i8,
}

impl Dim {
    /// Dimensionless.
    pub const NONE: Dim = Dim {
        length: 0,
        angle: 0,
        mass: 0,
        time: 0,
        temperature: 0,
    };
    /// Length.
    pub const LENGTH: Dim = Dim {
        length: 1,
        ..Dim::NONE
    };
    /// Angle.
    pub const ANGLE: Dim = Dim {
        angle: 1,
        ..Dim::NONE
    };
    /// Mass.
    pub const MASS: Dim = Dim {
        mass: 1,
        ..Dim::NONE
    };
    /// Time.
    pub const TIME: Dim = Dim {
        time: 1,
        ..Dim::NONE
    };
    /// Temperature.
    pub const TEMPERATURE: Dim = Dim {
        temperature: 1,
        ..Dim::NONE
    };
    /// Area.
    pub const AREA: Dim = Dim {
        length: 2,
        ..Dim::NONE
    };
    /// Volume.
    pub const VOLUME: Dim = Dim {
        length: 3,
        ..Dim::NONE
    };

    fn exps(self) -> [i8; 5] {
        [
            self.length,
            self.angle,
            self.mass,
            self.time,
            self.temperature,
        ]
    }

    fn from_exps(e: [i8; 5]) -> Dim {
        Dim {
            length: e[0],
            angle: e[1],
            mass: e[2],
            time: e[3],
            temperature: e[4],
        }
    }

    fn zip(self, other: Dim, f: impl Fn(i8, i8) -> Option<i8>) -> Option<Dim> {
        let (a, b) = (self.exps(), other.exps());
        let mut out = [0i8; 5];
        for i in 0..5 {
            out[i] = f(a[i], b[i])?;
        }
        Some(Dim::from_exps(out))
    }

    /// Dimension of a product. `None` if an exponent overflows.
    #[allow(clippy::should_implement_trait)] // checked: returns `Option`, which the trait cannot
    pub fn mul(self, other: Dim) -> Option<Dim> {
        self.zip(other, i8::checked_add)
    }

    /// Dimension of a quotient. `None` if an exponent overflows.
    #[allow(clippy::should_implement_trait)] // checked: returns `Option`, which the trait cannot
    pub fn div(self, other: Dim) -> Option<Dim> {
        self.zip(other, i8::checked_sub)
    }

    /// Dimension raised to an integer power. `None` if an exponent overflows.
    pub fn powi(self, n: i8) -> Option<Dim> {
        self.zip(Dim::NONE, |a, _| a.checked_mul(n))
    }

    /// Dimension of a square root. `None` unless every exponent is even.
    pub fn sqrt(self) -> Option<Dim> {
        self.zip(Dim::NONE, |a, _| (a % 2 == 0).then_some(a / 2))
    }

    /// True for the dimensionless dimension.
    pub fn is_none(self) -> bool {
        self == Dim::NONE
    }
}

impl fmt::Display for Dim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_none() {
            return f.write_str("number");
        }
        match *self {
            Dim::LENGTH => return f.write_str("length"),
            Dim::ANGLE => return f.write_str("angle"),
            Dim::AREA => return f.write_str("area"),
            Dim::VOLUME => return f.write_str("volume"),
            Dim::MASS => return f.write_str("mass"),
            Dim::TIME => return f.write_str("time"),
            Dim::TEMPERATURE => return f.write_str("temperature"),
            _ => {}
        }
        let names = ["mm", "rad", "kg", "s", "K"];
        let mut first = true;
        for (name, e) in names.iter().zip(self.exps()) {
            if e == 0 {
                continue;
            }
            if !first {
                f.write_str("·")?;
            }
            first = false;
            if e == 1 {
                write!(f, "{name}")?
            } else {
                write!(f, "{name}^{e}")?
            }
        }
        Ok(())
    }
}

impl fmt::Debug for Dim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// A unit that can follow a number in an expression (`10 mm`, `30 deg`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    /// Millimetre.
    Mm,
    /// Centimetre.
    Cm,
    /// Metre.
    M,
    /// Micrometre (`um`).
    Um,
    /// Inch.
    In,
    /// Foot.
    Ft,
    /// Radian.
    Rad,
    /// Degree.
    Deg,
    /// Kilogram.
    Kg,
    /// Gram.
    G,
    /// Pound (avoirdupois).
    Lb,
    /// Second.
    S,
    /// Kelvin.
    K,
}

impl Unit {
    /// Every unit, for lookups and tests.
    pub const ALL: [Unit; 13] = [
        Unit::Mm,
        Unit::Cm,
        Unit::M,
        Unit::Um,
        Unit::In,
        Unit::Ft,
        Unit::Rad,
        Unit::Deg,
        Unit::Kg,
        Unit::G,
        Unit::Lb,
        Unit::S,
        Unit::K,
    ];

    /// The symbol used in expressions.
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Mm => "mm",
            Unit::Cm => "cm",
            Unit::M => "m",
            Unit::Um => "um",
            Unit::In => "in",
            Unit::Ft => "ft",
            Unit::Rad => "rad",
            Unit::Deg => "deg",
            Unit::Kg => "kg",
            Unit::G => "g",
            Unit::Lb => "lb",
            Unit::S => "s",
            Unit::K => "K",
        }
    }

    /// Looks a unit up by symbol. Symbols are case-sensitive.
    pub fn from_symbol(symbol: &str) -> Option<Unit> {
        Unit::ALL.into_iter().find(|u| u.symbol() == symbol)
    }

    /// The dimension this unit measures.
    pub fn dim(self) -> Dim {
        match self {
            Unit::Mm | Unit::Cm | Unit::M | Unit::Um | Unit::In | Unit::Ft => Dim::LENGTH,
            Unit::Rad | Unit::Deg => Dim::ANGLE,
            Unit::Kg | Unit::G | Unit::Lb => Dim::MASS,
            Unit::S => Dim::TIME,
            Unit::K => Dim::TEMPERATURE,
        }
    }

    /// How many base units one of this unit is.
    pub fn scale(self) -> f64 {
        match self {
            Unit::Mm | Unit::Rad | Unit::Kg | Unit::S | Unit::K => 1.0,
            Unit::Cm => 10.0,
            Unit::M => 1000.0,
            Unit::Um => 0.001,
            Unit::In => 25.4,
            Unit::Ft => 304.8,
            Unit::Deg => std::f64::consts::PI / 180.0,
            Unit::G => 0.001,
            Unit::Lb => 0.453_592_37,
        }
    }
}

/// A value in base units together with its dimension.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Quantity {
    /// The value in base units (mm, rad, kg, s, K and their products).
    pub value: f64,
    /// The dimension.
    pub dim: Dim,
}

impl Quantity {
    /// A dimensionless number.
    pub fn number(value: f64) -> Quantity {
        Quantity {
            value,
            dim: Dim::NONE,
        }
    }

    /// A length in millimetres.
    pub fn mm(value: f64) -> Quantity {
        Quantity {
            value,
            dim: Dim::LENGTH,
        }
    }

    /// An angle in radians.
    pub fn rad(value: f64) -> Quantity {
        Quantity {
            value,
            dim: Dim::ANGLE,
        }
    }

    /// An angle in degrees.
    pub fn deg(value: f64) -> Quantity {
        Quantity::of(value, Unit::Deg)
    }

    /// `value` of `unit`.
    pub fn of(value: f64, unit: Unit) -> Quantity {
        Quantity {
            value: value * unit.scale(),
            dim: unit.dim(),
        }
    }

    /// The value expressed in `unit`, or `None` if the dimension differs.
    pub fn in_unit(self, unit: Unit) -> Option<f64> {
        (self.dim == unit.dim()).then(|| self.value / unit.scale())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_symbols_round_trip_and_are_unique() {
        for u in Unit::ALL {
            assert_eq!(Unit::from_symbol(u.symbol()), Some(u));
        }
        assert_eq!(Unit::from_symbol("MM"), None);
        assert_eq!(Unit::from_symbol("k"), None);
    }

    #[test]
    fn conversions() {
        assert_eq!(Quantity::of(1.0, Unit::In), Quantity::mm(25.4));
        assert_eq!(Quantity::of(2.0, Unit::M).in_unit(Unit::Cm), Some(200.0));
        assert_eq!(Quantity::deg(180.0).value, std::f64::consts::PI);
        assert_eq!(Quantity::mm(1.0).in_unit(Unit::Deg), None);
    }

    #[test]
    fn dimension_algebra() {
        assert_eq!(Dim::LENGTH.mul(Dim::LENGTH), Some(Dim::AREA));
        assert_eq!(Dim::VOLUME.div(Dim::AREA), Some(Dim::LENGTH));
        assert_eq!(Dim::LENGTH.powi(3), Some(Dim::VOLUME));
        assert_eq!(Dim::AREA.sqrt(), Some(Dim::LENGTH));
        assert_eq!(Dim::VOLUME.sqrt(), None);
        assert_eq!(
            Dim {
                length: 100,
                ..Dim::NONE
            }
            .mul(Dim {
                length: 100,
                ..Dim::NONE
            }),
            None
        );
    }

    #[test]
    fn dimension_names() {
        assert_eq!(Dim::LENGTH.to_string(), "length");
        assert_eq!(Dim::NONE.to_string(), "number");
        assert_eq!(
            Dim {
                length: 1,
                time: -1,
                ..Dim::NONE
            }
            .to_string(),
            "mm·s^-1"
        );
    }
}
