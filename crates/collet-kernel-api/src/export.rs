//! An assembly as it is written to a STEP file: products, and copies of them placed.

use crate::{BodyId, Transform};

/// One product of the file: a part or an assembly.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportDefinition {
    /// The product name a reader shows.
    pub name: String,
    /// What it is made of.
    pub content: ExportContent,
}

/// What a product is made of.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportContent {
    /// The bodies of a part, in part coordinates.
    Part(Vec<BodyId>),
    /// Copies of products listed before this one.
    Assembly(Vec<ExportInstance>),
}

/// One copy of a product in an assembly.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportInstance {
    /// The name of this copy.
    pub name: String,
    /// The index of the product in the list; it must be before the assembly that holds it.
    pub definition: usize,
    /// Where it sits in that assembly. A motion, not a mirror.
    pub placement: Transform,
}
