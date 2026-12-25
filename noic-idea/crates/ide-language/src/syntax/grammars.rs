//! The table of bundled tree-sitter grammars and their per-language tuning.

use tree_sitter_language::LanguageFn;

/// Static description of one bundled grammar.
pub(crate) struct Spec {
    /// Grammar name, as referenced by `tree-sitter = "<name>"` in `languages/*.toml`.
    pub name: &'static str,
    pub language: LanguageFn,
    /// `queries/<name>/outline.scm`; see `queries/README.md` for the capture vocabulary.
    pub outline: &'static str,
    /// The grammar's `highlights.scm`, for languages without a CodeMirror mode.
    pub highlights: Option<Highlights>,
    /// Node kinds folded when they span several lines (in addition to every
    /// bracket-delimited node, which is folded generically).
    pub fold_nodes: &'static [&'static str],
    /// Indentation bodies (Python `block`, ...) folded from their parent's first line.
    pub fold_bodies: &'static [&'static str],
    /// Import-like statements; consecutive runs fold as [`crate::FoldKind::Imports`].
    pub imports: &'static [&'static str],
    /// Function names that are constructors when declared inside a type.
    pub constructors: &'static [&'static str],
}

/// A highlights query and how its patterns rank against each other.
pub(crate) struct Highlights {
    pub query: &'static str,
    /// For the same node, the first matching pattern wins (tree-sitter CLI /
    /// GitHub queries) instead of the last one (nvim / Zed queries).
    pub first_wins: bool,
}

/// Our own `queries/<name>/highlights.scm`, for grammars that ship none.
macro_rules! highlights {
    ($name:literal) => {
        include_str!(concat!("../../queries/", $name, "/highlights.scm"))
    };
}

macro_rules! outline {
    ($name:literal) => {
        include_str!(concat!("../../queries/", $name, "/outline.scm"))
    };
}

const NONE: &[&str] = &[];

pub(crate) static SPECS: &[Spec] = &[
    Spec {
        name: "java",
        language: tree_sitter_java::LANGUAGE,
        outline: outline!("java"),
        highlights: None,
        fold_nodes: &["text_block"],
        fold_bodies: NONE,
        imports: &["import_declaration"],
        constructors: NONE,
    },
    Spec {
        name: "kotlin",
        language: tree_sitter_kotlin_ng::LANGUAGE,
        outline: outline!("kotlin"),
        highlights: Some(Highlights { query: highlights!("kotlin"), first_wins: false }),
        fold_nodes: &["string_literal"],
        fold_bodies: NONE,
        imports: &["import"],
        constructors: NONE,
    },
    Spec {
        name: "bash",
        language: tree_sitter_bash::LANGUAGE,
        outline: outline!("bash"),
        highlights: Some(Highlights { query: highlights!("bash"), first_wins: false }),
        fold_nodes: &["do_group", "if_statement", "case_statement", "heredoc_body"],
        fold_bodies: NONE,
        imports: NONE,
        constructors: NONE,
    },
    Spec {
        name: "html",
        language: tree_sitter_html::LANGUAGE,
        outline: outline!("html"),
        highlights: None,
        fold_nodes: &["element", "script_element", "style_element"],
        fold_bodies: NONE,
        imports: NONE,
        constructors: NONE,
    },
    Spec {
        name: "xml",
        language: tree_sitter_xml::LANGUAGE_XML,
        outline: outline!("xml"),
        highlights: None,
        fold_nodes: &["element", "CDSect"],
        fold_bodies: NONE,
        imports: NONE,
        constructors: NONE,
    },
    Spec {
        name: "json",
        language: tree_sitter_json::LANGUAGE,
        outline: outline!("json"),
        highlights: None,
        fold_nodes: NONE,
        fold_bodies: NONE,
        imports: NONE,
        constructors: NONE,
    },
    Spec {
        name: "yaml",
        language: tree_sitter_yaml::LANGUAGE,
        outline: outline!("yaml"),
        highlights: None,
        fold_nodes: &["block_mapping_pair", "block_sequence_item", "block_scalar"],
        fold_bodies: NONE,
        imports: NONE,
        constructors: NONE,
    },
    Spec {
        name: "toml",
        language: tree_sitter_toml_ng::LANGUAGE,
        outline: outline!("toml"),
        highlights: None,
        fold_nodes: &["table", "table_array_element", "string"],
        fold_bodies: NONE,
        imports: NONE,
        constructors: NONE,
    },
    Spec {
        name: "markdown",
        language: tree_sitter_md::LANGUAGE,
        outline: outline!("markdown"),
        highlights: None,
        fold_nodes: &["section", "fenced_code_block", "list", "block_quote", "html_block"],
        fold_bodies: NONE,
        imports: NONE,
        constructors: NONE,
    },
];
