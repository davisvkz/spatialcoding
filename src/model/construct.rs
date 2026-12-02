//! What a construct is: its kind, how it is presented and where it lives.

use std::ops::Range;

use super::key::ConstructKey;
use crate::analysis::dependencies::LineSpan;

/// How the map presents a construct.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScopeVariant {
    Directory,
    File,
    /// A construct known by its name: a type, a function, a field…
    Named,
    /// A construct without a name of its own (`use`, `const`, a header row).
    Anon,
    /// Reserved: a container that stacks its children in lanes. Nothing builds
    /// it yet; the semantic levels do.
    Lanes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConstructKind {
    Directory,
    File,
    Struct,
    Union,
    Enum,
    Trait,
    Impl,
    TraitImpl,
    Module,
    TypeAlias,
    Class,
    Interface,
    Function,
    Method,
    Field,
    Variant,
    Import,
    Const,
    Static,
    Macro,
    InnerAttribute,
    AssociatedType,
    /// The opening line(s) of a container, up to its `{`.
    Header,
    /// The closing line of a container.
    Footer,
}

impl ConstructKind {
    /// The word for the kind where a construct is matched or listed by it. A
    /// card's title uses [`Self::title`].
    pub fn label(self) -> &'static str {
        match self {
            Self::Directory => "directory",
            Self::File => "file",
            Self::Struct => "struct",
            Self::Union => "union",
            Self::Enum => "enum",
            Self::Trait => "trait",
            Self::Impl | Self::TraitImpl => "impl",
            Self::Module => "module",
            Self::TypeAlias => "type",
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Function => "function",
            Self::Method => "method",
            Self::Field => "field",
            Self::Variant => "variant",
            Self::Import => "import",
            Self::Const => "const",
            Self::Static => "static",
            Self::Macro => "macro",
            Self::InnerAttribute => "inner_attribute",
            Self::AssociatedType => "associated_type",
            Self::Header => "header",
            Self::Footer => "footer",
        }
    }

    /// The word a card's title shows for the kind. It is [`Self::label`]
    /// except for a trait impl, which the map tells apart from an inherent
    /// impl by its title as well as by its color.
    pub fn title(self) -> &'static str {
        match self {
            Self::TraitImpl => "trait impl",
            other => other.label(),
        }
    }

    /// The color family of the kind; `None` for rows that take their
    /// container's colors.
    pub fn hue(self) -> Option<Hue> {
        Some(match self {
            Self::Directory => Hue::Directory,
            Self::File => Hue::File,
            Self::Struct | Self::Union | Self::Class | Self::Interface => Hue::Type,
            Self::Enum => Hue::Enum,
            Self::Trait | Self::TraitImpl => Hue::Trait,
            Self::Impl => Hue::Impl,
            Self::Module => Hue::Module,
            Self::TypeAlias | Self::AssociatedType => Hue::TypeAlias,
            Self::Function | Self::Method => Hue::Method,
            Self::Field => Hue::Field,
            Self::Variant => Hue::Variant,
            Self::Import
            | Self::Const
            | Self::Static
            | Self::Macro
            | Self::InnerAttribute
            | Self::Header
            | Self::Footer => return None,
        })
    }
}

/// A color family, as an OKLCH hue angle. The colors themselves belong to the
/// theme; the model only says which family a construct is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hue {
    File,
    Directory,
    Type,
    TypeAlias,
    Method,
    /// A signature without a body, as in a trait.
    MethodAlt,
    Trait,
    Impl,
    Enum,
    Variant,
    Field,
    Module,
}

impl Hue {
    pub fn degrees(self) -> f32 {
        match self {
            Self::File => 0.0,
            Self::Directory => 90.0,
            Self::Type => 95.0,
            Self::TypeAlias => 120.0,
            Self::Method => 260.0,
            Self::MethodAlt => 218.0,
            Self::Trait => 322.0,
            Self::Impl => 292.0,
            Self::Enum => 175.0,
            Self::Variant => 195.0,
            Self::Field => 65.0,
            Self::Module => 25.0,
        }
    }
}

/// How visible a construct is outside its module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    /// The language or the construct has no visibility to speak of: an enum
    /// variant, a member of a trait or of a trait impl, anything outside Rust.
    Unknown,
    Private,
    /// `pub(crate)`, `pub(super)`, `pub(in path)`.
    CratePublic,
    Public,
}

/// One directory, file or construct of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Construct {
    pub key: ConstructKey,
    /// `None` only for the project root.
    pub parent: Option<ConstructKey>,
    pub variant: ScopeVariant,
    pub kind: ConstructKind,
    pub hue: Option<Hue>,
    pub name: String,
    pub access: Access,
    /// Bytes of the file the construct covers, from its first doc comment or
    /// attribute to its last character. Empty for directories.
    pub byte_range: Range<usize>,
    /// The lines of `byte_range`, 0-based and inclusive.
    pub lines: LineSpan,
    /// The line of the declaration itself, after its doc comments and
    /// attributes.
    pub decl_line: usize,
    /// Bytes of the name inside the file.
    pub name_range: Option<Range<usize>>,
    /// Direct children, in source order.
    pub children: Vec<ConstructKey>,
    /// The condition the construct is compiled under, when it has one: the
    /// text of its `#[cfg(...)]` attribute, as `cfg(test)`. The reference map
    /// groups such items ("gated"); here the condition is a fact of the
    /// construct that its card shows.
    pub gate: Option<String>,
}
