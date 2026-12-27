//! Stable identifiers.
//!
//! An id is minted once, at random, and never reused. Ids carry **no order**: two branches of a
//! project mint ids independently, so nothing may compare ids to learn which thing was created
//! first. (`Ord` is implemented only so ids can be keys of deterministic maps.)
//!
//! Text form: `<prefix>_<suffix>`, where the suffix is 1 to 32 characters of `[a-z0-9]`. Minted
//! ids use 8 characters from a 32-letter alphabet (40 bits). Hand-written ids such as `e_a1`
//! are valid, which keeps examples and tests readable.

use std::fmt;

/// Alphabet for minted suffixes: lower-case letters and digits without `l`, `o`, `0`, `1`.
const ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
const MINTED_LEN: usize = 8;
const MAX_SUFFIX_LEN: usize = 32;

/// Why a string is not a valid id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    /// The text does not start with the expected prefix and an underscore.
    #[error("id `{text}` must start with `{prefix}_`")]
    WrongPrefix {
        /// The offending text.
        text: String,
        /// The prefix this id type requires.
        prefix: &'static str,
    },
    /// The suffix is empty, too long or has characters outside `[a-z0-9]`.
    #[error("id `{text}` must have 1 to 32 characters of a-z or 0-9 after the prefix")]
    BadSuffix {
        /// The offending text.
        text: String,
    },
}

fn mint_suffix() -> String {
    let mut bytes = [0u8; MINTED_LEN];
    // The operating system's random source failing is not recoverable for an interactive app.
    getrandom::fill(&mut bytes).expect("operating system random source is unavailable");
    bytes
        .iter()
        .map(|b| ALPHABET[(b & 31) as usize] as char)
        .collect()
}

/// Where the random part of a new id comes from.
///
/// Normally that is [`RandomIds`]. Replaying a journal uses a source that hands back the ids
/// minted the first time, so a replay rebuilds exactly the same document.
pub trait IdSource {
    /// The suffix of the next id: 1 to 32 characters of `[a-z0-9]`.
    fn suffix(&mut self) -> String;
}

/// The operating system's random source.
#[derive(Debug, Clone, Copy, Default)]
pub struct RandomIds;

impl IdSource for RandomIds {
    fn suffix(&mut self) -> String {
        mint_suffix()
    }
}

fn check(text: &str, prefix: &'static str) -> Result<(), IdError> {
    let suffix = text
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('_'))
        .ok_or_else(|| IdError::WrongPrefix {
            text: text.to_owned(),
            prefix,
        })?;
    let ok = !suffix.is_empty()
        && suffix.len() <= MAX_SUFFIX_LEN
        && suffix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(IdError::BadSuffix {
            text: text.to_owned(),
        })
    }
}

macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident, $prefix:literal) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(Box<str>);

        impl $name {
            /// The prefix of this id type's text form.
            pub const PREFIX: &'static str = $prefix;

            /// Mints a new random id.
            pub fn mint() -> Self {
                Self(format!("{}_{}", $prefix, mint_suffix()).into_boxed_str())
            }

            /// Mints an id whose suffix comes from `source`. Fails only if the source hands
            /// out an invalid suffix (a damaged journal).
            pub fn mint_from(source: &mut dyn IdSource) -> Result<Self, IdError> {
                Self::parse(&format!("{}_{}", $prefix, source.suffix()))
            }

            /// Parses the text form.
            pub fn parse(text: &str) -> Result<Self, IdError> {
                check(text, $prefix)?;
                Ok(Self(text.into()))
            }

            /// The text form.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(text: String) -> Result<Self, IdError> {
                Self::parse(&text)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0.into()
            }
        }

        impl std::str::FromStr for $name {
            type Err = IdError;
            fn from_str(text: &str) -> Result<Self, IdError> {
                Self::parse(text)
            }
        }
    };
}

define_id!(
    /// Identifies a feature in a part (`f_7kq2m9xa`).
    FeatureId,
    "f"
);
define_id!(
    /// Identifies a sketch entity (`e_a1`). The anchor of persistent naming: sketch tools must
    /// keep an entity's id whenever the entity is modified rather than replaced.
    EntityId,
    "e"
);
define_id!(
    /// Identifies a sketch constraint or dimension.
    ConstraintId,
    "c"
);
define_id!(
    /// Identifies a parameter. The parameter's *name* is a label and can change; this cannot.
    ParamId,
    "p"
);
define_id!(
    /// Identifies a requirement of a part (`q_7kq2m9xa`).
    ReqId,
    "q"
);
define_id!(
    /// Identifies a custom property of a part (`r_7kq2m9xa`).
    PropId,
    "r"
);
define_id!(
    /// Identifies a configuration of a part (`cfg_7kq2m9xa`).
    ConfigId,
    "cfg"
);
define_id!(
    /// Identifies a component of an assembly: one copy of a part or sub-assembly
    /// (`cmp_7kq2m9xa`).
    ComponentId,
    "cmp"
);
define_id!(
    /// Identifies a sheet of a drawing (`sh_7kq2m9xa`).
    SheetId,
    "sh"
);
define_id!(
    /// Identifies a view on a drawing sheet (`vw_7kq2m9xa`).
    ViewId,
    "vw"
);
define_id!(
    /// Identifies a dimension on a drawing (`dim_7kq2m9xa`).
    DimensionId,
    "dim"
);
define_id!(
    /// Identifies an annotation on a drawing sheet (`an_7kq2m9xa`).
    AnnotationId,
    "an"
);
define_id!(
    /// Identifies a table on a drawing sheet (`tb_7kq2m9xa`).
    TableId,
    "tb"
);
define_id!(
    /// Identifies a balloon on a drawing view (`bal_7kq2m9xa`).
    BalloonId,
    "bal"
);
define_id!(
    /// Identifies a mate of an assembly (`m_7kq2m9xa`).
    MateId,
    "m"
);
define_id!(
    /// Identifies a component pattern or mirror of an assembly (`cpat_7kq2m9xa`).
    PatternId,
    "cpat"
);
define_id!(
    /// Identifies a document (part, assembly, later drawing) inside a project.
    DocId,
    "d"
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn minted_ids_are_valid_and_distinct() {
        let ids: BTreeSet<FeatureId> = (0..2000).map(|_| FeatureId::mint()).collect();
        assert_eq!(ids.len(), 2000);
        for id in &ids {
            assert_eq!(id.as_str().len(), 2 + MINTED_LEN);
            assert_eq!(FeatureId::parse(id.as_str()).as_ref(), Ok(id));
        }
    }

    #[test]
    fn hand_written_ids_parse() {
        assert_eq!(
            EntityId::parse("e_a1").map(|i| i.to_string()),
            Ok("e_a1".to_owned())
        );
    }

    #[test]
    fn wrong_prefix_and_bad_suffix_are_rejected() {
        assert!(matches!(
            FeatureId::parse("e_abc"),
            Err(IdError::WrongPrefix { .. })
        ));
        assert!(matches!(
            FeatureId::parse("fabc"),
            Err(IdError::WrongPrefix { .. })
        ));
        assert!(matches!(
            FeatureId::parse("f_"),
            Err(IdError::BadSuffix { .. })
        ));
        assert!(matches!(
            FeatureId::parse("f_AB"),
            Err(IdError::BadSuffix { .. })
        ));
        assert!(matches!(
            FeatureId::parse("f_a/b"),
            Err(IdError::BadSuffix { .. })
        ));
        assert!(FeatureId::parse(&format!("f_{}", "a".repeat(33))).is_err());
    }

    #[test]
    fn serde_uses_the_text_form_and_validates() {
        let id = FeatureId::parse("f_7kq2m9xa").expect("valid");
        assert_eq!(
            serde_json::to_string(&id).expect("serialises"),
            "\"f_7kq2m9xa\""
        );
        assert_eq!(
            serde_json::from_str::<FeatureId>("\"f_7kq2m9xa\"").expect("parses"),
            id
        );
        assert!(serde_json::from_str::<FeatureId>("\"x_7kq2m9xa\"").is_err());
    }
}
