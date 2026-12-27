//! TypeScript to JavaScript, and from a position in the JavaScript back to the script's own
//! line (a source map), so errors name the line the author wrote.

use std::path::Path;

use oxc_allocator::Allocator;
use oxc_codegen::{Codegen, CodegenOptions, CodegenReturn};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{TransformOptions, Transformer};

use crate::ScriptError;

/// Plain JavaScript with the means to map positions back.
#[derive(Debug, Clone)]
pub(crate) struct Transpiled {
    pub js: String,
    map: LineMap,
}

/// For each generated line, the segments `(generated column, original line, original column)`
/// sorted by column. Lines and columns are 0-based.
#[derive(Debug, Clone, Default)]
struct LineMap {
    lines: Vec<Vec<(u32, u32, u32)>>,
}

impl Transpiled {
    /// The 1-based `(line, column)` in the script for a 1-based position in the JavaScript.
    pub fn original(&self, line: u32, column: u32) -> Option<(u32, u32)> {
        self.map
            .lookup(line.checked_sub(1)?, column.saturating_sub(1))
    }
}

impl LineMap {
    fn lookup(&self, line: u32, column: u32) -> Option<(u32, u32)> {
        let segments = self.lines.get(line as usize)?;
        let at = segments.partition_point(|s| s.0 <= column);
        let (_, l, c) = *segments.get(at.checked_sub(1)?)?;
        Some((l + 1, c + 1))
    }

    /// Reads the `mappings` of a version 3 source map (one source).
    fn parse(mappings: &str) -> LineMap {
        let mut lines = Vec::new();
        let (mut src_line, mut src_col) = (0i64, 0i64);
        for line in mappings.split(';') {
            let mut col = 0i64;
            let mut segments = Vec::new();
            for segment in line.split(',').filter(|s| !s.is_empty()) {
                let values = decode_vlq(segment);
                col += values.first().copied().unwrap_or(0);
                if values.len() >= 4 {
                    src_line += values[2];
                    src_col += values[3];
                    segments.push((
                        col.max(0) as u32,
                        src_line.max(0) as u32,
                        src_col.max(0) as u32,
                    ));
                }
            }
            lines.push(segments);
        }
        LineMap { lines }
    }
}

fn decode_vlq(segment: &str) -> Vec<i64> {
    const DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut value, mut shift) = (Vec::new(), 0i64, 0u32);
    for ch in segment.chars() {
        let Some(digit) = DIGITS.find(ch) else {
            continue;
        };
        let digit = digit as i64;
        value += (digit & 31) << shift;
        if digit & 32 != 0 {
            shift += 5;
        } else {
            out.push(if value & 1 == 1 {
                -(value >> 1)
            } else {
                value >> 1
            });
            (value, shift) = (0, 0);
        }
    }
    out
}

fn position(source: &str, offset: usize) -> (u32, u32) {
    let before = &source[..offset.min(source.len())];
    let line = before.matches('\n').count() as u32 + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) as u32 + 1;
    (line, column)
}

/// Strips the types of a TypeScript script. A syntax error names the line and column.
pub(crate) fn transpile(name: &str, source: &str) -> Result<Transpiled, ScriptError> {
    let allocator = Allocator::default();
    let path = Path::new(name);
    let source_type = SourceType::ts().with_module(true);
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if parsed.diagnostics.has_errors() {
        let first = parsed
            .diagnostics
            .errors()
            .next()
            .map(|d| (d.message.to_string(), d.labels.first().map(|l| l.offset())));
        return Err(syntax_error(name, source, first));
    }
    let mut program = parsed.program;
    let scoping = SemanticBuilder::new()
        .build(&program)
        .semantic
        .into_scoping();
    let done = Transformer::new(&allocator, path, &TransformOptions::default())
        .build_with_scoping(scoping, &mut program);
    if done.diagnostics.has_errors() {
        let first = done
            .diagnostics
            .errors()
            .next()
            .map(|d| (d.message.to_string(), d.labels.first().map(|l| l.offset())));
        return Err(syntax_error(name, source, first));
    }
    let options = CodegenOptions {
        source_map_path: Some(path.to_path_buf()),
        ..CodegenOptions::default()
    };
    let CodegenReturn { code, map, .. } = Codegen::new().with_options(options).build(&program);
    let map = map
        .map(|m| LineMap::parse(mappings_of(&m.to_json_string())))
        .unwrap_or_default();
    Ok(Transpiled { js: code, map })
}

fn mappings_of(json: &str) -> &str {
    let Some(start) = json.find("\"mappings\":\"") else {
        return "";
    };
    let rest = &json[start + 12..];
    rest.split('"').next().unwrap_or("")
}

fn syntax_error(name: &str, source: &str, first: Option<(String, Option<u32>)>) -> ScriptError {
    let (message, offset) =
        first.unwrap_or_else(|| ("the script cannot be parsed".to_owned(), None));
    let (line, column) = offset.map_or((1, 1), |o| position(source, o as usize));
    ScriptError::Syntax {
        file: name.to_owned(),
        line,
        column,
        message,
    }
}
