//! A type grouped with its impls.
//!
//! The map the design follows labels a type `GlobSet + 2 impls` and keeps the
//! type and its impls together even when the file has them apart. The rule it
//! uses cannot be read from the recordings; the one here is the smallest that
//! can be checked: **the impls of a type are the impl blocks of the same file
//! whose target is that type's name**, with or without a trait, whatever
//! their generic arguments. Nothing is moved: the group is a count the type's
//! card shows.

use super::{Construct, ConstructKind};

/// A type of a file and the impl blocks of the same file that are for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeGroup {
    /// Index of the type in the file's constructs.
    pub ty: usize,
    /// Indices of its impls, in source order.
    pub impls: Vec<usize>,
}

impl TypeGroup {
    /// What the type's card says of the group: `+ 2 impls`.
    pub fn note(&self) -> String {
        format!("+ {} {}", self.impls.len(), if self.impls.len() == 1 { "impl" } else { "impls" })
    }
}

/// The name an impl is for: `Reader<'a,R>` is for `Reader`, `&'a Flag` for
/// `Flag`, `fmt::Formatter` for `Formatter`.
fn target_name(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    let name = name.trim_start_matches(|c: char| c == '&' || c == '*' || c.is_whitespace());
    // A lifetime after a reference: `&'a Flag`.
    let name = if name.starts_with('\'') { name.split_whitespace().nth(1).unwrap_or(name) } else { name };
    let name = name.strip_prefix("mut ").unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name).trim()
}

/// The type groups of one file's constructs (`constructs[0]` is the file):
/// one for each struct, enum, union or trait directly in the file or in one
/// of its inline modules that has at least one impl beside it.
pub fn type_groups(constructs: &[Construct]) -> Vec<TypeGroup> {
    let is_type = |kind: ConstructKind| matches!(kind, ConstructKind::Struct | ConstructKind::Enum | ConstructKind::Union | ConstructKind::Trait);
    let is_impl = |kind: ConstructKind| matches!(kind, ConstructKind::Impl | ConstructKind::TraitImpl);
    constructs
        .iter()
        .enumerate()
        .filter(|(_, ty)| is_type(ty.kind) && !ty.name.is_empty())
        .filter_map(|(at, ty)| {
            let impls: Vec<usize> = constructs
                .iter()
                .enumerate()
                // Beside the type: in the same file or the same inline module.
                .filter(|(_, other)| is_impl(other.kind) && other.parent == ty.parent && target_name(&other.name) == ty.name)
                .map(|(index, _)| index)
                .collect();
            (!impls.is_empty()).then_some(TypeGroup { ty: at, impls })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::analysis::scopes::extract;

    fn groups(source: &str) -> Vec<(String, Vec<String>, String)> {
        let all = extract(Path::new("lib.rs"), source);
        type_groups(&all)
            .into_iter()
            .map(|group| {
                (all[group.ty].name.clone(), group.impls.iter().map(|&at| all[at].key.to_string()).collect(), group.note())
            })
            .collect()
    }

    #[test]
    fn a_type_is_grouped_with_the_impls_of_its_file_wherever_they_are() {
        let source = "pub struct GlobSet { len: usize }\n\nfn between() {}\n\nimpl GlobSet {\n    fn new() -> Self { todo!() }\n}\n\nenum Lone { A }\n\nimpl std::fmt::Debug for GlobSet {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { todo!() }\n}\n\nstruct Reader<'a, R> { r: &'a R }\nimpl<'a, R> Reader<'a, R> {}\n";
        assert_eq!(
            groups(source),
            [
                (
                    "GlobSet".to_owned(),
                    vec!["lib.rs::impl GlobSet".to_owned(), "lib.rs::impl std::fmt::Debug for GlobSet".to_owned()],
                    "+ 2 impls".to_owned()
                ),
                ("Reader".to_owned(), vec!["lib.rs::impl Reader<'a,R>".to_owned()], "+ 1 impl".to_owned()),
            ],
            "a type without an impl is not a group"
        );
    }

    #[test]
    fn an_impl_belongs_to_the_type_beside_it_not_to_one_of_the_same_name_elsewhere() {
        // The impl is in the module; the type of the same name outside is not its type.
        let source = "struct Flag;\nstruct Mode { a: u8 }\nmod inner {\n    struct Mode { b: u8 }\n    impl Mode {}\n}\n";
        let found = groups(source);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, ["lib.rs::mod inner::impl Mode"]);
        // An impl of a foreign type groups with nothing.
        assert!(groups("struct A { x: u8 }\nimpl Clone for B { fn clone(&self) -> Self { todo!() } }\n").is_empty());
    }

    #[test]
    fn the_target_of_an_impl_is_the_name_of_its_type() {
        for (written, name) in [("GlobSet", "GlobSet"), ("Reader<'a,R>", "Reader"), ("&'a Flag", "Flag"), ("fmt::Formatter<'_>", "Formatter"), ("&mut Walk", "Walk")] {
            assert_eq!(target_name(written), name, "{written}");
        }
    }
}
