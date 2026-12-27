//! Records for views that show only part of a model, or cut it open (task 21-2).
//!
//! Points are in a view's own coordinates: millimetres of the model from where the model's
//! origin lands, `x` right and `y` up, so that they stay on the part when the model changes and
//! whatever the view's scale and place.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::Object;

/// A closed region of a view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Outline {
    /// A circle.
    Circle {
        /// Its centre.
        centre: [f64; 2],
        /// Its radius.
        radius: f64,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
    /// Three or more corners, in order.
    Polygon {
        /// The corners.
        points: Vec<[f64; 2]>,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
}

/// A band taken out of a view, with the two sides drawn close together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Break {
    /// Which way the break runs through the part: `vertical` takes out a span of `x`,
    /// `horizontal` a span of `y`.
    pub runs: String,
    /// Where the span starts.
    pub from: f64,
    /// Where it ends.
    pub to: f64,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// A pocket cut into a view to show what is inside.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BrokenOut {
    /// The corners of the pocket, three or more, in order.
    pub outline: Vec<[f64; 2]>,
    /// How far it goes in from the nearest face of the part, millimetres.
    pub depth: f64,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}
