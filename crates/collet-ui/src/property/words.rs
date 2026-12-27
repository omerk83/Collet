//! The words the panel shows for what a definition and a command say in file terms.

use collet_app_core::Param;

/// A choice of the panel as a person reads it: `up_to_next` is "Up To Next". A word that is
/// not a plain lower-case one (a hole size, a unit) stays as it is.
pub(super) fn option(word: &str) -> String {
    // A structural member's corner treatments, as SolidWorks names them.
    match word {
        "butt1" => return "End Butt 1".to_owned(),
        "butt2" => return "End Butt 2".to_owned(),
        _ => {}
    }
    let plain = word.len() > 2 && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    if !plain {
        return word.to_owned();
    }
    let capital = |part: &str| {
        let mut letters = part.chars();
        letters
            .next()
            .map(|first| first.to_ascii_uppercase().to_string() + letters.as_str())
            .unwrap_or_default()
    };
    word.split('_').map(capital).collect::<Vec<_>>().join(" ")
}

/// What a refused command says, without the file's names, as the start of a sentence.
pub(super) fn problem(text: &str, params: &[Param]) -> String {
    let text = plain(text, params);
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => text,
    }
}

/// The text with the type's prefix gone and every input called by its label.
pub(super) fn plain(text: &str, params: &[Param]) -> String {
    let text = text
        .strip_prefix("definition of `")
        .and_then(|rest| rest.split_once("`: "))
        .map_or(text, |(_, rest)| rest);
    let mut text = text.replace(" a angle", " an angle");
    for param in params {
        let (key, label) = (&param.key, &param.label);
        text = text.replace(&format!("`{key}`"), label);
        if let Some(rest) = text
            .strip_prefix(key.as_str())
            .and_then(|r| r.strip_prefix(": "))
        {
            text = if rest.starts_with("missing") {
                format!("{label} is needed.")
            } else {
                format!("{label}: {rest}")
            };
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_read_as_words() {
        assert_eq!(option("up_to_next"), "Up To Next");
        assert_eq!(option("new"), "New");
        assert_eq!(option("M3"), "M3");
        assert_eq!(option("mm"), "mm");
    }

    #[test]
    fn a_refusal_loses_the_file_names() {
        let text = "definition of `builtin/plane`: offset plane: needs a distance";
        assert_eq!(problem(text, &[]), "Offset plane: needs a distance");
        assert_eq!(
            plain("found a angle", &[]),
            "found an angle",
            "the article follows the word"
        );
    }
}
