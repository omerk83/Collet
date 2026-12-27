//! The name of a face, edge or vertex as a person reads it: `Extrude1 end face`.

use collet_doc::{EdgeName, Role, Source, TopoName, VertexName};

/// What `text`, a name in its stored form, is called. `named` gives the name on screen of a
/// feature or sketch entity id. `None` if `text` is not such a name.
pub fn topology_name(text: &str, named: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if text.starts_with('(') {
        let edge: EdgeName = text.parse().ok()?;
        Some(of_faces(
            "edge between",
            edge.faces(),
            edge.ordinal(),
            named,
        ))
    } else if text.starts_with('<') {
        let vertex: VertexName = text.parse().ok()?;
        Some(of_faces(
            "corner of",
            vertex.faces(),
            vertex.ordinal(),
            named,
        ))
    } else {
        Some(face(&text.parse().ok()?, named))
    }
}

fn of_faces(
    what: &str,
    faces: &[TopoName],
    ordinal: Option<u32>,
    named: &dyn Fn(&str) -> Option<String>,
) -> String {
    let faces: Vec<String> = faces.iter().map(|f| face(f, named)).collect();
    let list = match faces.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => faces.join(""),
    };
    match ordinal {
        Some(n) => format!("{what} {list} ({})", u64::from(n) + 1),
        None => format!("{what} {list}"),
    }
}

fn is_member_end(source: &Source) -> bool {
    matches!(source, Source::SketchEntity(id)
        if id.as_str().ends_with("xstart") || id.as_str().ends_with("xend"))
}

fn face(name: &TopoName, named: &dyn Fn(&str) -> Option<String>) -> String {
    let feature = named(&name.feature.to_string()).unwrap_or_else(|| "a feature".to_owned());
    let role = match &name.role {
        // The ends of a structural member are cut by blocks, so their names are side names;
        // to the person they are ends.
        Role::Side if name.sources.iter().any(is_member_end) => "end face".to_owned(),
        Role::Side => "side face".to_owned(),
        Role::CapStart => "start face".to_owned(),
        Role::CapEnd => "end face".to_owned(),
        Role::Blend => "blend face".to_owned(),
        Role::Offset => "offset face".to_owned(),
        Role::Instance => "copy".to_owned(),
        Role::Imported => "face".to_owned(),
        Role::Script(role) => format!("{} face", role.replace('-', " ")),
    };
    let from: Vec<String> = name
        .sources
        .iter()
        .filter_map(|source| match source {
            Source::SketchEntity(id) => named(&id.to_string()),
            Source::Face(f) => Some(face(f, named)),
            Source::Edge(e) => Some(of_faces("edge between", e.faces(), e.ordinal(), named)),
            Source::Index(n) => Some(format!("number {n}")),
        })
        .collect();
    let mut out = format!("{feature} {role}");
    // An imported face has no history to name it from: its number is a fingerprint of its
    // geometry. Four digits of it tell the faces apart on screen.
    if name.role == Role::Imported {
        if let Some(Source::Index(n)) = name.sources.first() {
            out.push_str(&format!(" {:04}", n % 10_000));
        }
    } else if !from.is_empty() {
        out.push_str(&format!(" ({})", from.join(", ")));
    }
    if name.piece.is_some() {
        out.push_str(", split piece");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::topology_name;

    #[test]
    fn an_imported_face_shows_four_digits_of_its_fingerprint() {
        let named = |_: &str| Some("block".to_owned());
        let said = topology_name("f_abcdefgh/imported/#4182110558", &named);
        assert_eq!(said.as_deref(), Some("block face 0558"));
    }
}
