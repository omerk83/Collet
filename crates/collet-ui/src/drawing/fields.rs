//! What the box for typing into a title block field holds.
//!
//! A field is often a link, such as `$PRP:"DrawnBy"`. Typing must never add to the link
//! text (it is not what the sheet shows): a field linked to one drawing property holds that
//! property's value and typing sets it, so the link stays; any other linked field starts
//! empty, with the link as a hint, and what is typed takes its place.

use collet_app_core::Drawing;
use serde_json::{Value, json};

/// The drawing property `text` is a link to, if it is nothing but that link.
fn own_property(text: &str) -> Option<&str> {
    let name = text.strip_prefix("$PRP:\"")?.strip_suffix('"')?;
    (!name.is_empty() && !name.contains('"')).then_some(name)
}

/// What the box holds when it is opened, and the hint it shows while empty.
pub(super) fn open(drawing: &Drawing, text: &str) -> (String, String) {
    if let Some(name) = own_property(text) {
        let value = drawing.properties.iter().find(|p| p.name == name);
        return (
            value.map(|p| p.value.clone()).unwrap_or_default(),
            String::new(),
        );
    }
    if text.contains('$') {
        (String::new(), text.to_owned())
    } else {
        (text.to_owned(), String::new())
    }
}

/// The command for `typed` in the field `field` of `sheet`, which reads `text`; `None` if
/// nothing was changed.
pub(super) fn typed(
    drawing: &Drawing,
    sheet: &collet_core::SheetId,
    field: &str,
    text: &str,
    typed: &str,
) -> Option<(&'static str, Value)> {
    if typed == open(drawing, text).0 {
        return None;
    }
    match own_property(text) {
        // A link typed in takes the old one's place.
        Some(name) if !typed.starts_with('$') => Some((
            "drawing.property_set",
            json!({"name": name, "value": typed}),
        )),
        _ => Some((
            "sheet.set_field",
            json!({"sheet": sheet, "field": field, "text": typed}),
        )),
    }
}
