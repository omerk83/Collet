//! The hole size table. Metric values are millimetres: the clearance hole (medium fit,
//! ISO 273), the counterbore of a socket head screw (ISO 4762), the head of a countersunk
//! screw (ISO 10642, 90 degrees) and the tap drill. Inch sizes follow ASME B18.3 (normal
//! clearance drill, socket head counterbore, 82 degree flat head at its theoretical sharp
//! diameter) with the UNC tap drill. M2.5 and M14 to M20 take the counterbores of DIN 974-1
//! and the countersunk heads of ISO 10642 (M2.5, which it leaves out, the 90 degree head of
//! ISO 2009). 7/16, 5/8 and 3/4 take their counterbores and close and normal holes from the
//! AmesWeb B18.3 and B18.2.8 charts. `pem` is the sheet hole for a self-clinching nut of
//! that thread (PEM types S and CLS), where PEM makes one.

/// One screw size.
pub(super) struct Size {
    pub name: &'static str,
    pub clearance: f64,
    pub bore: f64,
    pub bore_depth: f64,
    pub sink: f64,
    /// The countersink's included angle in degrees.
    pub sink_angle: f64,
    pub tap: f64,
    pub pem: Option<f64>,
}

const fn metric(name: &'static str, [clearance, bore, bore_depth, sink, tap]: [f64; 5]) -> Size {
    Size {
        name,
        clearance,
        bore,
        bore_depth,
        sink,
        sink_angle: 90.0,
        tap,
        pem: None,
    }
}

const fn inch(name: &'static str, [clearance, bore, bore_depth, sink, tap]: [f64; 5]) -> Size {
    Size {
        name,
        clearance: clearance * 25.4,
        bore: bore * 25.4,
        bore_depth: bore_depth * 25.4,
        sink: sink * 25.4,
        sink_angle: 82.0,
        tap: tap * 25.4,
        pem: None,
    }
}

const fn pem(size: Size, hole: f64) -> Size {
    Size {
        pem: Some(hole),
        ..size
    }
}

pub(super) const SIZES: [Size; 24] = [
    pem(metric("M2", [2.4, 4.4, 2.2, 4.4, 1.6]), 4.22),
    metric("M2.5", [2.9, 5.0, 2.9, 5.5, 2.05]),
    pem(metric("M3", [3.4, 6.5, 3.4, 6.72, 2.5]), 4.22),
    pem(metric("M4", [4.5, 8.0, 4.6, 8.96, 3.3]), 5.41),
    pem(metric("M5", [5.5, 10.0, 5.7, 11.2, 4.2]), 6.35),
    pem(metric("M6", [6.6, 11.0, 6.8, 13.44, 5.0]), 8.75),
    pem(metric("M8", [9.0, 15.0, 9.0, 17.92, 6.8]), 10.5),
    pem(metric("M10", [11.0, 18.0, 11.0, 22.4, 8.5]), 14.0),
    metric("M12", [13.5, 20.0, 13.0, 26.88, 10.2]),
    metric("M14", [15.5, 24.0, 15.0, 30.8, 12.0]),
    metric("M16", [17.5, 26.0, 17.5, 33.6, 14.0]),
    metric("M20", [22.0, 33.0, 21.5, 40.32, 17.5]),
    pem(
        inch("#2-56", [0.106, 0.1875, 0.086, 0.197, 0.070]),
        0.166 * 25.4,
    ),
    pem(
        inch("#4-40", [0.136, 0.21875, 0.112, 0.255, 0.089]),
        0.166 * 25.4,
    ),
    pem(
        inch("#6-32", [0.170, 0.28125, 0.138, 0.307, 0.1065]),
        0.1875 * 25.4,
    ),
    pem(
        inch("#8-32", [0.194, 0.3125, 0.164, 0.359, 0.136]),
        0.213 * 25.4,
    ),
    pem(
        inch("#10-24", [0.221, 0.375, 0.190, 0.411, 0.1495]),
        0.250 * 25.4,
    ),
    pem(
        inch("1/4-20", [0.281, 0.4375, 0.250, 0.531, 0.201]),
        0.344 * 25.4,
    ),
    pem(
        inch("5/16-18", [0.344, 0.53125, 0.312, 0.656, 0.257]),
        0.413 * 25.4,
    ),
    pem(
        inch("3/8-16", [0.406, 0.625, 0.375, 0.781, 0.3125]),
        0.500 * 25.4,
    ),
    inch("7/16-14", [0.46875, 0.71875, 0.438, 0.844, 0.368]),
    inch("1/2-13", [0.531, 0.8125, 0.500, 0.938, 0.4219]),
    inch("5/8-11", [0.65625, 1.0, 0.625, 1.188, 0.5312]),
    inch("3/4-10", [0.78125, 1.1875, 0.750, 1.438, 0.6562]),
];

/// The fits of a clearance hole, tightest first. `normal` is the diameter in the table above.
pub(super) const FITS: [&str; 3] = ["close", "normal", "loose"];

/// The close and loose clearance holes of a size. Metric: ISO 273 fine and coarse, in
/// millimetres. Inch, in inches: close is the socket head cap screw close fit (ASME B18.3),
/// loose the ASME B18.2.8 loose fit.
const CLOSE_LOOSE: [(&str, f64, f64); 24] = [
    ("M2", 2.2, 2.6),
    ("M2.5", 2.7, 3.1),
    ("M3", 3.2, 3.6),
    ("M4", 4.3, 4.8),
    ("M5", 5.3, 5.8),
    ("M6", 6.4, 7.0),
    ("M8", 8.4, 10.0),
    ("M10", 10.5, 12.0),
    ("M12", 13.0, 14.5),
    ("M14", 15.0, 16.5),
    ("M16", 17.0, 18.5),
    ("M20", 21.0, 24.0),
    ("#2-56", 0.09375, 0.116),
    ("#4-40", 0.125, 0.144),
    ("#6-32", 0.154, 0.185),
    ("#8-32", 0.180, 0.213),
    ("#10-24", 0.2055, 0.238),
    ("1/4-20", 0.265625, 0.296875),
    ("5/16-18", 0.328125, 0.359375),
    ("3/8-16", 0.390625, 0.421875),
    ("7/16-14", 0.453125, 0.484375),
    ("1/2-13", 0.515625, 0.609375),
    ("5/8-11", 0.640625, 0.734375),
    ("3/4-10", 0.765625, 0.90625),
];

/// The diameter of a clearance hole of `size` with `fit`, in millimetres.
pub(super) fn clearance(size: &Size, fit: &str) -> f64 {
    let scale = if size.name.starts_with('M') {
        1.0
    } else {
        25.4
    };
    let row = CLOSE_LOOSE.iter().find(|(name, ..)| *name == size.name);
    match (fit, row) {
        ("close", Some((_, close, _))) => close * scale,
        ("loose", Some((_, _, loose))) => loose * scale,
        _ => size.clearance,
    }
}

/// The size name that takes its dimensions from the feature.
pub(super) const CUSTOM: &str = "custom";

/// The pitch of the size's thread: ISO coarse, or UNC from the name's threads per inch.
pub(super) fn pitch(size: &Size) -> Option<f64> {
    match size.name.split_once('-') {
        Some((_, per_inch)) => per_inch.parse::<f64>().ok().map(|n| 25.4 / n),
        None => size
            .name
            .strip_prefix('M')
            .and_then(|d| d.parse().ok())
            .and_then(|d| crate::thread::coarse_pitch(d, true)),
    }
}

/// The nominal (major) diameter a size is named for, millimetres.
pub(super) fn nominal(size: &Size) -> Option<f64> {
    let name = size.name.split('-').next()?;
    if let Some(metric) = name.strip_prefix('M') {
        return metric.parse().ok();
    }
    if let Some(number) = name.strip_prefix('#') {
        return number
            .parse::<f64>()
            .ok()
            .map(|n| (0.06 + 0.013 * n) * 25.4);
    }
    match name.split_once('/') {
        Some((over, under)) => Some(over.parse::<f64>().ok()? / under.parse::<f64>().ok()? * 25.4),
        None => name.parse::<f64>().ok().map(|inches| inches * 25.4),
    }
}

/// Every size a hole can be, `custom` last.
pub(super) fn size_names() -> Vec<&'static str> {
    SIZES.iter().map(|s| s.name).chain([CUSTOM]).collect()
}

/// The table row of `name`; `None` for `custom`.
pub(super) fn find(name: &str) -> Option<&'static Size> {
    SIZES.iter().find(|s| s.name == name)
}

/// What a table size drills, in millimetres, for the panel's section drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoleDims {
    /// The hole's diameter.
    pub diameter: f64,
    /// Counterbore diameter and depth.
    pub bore: Option<(f64, f64)>,
    /// Countersink diameter and included angle in degrees.
    pub sink: Option<(f64, f64)>,
}

/// The dimensions of a `kind` hole of `size` with `fit`; `None` for a custom size, and for a
/// PEM hole in a size PEM does not make.
pub fn hole_dims(kind: &str, size: &str, fit: &str) -> Option<HoleDims> {
    let size = find(size)?;
    let diameter = match kind {
        "tapped" => size.tap,
        "pem" => size.pem?,
        _ => clearance(size, fit),
    };
    Some(HoleDims {
        diameter,
        bore: (kind == "counterbore").then_some((size.bore, size.bore_depth)),
        sink: (kind == "countersink").then_some((size.sink, size.sink_angle)),
    })
}
