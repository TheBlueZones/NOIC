//! Shared Java & MyBatis XML AST analyzer backed by OpenIDEA's bundled `tree-sitter-java`
//! and `tree-sitter-xml` grammars via `ide_language::Syntax`.

use super::types::*;
use ide_core::LanguageId;
use ide_language::Syntax;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use tree_sitter::Node;

static SYNTAX: OnceLock<Syntax> = OnceLock::new();

pub fn shared_syntax() -> &'static Syntax {
    SYNTAX.get_or_init(Syntax::new)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedAnnotation {
    pub name: String,
    pub raw: String,
    pub values: BTreeMap<String, String>,
    pub default_value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedParam {
    pub name: String,
    pub raw_type: String,
    pub simple_type: String,
    pub annotations: Vec<ParsedAnnotation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCallSite {
    pub receiver: Option<String>,
    pub method_name: String,
    pub arg_count: usize,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedField {
    pub name: String,
    pub raw_type: String,
    pub simple_type: String,
    pub annotations: Vec<ParsedAnnotation>,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedJavaMethod {
    pub package_name: String,
    pub class_fqn: String,
    pub class_simple_name: String,
    pub method_name: String,
    pub is_constructor: bool,
    pub full_signature: String,
    pub display_name: String,
    pub return_type: String,
    pub params: Vec<ParsedParam>,
    pub annotations: Vec<ParsedAnnotation>,
    pub start_line: u32,
    pub end_line: u32,
    pub body_text: String,
    pub local_var_types: HashMap<String, String>,
    pub calls: Vec<ParsedCallSite>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedJavaType {
    pub package_name: String,
    pub simple_name: String,
    pub fqn: String,
    pub kind: String,
    pub extends_types: Vec<String>,
    pub implements_types: Vec<String>,
    pub annotations: Vec<ParsedAnnotation>,
    pub fields: Vec<ParsedField>,
    pub methods: Vec<ParsedJavaMethod>,
    pub start_line: u32,
    pub end_line: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedJavaFile {
    pub package_name: String,
    pub imports: HashMap<String, String>,
    pub wildcard_imports: Vec<String>,
    pub types: Vec<ParsedJavaType>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedXmlStatement {
    pub namespace: String,
    pub id: String,
    pub tag: String,
    pub is_write: bool,
    pub full_signature: String,
    pub start_line: u32,
    pub end_line: u32,
    pub sql_preview: String,
}

fn node_text<'a>(node: Node, src: &'a str) -> &'a str {
    src.get(node.byte_range()).unwrap_or_default()
}

pub fn simplify_type_name(raw: &str) -> String {
    let cleaned = raw.trim();
    let without_varargs = cleaned.trim_end_matches("...").trim();
    let without_array = without_varargs.trim_end_matches("[]").trim();
    let base = without_array.split('<').next().unwrap_or(without_array).trim();
    let simple = base.rsplit('.').next().unwrap_or(base).trim();
    let suffix = if cleaned.ends_with("...") {
        "..."
    } else if cleaned.ends_with("[]") {
        "[]"
    } else {
        ""
    };
    format!("{simple}{suffix}")
}

fn normalize_param_type(raw: &str) -> String {
    let compact: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = compact.split('<').next().unwrap_or(&compact).trim();
    let suffix = if compact.ends_with("...") {
        "..."
    } else if compact.ends_with("[]") {
        "[]"
    } else {
        ""
    };
    let clean = base.trim_end_matches("...").trim_end_matches("[]").trim();
    let simple = clean.rsplit('.').next().unwrap_or(clean);
    format!("{simple}{suffix}")
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        t[1..t.len() - 1].to_owned()
    } else {
        t.to_owned()
    }
}

fn parse_annotations_from_modifiers(node: Node, src: &str) -> Vec<ParsedAnnotation> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() != "modifiers" {
            continue;
        }
        let mut mc = child.walk();
        for m in child.named_children(&mut mc) {
            if !matches!(m.kind(), "annotation" | "marker_annotation") {
                continue;
            }
            let raw = node_text(m, src).to_owned();
            let name = m
                .child_by_field_name("name")
                .map(|n| node_text(n, src).rsplit('.').next().unwrap_or("").to_owned())
                .unwrap_or_default();
            let mut values = BTreeMap::new();
            let mut default_value = None;
            if let Some(args) = m.child_by_field_name("arguments") {
                let mut ac = args.walk();
                for arg in args.named_children(&mut ac) {
                    if arg.kind() == "element_value_pair" {
                        let k = arg
                            .child_by_field_name("key")
                            .map(|n| node_text(n, src).trim().to_owned())
                            .unwrap_or_default();
                        let v = arg
                            .child_by_field_name("value")
                            .map(|n| extract_annotation_literal(n, src))
                            .unwrap_or_default();
                        if !k.is_empty() {
                            values.insert(k, v);
                        }
                    } else if default_value.is_none() {
                        default_value = Some(extract_annotation_literal(arg, src));
                    }
                }
            }
            if !name.is_empty() {
                out.push(ParsedAnnotation { name, raw, values, default_value });
            }
        }
    }
    out
}

fn extract_annotation_literal(node: Node, src: &str) -> String {
    if node.kind() == "element_value_array_initializer" {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            return unquote(node_text(child, src));
        }
    }
    unquote(node_text(node, src))
}

fn collect_type_names_list(node: Node, src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "type_list" | "superclass" | "super_interfaces" | "extends_interfaces" => {
                out.extend(collect_type_names_list(child, src));
            }
            "type_identifier" | "scoped_type_identifier" | "generic_type" => {
                let text = node_text(child, src);
                let simple = simplify_type_name(text);
                if !simple.is_empty() {
                    out.push(simple);
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_formal_params(node: Node, src: &str) -> Vec<ParsedParam> {
    let mut params = Vec::new();
    let Some(param_list) = node.child_by_field_name("parameters") else {
        return params;
    };
    let mut cursor = param_list.walk();
    for child in param_list.named_children(&mut cursor) {
        if !matches!(child.kind(), "formal_parameter" | "spread_parameter") {
            continue;
        }
        let annotations = parse_annotations_from_modifiers(child, src);
        let raw_type = child
            .child_by_field_name("type")
            .map(|n| node_text(n, src).trim().to_owned())
            .or_else(|| {
                let mut pc = child.walk();
                child
                    .named_children(&mut pc)
                    .find(|c| {
                        matches!(
                            c.kind(),
                            "type_identifier"
                                | "generic_type"
                                | "scoped_type_identifier"
                                | "integral_type"
                                | "floating_point_type"
                                | "boolean_type"
                                | "array_type"
                        )
                    })
                    .map(|n| node_text(n, src).trim().to_owned())
            })
            .unwrap_or_else(|| "Object".into());
        let raw_type = if child.kind() == "spread_parameter" && !raw_type.ends_with("...") {
            format!("{raw_type}...")
        } else {
            raw_type
        };
        let name = child
            .child_by_field_name("name")
            .map(|n| node_text(n, src).trim().to_owned())
            .or_else(|| {
                let mut pc = child.walk();
                child
                    .named_children(&mut pc)
                    .find(|c| c.kind() == "variable_declarator")
                    .and_then(|v| v.child_by_field_name("name"))
                    .map(|n| node_text(n, src).trim().to_owned())
            })
            .unwrap_or_else(|| format!("arg{}", params.len()));
        let simple_type = normalize_param_type(&raw_type);
        params.push(ParsedParam { name, raw_type, simple_type, annotations });
    }
    params
}

fn walk_method_body(
    node: Node,
    src: &str,
    local_var_types: &mut HashMap<String, String>,
    calls: &mut Vec<ParsedCallSite>,
) {
    match node.kind() {
        "local_variable_declaration" => {
            if let Some(ty) = node.child_by_field_name("type") {
                let ty_simple = simplify_type_name(node_text(ty, src));
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    if child.kind() == "variable_declarator"
                        && let Some(name_node) = child.child_by_field_name("name")
                    {
                        let var_name = node_text(name_node, src).trim().to_owned();
                        if !var_name.is_empty() && !ty_simple.is_empty() && ty_simple != "var" {
                            local_var_types.insert(var_name, ty_simple.clone());
                        }
                    }
                }
            }
        }
        "method_invocation" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let method_name = node_text(name_node, src).trim().to_owned();
                let receiver = node
                    .child_by_field_name("object")
                    .map(|o| node_text(o, src).trim().to_owned());
                let arg_count = node
                    .child_by_field_name("arguments")
                    .map(|args| {
                        let mut ac = args.walk();
                        args.named_children(&mut ac).count()
                    })
                    .unwrap_or(0);
                let line = node.start_position().row as u32 + 1;
                calls.push(ParsedCallSite { receiver, method_name, arg_count, line });
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        // Do not descend into anonymous inner classes as if they were direct locals of outer method,
        // but still record calls inside lambdas and blocks.
        if !matches!(child.kind(), "class_declaration" | "interface_declaration" | "enum_declaration") {
            walk_method_body(child, src, local_var_types, calls);
        }
    }
}

fn parse_type_node(
    node: Node,
    src: &str,
    package_name: &str,
    enclosing_prefix: Option<&str>,
    out: &mut Vec<ParsedJavaType>,
) {
    let kind = match node.kind() {
        "class_declaration" => "class",
        "interface_declaration" => "interface",
        "enum_declaration" => "enum",
        "record_declaration" => "record",
        _ => return,
    };
    let simple_name = node
        .child_by_field_name("name")
        .map(|n| node_text(n, src).trim().to_owned())
        .unwrap_or_default();
    if simple_name.is_empty() {
        return;
    }
    let fqn = match enclosing_prefix {
        Some(prefix) => format!("{prefix}.{simple_name}"),
        None if !package_name.is_empty() => format!("{package_name}.{simple_name}"),
        None => simple_name.clone(),
    };
    let annotations = parse_annotations_from_modifiers(node, src);
    let mut extends_types = Vec::new();
    let mut implements_types = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "superclass" | "extends_interfaces" => extends_types.extend(collect_type_names_list(child, src)),
            "super_interfaces" => implements_types.extend(collect_type_names_list(child, src)),
            _ => {}
        }
    }

    let mut fields = Vec::new();
    let mut methods = Vec::new();

    if let Some(body) = node.child_by_field_name("body") {
        let mut bc = body.walk();
        for member in body.named_children(&mut bc) {
            match member.kind() {
                "field_declaration" => {
                    let f_anns = parse_annotations_from_modifiers(member, src);
                    let raw_type = member
                        .child_by_field_name("type")
                        .map(|n| node_text(n, src).trim().to_owned())
                        .unwrap_or_default();
                    let simple_type = simplify_type_name(&raw_type);
                    let line = member.start_position().row as u32 + 1;
                    let mut fc = member.walk();
                    for item in member.named_children(&mut fc) {
                        if item.kind() == "variable_declarator"
                            && let Some(n) = item.child_by_field_name("name")
                        {
                            fields.push(ParsedField {
                                name: node_text(n, src).trim().to_owned(),
                                raw_type: raw_type.clone(),
                                simple_type: simple_type.clone(),
                                annotations: f_anns.clone(),
                                line,
                            });
                        }
                    }
                }
                "method_declaration" | "constructor_declaration" => {
                    let is_constructor = member.kind() == "constructor_declaration";
                    let method_name = member
                        .child_by_field_name("name")
                        .map(|n| node_text(n, src).trim().to_owned())
                        .unwrap_or_else(|| simple_name.clone());
                    let return_type = if is_constructor {
                        simple_name.clone()
                    } else {
                        member
                            .child_by_field_name("type")
                            .map(|n| node_text(n, src).trim().to_owned())
                            .unwrap_or_else(|| "void".into())
                    };
                    let params = parse_formal_params(member, src);
                    let param_sig: Vec<&str> = params.iter().map(|p| p.simple_type.as_str()).collect();
                    let full_signature = format!("{fqn}.{method_name}({})", param_sig.join(", "));
                    let display_name = format!("{simple_name}.{method_name}({})", param_sig.join(", "));
                    let m_anns = parse_annotations_from_modifiers(member, src);
                    let start_line = member.start_position().row as u32 + 1;
                    let end_line = member.end_position().row as u32 + 1;
                    let body_text = node_text(member, src).to_owned();
                    let mut local_var_types = HashMap::new();
                    let mut calls = Vec::new();
                    if let Some(mbody) = member.child_by_field_name("body") {
                        walk_method_body(mbody, src, &mut local_var_types, &mut calls);
                    }
                    methods.push(ParsedJavaMethod {
                        package_name: package_name.to_owned(),
                        class_fqn: fqn.clone(),
                        class_simple_name: simple_name.clone(),
                        method_name,
                        is_constructor,
                        full_signature,
                        display_name,
                        return_type,
                        params,
                        annotations: m_anns,
                        start_line,
                        end_line,
                        body_text,
                        local_var_types,
                        calls,
                    });
                }
                "class_declaration" | "interface_declaration" | "enum_declaration" | "record_declaration" => {
                    parse_type_node(member, src, package_name, Some(&fqn), out);
                }
                _ => {}
            }
        }
    }

    // For Java records, record header components also act as fields for DTO skeleton generation.
    if node.kind() == "record_declaration" {
        for p in parse_formal_params(node, src) {
            fields.push(ParsedField {
                name: p.name,
                raw_type: p.raw_type,
                simple_type: p.simple_type,
                annotations: p.annotations,
                line: node.start_position().row as u32 + 1,
            });
        }
    }

    out.push(ParsedJavaType {
        package_name: package_name.to_owned(),
        simple_name,
        fqn,
        kind: kind.to_owned(),
        extends_types,
        implements_types,
        annotations,
        fields,
        methods,
        start_line: node.start_position().row as u32 + 1,
        end_line: node.end_position().row as u32 + 1,
    });
}

/// Parses a Java source file into types, fields, methods (with distinct overload signatures), and call sites.
pub fn parse_java_source(source: &str) -> ParsedJavaFile {
    let syntax = shared_syntax();
    let lang = LanguageId::new("java");
    syntax
        .with_parsed(&lang, source, &|| false, |parsed| {
            let root = parsed.tree.root_node();
            let mut file = ParsedJavaFile::default();
            let mut cursor = root.walk();
            for child in root.named_children(&mut cursor) {
                match child.kind() {
                    "package_declaration" => {
                        let mut pc = child.walk();
                        if let Some(id) = child
                            .named_children(&mut pc)
                            .find(|c| matches!(c.kind(), "scoped_identifier" | "identifier"))
                        {
                            file.package_name = node_text(id, source).trim().to_owned();
                        }
                    }
                    "import_declaration" => {
                        let raw = node_text(child, source).trim();
                        let stripped = raw
                            .trim_start_matches("import")
                            .trim()
                            .trim_start_matches("static")
                            .trim()
                            .trim_end_matches(';')
                            .trim();
                        if let Some(pkg) = stripped.strip_suffix(".*") {
                            file.wildcard_imports.push(pkg.to_owned());
                        } else if let Some((_, simple)) = stripped.rsplit_once('.') {
                            file.imports.insert(simple.to_owned(), stripped.to_owned());
                        }
                    }
                    "class_declaration" | "interface_declaration" | "enum_declaration" | "record_declaration" => {
                        parse_type_node(child, source, &file.package_name, None, &mut file.types);
                    }
                    _ => {}
                }
            }
            file
        })
        .unwrap_or_default()
}

/// Parses a MyBatis XML mapper file (`<mapper namespace="...">` and `<select|insert|update|delete id="...">`).
pub fn parse_mybatis_xml(source: &str) -> Vec<ParsedXmlStatement> {
    if !source.contains("<mapper") {
        return Vec::new();
    }
    let syntax = shared_syntax();
    let lang = LanguageId::new("xml");
    syntax
        .with_parsed(&lang, source, &|| false, |parsed| {
            let mut out = Vec::new();
            collect_xml_mappers(parsed.tree.root_node(), source, None, &mut out);
            out
        })
        .unwrap_or_default()
}

fn xml_attr(tag_node: Node, src: &str, attr_name: &str) -> Option<String> {
    let mut cursor = tag_node.walk();
    for child in tag_node.named_children(&mut cursor) {
        if child.kind() == "Attribute" {
            let mut ac = child.walk();
            let mut key = None;
            let mut val = None;
            for part in child.named_children(&mut ac) {
                if part.kind() == "Name" {
                    key = Some(node_text(part, src));
                } else if part.kind() == "AttValue" {
                    val = Some(unquote(node_text(part, src)));
                }
            }
            if key == Some(attr_name) {
                return val;
            }
        }
    }
    None
}

fn collect_xml_mappers(node: Node, src: &str, current_ns: Option<&str>, out: &mut Vec<ParsedXmlStatement>) {
    if node.kind() == "element" {
        let mut cursor = node.walk();
        let start_tag = node
            .named_children(&mut cursor)
            .find(|c| matches!(c.kind(), "STag" | "EmptyElemTag"));
        if let Some(st) = start_tag {
            let mut sc = st.walk();
            let tag_name = st
                .named_children(&mut sc)
                .find(|c| c.kind() == "Name")
                .map(|n| node_text(n, src))
                .unwrap_or("");
            if tag_name == "mapper" {
                let ns = xml_attr(st, src, "namespace").unwrap_or_default();
                let mut cc = node.walk();
                for child in node.named_children(&mut cc) {
                    collect_xml_mappers(child, src, Some(&ns), out);
                }
                return;
            }
            if let Some(ns) = current_ns
                && matches!(tag_name, "select" | "insert" | "update" | "delete" | "sql")
                && let Some(id) = xml_attr(st, src, "id")
            {
                let start_line = node.start_position().row as u32 + 1;
                let end_line = node.end_position().row as u32 + 1;
                let full_sig = if ns.is_empty() { id.clone() } else { format!("{ns}.{id}") };
                let sql_preview: String = node_text(node, src)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .take(6)
                    .collect::<Vec<_>>()
                    .join(" ");
                out.push(ParsedXmlStatement {
                    namespace: ns.to_owned(),
                    id,
                    tag: tag_name.to_owned(),
                    is_write: matches!(tag_name, "insert" | "update" | "delete"),
                    full_signature: full_sig,
                    start_line,
                    end_line,
                    sql_preview,
                });
                return;
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_xml_mappers(child, src, current_ns, out);
    }
}

/// Returns the enclosing Java method signature or XML statement ID at `line_1based`.
pub fn enclosing_signature_at(path: &str, text: &str, line_1based: u32) -> Option<String> {
    if path.ends_with(".java") {
        let parsed = parse_java_source(text);
        let mut best: Option<&ParsedJavaMethod> = None;
        for ty in &parsed.types {
            for m in &ty.methods {
                if line_1based >= m.start_line && line_1based <= m.end_line {
                    let span = m.end_line.saturating_sub(m.start_line);
                    let replace = best.is_none_or(|b| span < b.end_line.saturating_sub(b.start_line));
                    if replace {
                        best = Some(m);
                    }
                }
            }
        }
        return best.map(|m| m.full_signature.clone());
    }
    if path.ends_with(".xml") {
        let stmts = parse_mybatis_xml(text);
        return stmts
            .into_iter()
            .find(|s| line_1based >= s.start_line && line_1based <= s.end_line)
            .map(|s| s.full_signature);
    }
    None
}

fn ranges_overlap(a_start: u32, a_end: u32, b_start: u32, b_end: u32) -> bool {
    a_start <= b_end && b_start <= a_end
}

/// Maps diff hunks onto enclosing Java methods (distinguishing overloads, merging multiple hunks per method),
/// MyBatis XML statements, and non-function blocks so 100% of diff hunks are covered.
pub fn map_hunks_to_changed_symbols(
    rel_path: &str,
    old_text: &str,
    new_text: &str,
    hunks: &[DiffHunkRange],
    file_status: DiffChangeStatus,
) -> Vec<ChangedFunctionSummary> {
    if hunks.is_empty() {
        return Vec::new();
    }

    if rel_path.ends_with(".java") {
        let new_parsed = if file_status == DiffChangeStatus::Deleted {
            ParsedJavaFile::default()
        } else {
            parse_java_source(new_text)
        };
        let old_parsed = if matches!(file_status, DiffChangeStatus::Added | DiffChangeStatus::Untracked) {
            ParsedJavaFile::default()
        } else {
            parse_java_source(old_text)
        };

        let new_methods: Vec<&ParsedJavaMethod> = new_parsed.types.iter().flat_map(|t| t.methods.iter()).collect();
        let old_methods: Vec<&ParsedJavaMethod> = old_parsed.types.iter().flat_map(|t| t.methods.iter()).collect();
        let old_by_sig: HashMap<&str, &ParsedJavaMethod> =
            old_methods.iter().map(|m| (m.full_signature.as_str(), *m)).collect();
        let new_by_sig: HashMap<&str, &ParsedJavaMethod> =
            new_methods.iter().map(|m| (m.full_signature.as_str(), *m)).collect();

        // Accumulate merged hunks per unique full_signature (order preserved by first appearance).
        let mut by_sig: BTreeMap<String, ChangedFunctionSummary> = BTreeMap::new();
        let mut non_func_hunks: Vec<&DiffHunkRange> = Vec::new();

        for hunk in hunks {
            let new_lo = hunk.new_start.max(1);
            let new_hi = if hunk.new_lines > 0 { hunk.new_start + hunk.new_lines - 1 } else { new_lo };
            let old_lo = hunk.old_start.max(1);
            let old_hi = if hunk.old_lines > 0 { hunk.old_start + hunk.old_lines - 1 } else { old_lo };

            let mut matched_any = false;
            if file_status != DiffChangeStatus::Deleted {
                for m in &new_methods {
                    let hit = if hunk.new_lines > 0 {
                        ranges_overlap(m.start_line, m.end_line, new_lo, new_hi)
                    } else {
                        new_lo >= m.start_line && new_lo <= m.end_line
                    };
                    if hit {
                        matched_any = true;
                        let old_m = old_by_sig.get(m.full_signature.as_str()).copied();
                        let entry = by_sig.entry(m.full_signature.clone()).or_insert_with(|| ChangedFunctionSummary {
                            symbol_id: format!("{rel_path}::{}", m.full_signature),
                            display_name: m.display_name.clone(),
                            full_signature: m.full_signature.clone(),
                            kind: if m.is_constructor { "constructor".into() } else { "method".into() },
                            side: "right".into(),
                            new_start_line: Some(m.start_line),
                            new_end_line: Some(m.end_line),
                            old_start_line: old_m.map(|om| om.start_line),
                            old_end_line: old_m.map(|om| om.end_line),
                            hunk_count: 0,
                            added_lines: 0,
                            removed_lines: 0,
                        });
                        entry.hunk_count += 1;
                        entry.added_lines += hunk.new_lines;
                        entry.removed_lines += hunk.old_lines;
                    }
                }
            }

            // Check deleted methods that only exist in old_text.
            if hunk.old_lines > 0 {
                for om in &old_methods {
                    if new_by_sig.contains_key(om.full_signature.as_str()) {
                        continue;
                    }
                    if ranges_overlap(om.start_line, om.end_line, old_lo, old_hi) {
                        matched_any = true;
                        let entry = by_sig.entry(om.full_signature.clone()).or_insert_with(|| ChangedFunctionSummary {
                            symbol_id: format!("{rel_path}::{}", om.full_signature),
                            display_name: format!("{} (已删除)", om.display_name),
                            full_signature: om.full_signature.clone(),
                            kind: "deleted-method".into(),
                            side: "left".into(),
                            new_start_line: None,
                            new_end_line: None,
                            old_start_line: Some(om.start_line),
                            old_end_line: Some(om.end_line),
                            hunk_count: 0,
                            added_lines: 0,
                            removed_lines: 0,
                        });
                        entry.hunk_count += 1;
                        entry.added_lines += hunk.new_lines;
                        entry.removed_lines += hunk.old_lines;
                    }
                }
            }

            if !matched_any {
                non_func_hunks.push(hunk);
            }
        }

        let mut out: Vec<ChangedFunctionSummary> = by_sig.into_values().collect();
        out.sort_by_key(|s| s.new_start_line.or(s.old_start_line).unwrap_or(u32::MAX));

        if !non_func_hunks.is_empty() {
            let added: u32 = non_func_hunks.iter().map(|h| h.new_lines).sum();
            let removed: u32 = non_func_hunks.iter().map(|h| h.old_lines).sum();
            let first = non_func_hunks[0];
            let last = non_func_hunks[non_func_hunks.len() - 1];
            let side = if file_status == DiffChangeStatus::Deleted || (added == 0 && removed > 0) {
                "left"
            } else {
                "right"
            };
            let class_hint = new_parsed
                .types
                .first()
                .or_else(|| old_parsed.types.first())
                .map(|t| t.fqn.clone())
                .unwrap_or_else(|| rel_path.to_owned());
            out.push(ChangedFunctionSummary {
                symbol_id: format!("{rel_path}::<non-function>"),
                display_name: format!("{rel_path}（非函数声明/字段/导入变更）"),
                full_signature: format!("{class_hint}.<class-header-and-fields>"),
                kind: "non-function".into(),
                side: side.into(),
                new_start_line: (file_status != DiffChangeStatus::Deleted).then_some(first.new_start.max(1)),
                new_end_line: (file_status != DiffChangeStatus::Deleted)
                    .then_some((last.new_start + last.new_lines.saturating_sub(1)).max(1)),
                old_start_line: Some(first.old_start.max(1)),
                old_end_line: Some((last.old_start + last.old_lines.saturating_sub(1)).max(1)),
                hunk_count: non_func_hunks.len() as u32,
                added_lines: added,
                removed_lines: removed,
            });
        }
        return out;
    }

    if rel_path.ends_with(".xml") {
        let new_stmts = if file_status == DiffChangeStatus::Deleted {
            Vec::new()
        } else {
            parse_mybatis_xml(new_text)
        };
        let old_stmts = if matches!(file_status, DiffChangeStatus::Added | DiffChangeStatus::Untracked) {
            Vec::new()
        } else {
            parse_mybatis_xml(old_text)
        };
        if !new_stmts.is_empty() || !old_stmts.is_empty() {
            let old_by_sig: HashMap<&str, &ParsedXmlStatement> =
                old_stmts.iter().map(|s| (s.full_signature.as_str(), s)).collect();
            let mut by_sig: BTreeMap<String, ChangedFunctionSummary> = BTreeMap::new();
            let mut leftover = Vec::new();
            for hunk in hunks {
                let new_lo = hunk.new_start.max(1);
                let new_hi = if hunk.new_lines > 0 { hunk.new_start + hunk.new_lines - 1 } else { new_lo };
                let old_lo = hunk.old_start.max(1);
                let old_hi = if hunk.old_lines > 0 { hunk.old_start + hunk.old_lines - 1 } else { old_lo };
                let mut matched = false;
                for s in &new_stmts {
                    if ranges_overlap(s.start_line, s.end_line, new_lo, new_hi) {
                        matched = true;
                        let om = old_by_sig.get(s.full_signature.as_str()).copied();
                        let entry = by_sig.entry(s.full_signature.clone()).or_insert_with(|| ChangedFunctionSummary {
                            symbol_id: format!("{rel_path}::{}", s.full_signature),
                            display_name: format!("SQL <{}> {}", s.tag, s.id),
                            full_signature: s.full_signature.clone(),
                            kind: if s.is_write { "mybatis-write".into() } else { "mybatis-select".into() },
                            side: "right".into(),
                            new_start_line: Some(s.start_line),
                            new_end_line: Some(s.end_line),
                            old_start_line: om.map(|o| o.start_line),
                            old_end_line: om.map(|o| o.end_line),
                            hunk_count: 0,
                            added_lines: 0,
                            removed_lines: 0,
                        });
                        entry.hunk_count += 1;
                        entry.added_lines += hunk.new_lines;
                        entry.removed_lines += hunk.old_lines;
                    }
                }
                if !matched && hunk.old_lines > 0 {
                    for s in &old_stmts {
                        if ranges_overlap(s.start_line, s.end_line, old_lo, old_hi) {
                            matched = true;
                            let entry =
                                by_sig.entry(s.full_signature.clone()).or_insert_with(|| ChangedFunctionSummary {
                                    symbol_id: format!("{rel_path}::{}", s.full_signature),
                                    display_name: format!("SQL <{}> {} (已删除)", s.tag, s.id),
                                    full_signature: s.full_signature.clone(),
                                    kind: if s.is_write { "mybatis-write".into() } else { "mybatis-select".into() },
                                    side: "left".into(),
                                    new_start_line: None,
                                    new_end_line: None,
                                    old_start_line: Some(s.start_line),
                                    old_end_line: Some(s.end_line),
                                    hunk_count: 0,
                                    added_lines: 0,
                                    removed_lines: 0,
                                });
                            entry.hunk_count += 1;
                            entry.added_lines += hunk.new_lines;
                            entry.removed_lines += hunk.old_lines;
                        }
                    }
                }
                if !matched {
                    leftover.push(hunk);
                }
            }
            let mut out: Vec<ChangedFunctionSummary> = by_sig.into_values().collect();
            if !leftover.is_empty() {
                let first = leftover[0];
                let last = leftover[leftover.len() - 1];
                out.push(ChangedFunctionSummary {
                    symbol_id: format!("{rel_path}::<xml-other>"),
                    display_name: format!("{rel_path}（XML 其余变更）"),
                    full_signature: format!("{rel_path}::<xml-other>"),
                    kind: "non-function".into(),
                    side: if file_status == DiffChangeStatus::Deleted { "left".into() } else { "right".into() },
                    new_start_line: (file_status != DiffChangeStatus::Deleted).then_some(first.new_start.max(1)),
                    new_end_line: (file_status != DiffChangeStatus::Deleted)
                        .then_some((last.new_start + last.new_lines.saturating_sub(1)).max(1)),
                    old_start_line: Some(first.old_start.max(1)),
                    old_end_line: Some((last.old_start + last.old_lines.saturating_sub(1)).max(1)),
                    hunk_count: leftover.len() as u32,
                    added_lines: leftover.iter().map(|h| h.new_lines).sum(),
                    removed_lines: leftover.iter().map(|h| h.old_lines).sum(),
                });
            }
            return out;
        }
    }

    // Fallback for all non-Java / non-MyBatis files (config, build, SQL, Markdown, etc.).
    let first = &hunks[0];
    let last = &hunks[hunks.len() - 1];
    let added: u32 = hunks.iter().map(|h| h.new_lines).sum();
    let removed: u32 = hunks.iter().map(|h| h.old_lines).sum();
    let side = if file_status == DiffChangeStatus::Deleted || (added == 0 && removed > 0) {
        "left"
    } else {
        "right"
    };
    vec![ChangedFunctionSummary {
        symbol_id: format!("{rel_path}::<file>"),
        display_name: format!("{rel_path}（非函数/配置变更）"),
        full_signature: format!("{rel_path}::<file>"),
        kind: "non-function".into(),
        side: side.into(),
        new_start_line: (file_status != DiffChangeStatus::Deleted).then_some(first.new_start.max(1)),
        new_end_line: (file_status != DiffChangeStatus::Deleted)
            .then_some((last.new_start + last.new_lines.saturating_sub(1)).max(1)),
        old_start_line: Some(first.old_start.max(1)),
        old_end_line: Some((last.old_start + last.old_lines.saturating_sub(1)).max(1)),
        hunk_count: hunks.len() as u32,
        added_lines: added,
        removed_lines: removed,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_java_overloads_and_merges_multiple_hunks_in_same_method() {
        let old_java = r#"package demo.order;
public class OrderService {
    public void submit(Long id) {
        int a = 1;
        int b = 2;
        int c = 3;
        int d = 4;
        int e = a + b + c + d;
    }
    public void submit(Long id, String note) {
        System.out.println(id);
    }
}
"#;
        let new_java = r#"package demo.order;
public class OrderService {
    private static final int LIMIT = 10;
    public void submit(Long id) {
        int a = 10;
        int b = 2;
        int c = 3;
        int d = 4;
        int e = a + b + c + d + LIMIT;
    }
    public void submit(Long id, String note) {
        System.out.println(id + ":" + note);
    }
}
"#;
        let hunks: Vec<DiffHunkRange> = ide_vcs::diff_hunks(old_java, new_java)
            .into_iter()
            .map(|h| DiffHunkRange {
                kind: format!("{:?}", h.kind).to_ascii_lowercase(),
                old_start: h.old_start + 1,
                old_lines: h.old_lines,
                new_start: h.start + 1,
                new_lines: h.lines,
            })
            .collect();
        let syms = map_hunks_to_changed_symbols("OrderService.java", old_java, new_java, &hunks, DiffChangeStatus::Modified);
        let sigs: Vec<&str> = syms.iter().map(|s| s.full_signature.as_str()).collect();
        assert!(sigs.contains(&"demo.order.OrderService.submit(Long)"), "missing overload 1: {sigs:?}");
        assert!(sigs.contains(&"demo.order.OrderService.submit(Long, String)"), "missing overload 2: {sigs:?}");
        assert!(sigs.contains(&"demo.order.OrderService.<class-header-and-fields>"), "missing non-function: {sigs:?}");
        let m1 = syms.iter().find(|s| s.full_signature == "demo.order.OrderService.submit(Long)").unwrap();
        assert_eq!(m1.hunk_count, 2, "two hunks inside submit(Long) must merge into 1 entry");
    }

    #[test]
    fn parses_mybatis_xml_statements() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?>
<mapper namespace="demo.dao.OrderMapper">
  <select id="findById" resultType="demo.model.Order">
    SELECT * FROM t_order WHERE id = #{id}
  </select>
  <update id="updateStatus">
    UPDATE t_order SET status = #{status} WHERE id = #{id}
  </update>
</mapper>
"#;
        let stmts = parse_mybatis_xml(xml);
        assert_eq!(stmts.len(), 2);
        assert_eq!(stmts[0].full_signature, "demo.dao.OrderMapper.findById");
        assert!(!stmts[0].is_write);
        assert_eq!(stmts[1].full_signature, "demo.dao.OrderMapper.updateStatus");
        assert!(stmts[1].is_write);
    }
}
