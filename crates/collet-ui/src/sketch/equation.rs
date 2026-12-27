//! Typing an equation in the dimension value field, as in SolidWorks: `=` starts it, the
//! dimensions that can be used are listed under the field while typing.

use serde_json::Value;

/// A dimension the equation may use.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// What goes into the text: `D1`, or `D1@Sketch2` for another sketch.
    pub name: String,
    /// Its value as typed, shown beside the name.
    pub value: String,
}

/// The first `D<n>` that none of `taken` has.
pub fn next_name(taken: &[String]) -> String {
    (1..)
        .map(|n| format!("D{n}"))
        .find(|name| !taken.contains(name))
        .unwrap_or_default()
}

/// True if `text` is an equation being typed: it starts with `=`.
pub fn is_equation(text: &str) -> bool {
    text.trim_start().starts_with('=')
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '@'
}

/// The word being typed at the end of `text`: where it starts and what it is so far.
pub fn last_word(text: &str) -> (usize, &str) {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_name_char(*c))
        .last()
        .map_or(text.len(), |(i, _)| i);
    (start, &text[start..])
}

/// `text` with its last word replaced by `name`.
pub fn complete(text: &str, name: &str) -> String {
    let (start, _) = last_word(text);
    format!("{}{name}", &text[..start])
}

/// The candidates whose name starts with the word being typed (any case). A word with an `@`
/// is looking for a dimension of another sketch; otherwise only this sketch's are offered.
pub fn matching<'a>(
    text: &str,
    own: &'a [Candidate],
    other: &'a [Candidate],
) -> Vec<&'a Candidate> {
    let (_, word) = last_word(text);
    let word = word.to_lowercase();
    let from = if word.contains('@') { other } else { own };
    from.iter()
        .filter(|c| c.name.to_lowercase().starts_with(&word))
        .collect()
}

/// The value to store for what was typed: a plain value (`25 mm`), an equation (`=D1-10`) or
/// the SolidWorks long form (`D2 = D1-10`, where `D2` is the dimension being edited). Says
/// what to type when it is none of them.
pub fn normalize(text: &str, own_name: &str) -> Result<String, String> {
    let text = text.trim();
    let mut value = text;
    if let Some((left, right)) = text.split_once('=') {
        let left = left.trim();
        if !left.is_empty() && left != own_name {
            return Err(format!(
                "This dimension is {own_name}: type `={}` or `{own_name} = {}`, not `{left} = ...`",
                right.trim(),
                right.trim()
            ));
        }
        value = right.trim();
    }
    if value.contains('=') {
        return Err(
            "Only one `=` is needed, at the start: type `=D1-10` or `D2 = D1-10`".to_owned(),
        );
    }
    if value.is_empty() {
        return Err(format!(
            "Type a value such as `25 mm`, or `=` and an equation such as `=D1-10` \
             (dimension names, numbers and + - * /); {own_name} is this dimension"
        ));
    }
    Ok(value.to_owned())
}

/// What is wrong with `value` as an equation or value, in words that say what to type.
pub fn explain(value: &str, error: &str) -> String {
    format!(
        "`{value}` is not a value or equation: {error}. Type a number such as `25 mm`, or `=` \
         and an equation such as `=D1-10`"
    )
}

/// The dimensions of a sketch definition that can be used by an equation, except `skip`
/// (the one being edited) and driven ones. `sketch` qualifies the names (`D1@Sketch2`).
pub fn candidates(dimensions: &Value, skip: Option<&str>, sketch: Option<&str>) -> Vec<Candidate> {
    let list = dimensions.as_array().map_or(&[][..], Vec::as_slice);
    list.iter()
        .enumerate()
        .filter(|(_, d)| d.get("driven").is_none() && skip != d["id"].as_str())
        .filter_map(|(i, d)| {
            let name = super::dimension::name_of(d, i);
            let value = match &d["value"] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            let name = match sketch {
                Some(s) => collet_core::expr::dimension_key(&name, s),
                None => name,
            };
            Some(Candidate { name, value })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forms_solidworks_users_type() {
        for text in ["D1-10", "=D1-10", "= D1-10", "D2 = D1 -10", "D2=D1 -10"] {
            let got = normalize(text, "D2").expect("a value");
            assert!(got == "D1-10" || got == "D1 -10", "{text}: {got}");
        }
        assert_eq!(normalize("25 mm", "D2").expect("a value"), "25 mm");
    }

    #[test]
    fn errors_say_what_to_type() {
        assert!(
            normalize("", "D2")
                .expect_err("an error")
                .contains("=D1-10")
        );
        assert!(
            normalize("=", "D2")
                .expect_err("an error")
                .contains("=D1-10")
        );
        assert!(
            normalize("D3 = D1", "D2")
                .expect_err("an error")
                .contains("This dimension is D2")
        );
        assert!(
            normalize("D2 = D1 = 3", "D2")
                .expect_err("an error")
                .contains("Only one `=`")
        );
    }

    #[test]
    fn the_word_being_typed_is_completed() {
        assert_eq!(last_word("=D1-1"), (4, "1"));
        assert_eq!(last_word("=D1-D"), (4, "D"));
        assert_eq!(last_word("="), (1, ""));
        assert_eq!(complete("=D1-D", "D2"), "=D1-D2");
        assert_eq!(complete("=", "D1"), "=D1");
        assert_eq!(complete("=D1@Sk", "D1@Sketch1"), "=D1@Sketch1");
    }

    #[test]
    fn only_this_sketch_is_listed_until_an_at_sign() {
        let own = vec![Candidate {
            name: "D1".into(),
            value: "5".into(),
        }];
        let other = vec![Candidate {
            name: "D1@Sketch1".into(),
            value: "7".into(),
        }];
        assert_eq!(matching("=", &own, &other), vec![&own[0]]);
        assert_eq!(matching("=D", &own, &other), vec![&own[0]]);
        assert_eq!(matching("=D1@", &own, &other), vec![&other[0]]);
    }
}
