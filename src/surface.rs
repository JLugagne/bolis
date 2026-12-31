use std::collections::{BTreeMap, HashSet};

use tree_sitter::{Node, Parser};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Go,
    TypeScript,
    Tsx,
    JavaScript,
    Rust,
    Zig,
}

impl Lang {
    pub fn from_path(path: &str) -> Option<Self> {
        let ext = path.rsplit('.').next()?.to_ascii_lowercase();
        match ext.as_str() {
            "go" => Some(Lang::Go),
            "ts" | "mts" | "cts" => Some(Lang::TypeScript),
            "tsx" => Some(Lang::Tsx),
            "js" | "jsx" | "mjs" | "cjs" => Some(Lang::JavaScript),
            "rs" => Some(Lang::Rust),
            "zig" => Some(Lang::Zig),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::Go => "go",
            Lang::TypeScript => "typescript",
            Lang::Tsx => "tsx",
            Lang::JavaScript => "javascript",
            Lang::Rust => "rust",
            Lang::Zig => "zig",
        }
    }

    fn language(self) -> tree_sitter::Language {
        match self {
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Zig => tree_sitter_zig::LANGUAGE.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayLine {
    pub text: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
struct SurfaceEntry {
    canonical: String,
    display: Vec<DisplayLine>,
}

impl SurfaceEntry {
    fn single(node: Node, text: String) -> Self {
        let line = node.start_position().row + 1;
        Self {
            canonical: text.clone(),
            display: vec![DisplayLine { text, line }],
        }
    }

    fn retext(&self, text: String) -> Self {
        let line = self.display.first().map(|line| line.line).unwrap_or(1);
        Self {
            canonical: text.clone(),
            display: vec![DisplayLine { text, line }],
        }
    }
}

#[derive(Debug, Clone)]
pub struct SurfaceResult {
    pub lines: Vec<String>,
    pub display: Vec<DisplayLine>,
    pub parse_error: bool,
}

pub fn extract_surface(source: &str, lang: Lang) -> SurfaceResult {
    let language = lang.language();
    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return SurfaceResult {
            lines: Vec::new(),
            display: Vec::new(),
            parse_error: true,
        };
    }
    let Some(tree) = parser.parse(source.as_bytes(), None) else {
        return SurfaceResult {
            lines: Vec::new(),
            display: Vec::new(),
            parse_error: true,
        };
    };
    if tree.root_node().has_error() {
        return SurfaceResult {
            lines: Vec::new(),
            display: Vec::new(),
            parse_error: true,
        };
    }
    let ctx = Ctx {
        source: source.as_bytes(),
    };
    let root = tree.root_node();
    let entries = match lang {
        Lang::Go => extract_go(root, &ctx),
        Lang::TypeScript | Lang::Tsx | Lang::JavaScript => extract_ts(root, &ctx),
        Lang::Rust => extract_rust(root, &ctx),
        Lang::Zig => extract_zig(root, &ctx),
    };
    let mut lines = Vec::new();
    let mut display = Vec::new();
    for entry in entries {
        if entry.canonical.trim().is_empty() {
            continue;
        }
        lines.push(entry.canonical);
        display.extend(entry.display);
    }
    SurfaceResult {
        lines,
        display,
        parse_error: false,
    }
}

struct Ctx<'a> {
    source: &'a [u8],
}

fn text(node: Node, ctx: &Ctx) -> String {
    node.utf8_text(ctx.source)
        .unwrap_or("")
        .replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
}

fn trim_text(node: Node, ctx: &Ctx) -> String {
    text(node, ctx).trim().to_string()
}

fn is_comment_kind(kind: &str) -> bool {
    kind.contains("comment")
        || matches!(
            kind,
            "html_comment" | "hash_bang_line" | "shebang" | "doc_comment"
        )
}

fn is_atomic_kind(kind: &str) -> bool {
    matches!(
        kind,
        "string"
            | "string_literal"
            | "raw_string_literal"
            | "interpreted_string_literal"
            | "char_literal"
            | "rune_literal"
            | "template_string"
            | "multiline_string"
            | "character"
            | "regex"
            | "float"
            | "integer"
            | "number"
            | "int_literal"
            | "float_literal"
            | "imaginary_literal"
            | "boolean"
            | "lifetime"
            | "escape_sequence"
    )
}

fn is_identifier_like(piece: &str) -> bool {
    piece
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '#')
}

fn needs_space(prev_prev: &str, prev: &str, next: &str) -> bool {
    if prev.is_empty() || next.is_empty() {
        return false;
    }
    if matches!(
        next,
        "," | ";" | ")" | "]" | ">" | ":" | "?" | "." | "::" | "!"
    ) {
        return false;
    }
    if matches!(next, "from" | "as") && matches!(prev, "*" | "&") {
        return true;
    }
    if matches!(
        prev,
        "(" | "[" | "." | "::" | "@" | "~" | "!" | "&" | "*" | "..." | "#"
    ) {
        return false;
    }
    if prev == "]" {
        return !(prev_prev == "["
            || prev_prev.chars().all(|c| c.is_ascii_digit())
            || matches!(next, "(" | "[" | ")" | "," | "." | "::"));
    }
    if prev == ">" {
        return !matches!(next, "(" | "[" | ")" | "," | "." | "::" | ">");
    }
    if matches!(prev, "<") || matches!(next, "<") {
        return false;
    }
    if next == "(" {
        if prev == "func" {
            return true;
        }
        if prev == ")" {
            return true;
        }
        return !(is_identifier_like(prev) || matches!(prev, "]" | ">" | "?"));
    }
    if next == "[" {
        return !(is_identifier_like(prev) || matches!(prev, ")" | "]"));
    }
    if prev == "{" {
        return true;
    }
    if next == "}" {
        return prev != "{";
    }
    if prev == "," || prev == ";" {
        return true;
    }
    true
}

fn join_tokens(pieces: &[String]) -> String {
    let cleaned: Vec<String> = pieces
        .iter()
        .map(|piece| piece.trim().to_string())
        .filter(|piece| !piece.is_empty())
        .collect();

    let mut result: Vec<String> = Vec::with_capacity(cleaned.len());
    let mut i = 0;
    while i < cleaned.len() {
        if cleaned[i] == ","
            && cleaned
                .get(i + 1)
                .is_some_and(|next| matches!(next.as_str(), ")" | "]" | "}" | ">" | ";"))
        {
            i += 1;
            continue;
        }
        result.push(cleaned[i].clone());
        i += 1;
    }

    let mut out = String::new();
    let mut prev_prev = String::new();
    let mut prev = String::new();
    for piece in result {
        if out.is_empty() {
            out.push_str(&piece);
        } else if needs_space(&prev_prev, &prev, &piece) {
            out.push(' ');
            out.push_str(&piece);
        } else {
            out.push_str(&piece);
        }
        prev_prev = prev;
        prev = piece;
    }
    out.trim().to_string()
}

fn collect_tokens(node: Node, ctx: &Ctx, out: &mut Vec<String>) {
    let kind = node.kind();
    if is_comment_kind(kind) {
        return;
    }
    if is_atomic_kind(kind) || node.child_count() == 0 {
        let value = text(node, ctx);
        if !value.trim().is_empty() {
            out.push(value);
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_tokens(child, ctx, out);
    }
}

fn collect_filtered(
    node: Node,
    ctx: &Ctx,
    skip_kinds: &[&str],
    skip_fields: &[&str],
    out: &mut Vec<String>,
) {
    let kind = node.kind();
    if is_comment_kind(kind) || skip_kinds.contains(&kind) {
        return;
    }
    if is_atomic_kind(kind) || node.child_count() == 0 {
        let value = text(node, ctx);
        if !value.trim().is_empty() {
            out.push(value);
        }
        return;
    }
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if let Some(field) = node.field_name_for_child(idx as u32)
            && skip_fields.contains(&field)
        {
            continue;
        }
        collect_filtered(child, ctx, skip_kinds, skip_fields, out);
    }
}

fn render_filtered(node: Node, ctx: &Ctx, skip_kinds: &[&str], skip_fields: &[&str]) -> String {
    let mut pieces = Vec::new();
    collect_filtered(node, ctx, skip_kinds, skip_fields, &mut pieces);
    join_tokens(&pieces)
}

fn render_token_range(
    node: Node,
    ctx: &Ctx,
    until_field: Option<&str>,
    until_token: Option<&str>,
) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        if let Some(field) = node.field_name_for_child(idx as u32)
            && until_field == Some(field)
        {
            break;
        }
        if until_token.is_some_and(|token| child.kind() == token) {
            break;
        }
        collect_tokens(child, ctx, &mut pieces);
    }
    pieces
}

fn has_direct_token(node: Node, token: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|child| child.kind() == token)
}

fn finalize_line(line: String) -> String {
    let mut trimmed = line.trim().to_string();
    while trimmed.ends_with(';') {
        trimmed.pop();
        trimmed = trimmed.trim_end().to_string();
    }
    trimmed
}

fn first_char_uppercase(node: Node, ctx: &Ctx) -> bool {
    trim_text(node, ctx)
        .chars()
        .next()
        .is_some_and(char::is_uppercase)
}

// ---------------------------------------------------------------------------
// Go
// ---------------------------------------------------------------------------

fn extract_go(root: Node, ctx: &Ctx) -> Vec<SurfaceEntry> {
    let mut lines = Vec::new();
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        match child.kind() {
            "package_clause" => {
                let line = render_filtered(child, ctx, &[], &[]);
                if !line.is_empty() {
                    lines.push(SurfaceEntry::single(child, finalize_line(line)));
                }
            }
            "const_declaration" | "var_declaration" => {
                extract_go_value_decl(child, ctx, &mut lines);
            }
            "type_declaration" => {
                let mut inner = child.walk();
                for spec in child.named_children(&mut inner) {
                    match spec.kind() {
                        "type_spec" | "type_alias" => {
                            let Some(name) = spec.child_by_field_name("name") else {
                                continue;
                            };
                            if !first_char_uppercase(name, ctx) {
                                continue;
                            }
                            let rendered = render_go_type_spec(spec, ctx);
                            lines.push(SurfaceEntry::single(
                                spec,
                                finalize_line(format!("type {rendered}")),
                            ));
                        }
                        _ => {}
                    }
                }
            }
            "function_declaration" => {
                let Some(name) = child.child_by_field_name("name") else {
                    continue;
                };
                if !first_char_uppercase(name, ctx) {
                    continue;
                }
                let line = render_filtered(child, ctx, &["block"], &["body"]);
                lines.push(SurfaceEntry::single(child, finalize_line(line)));
            }
            "method_declaration" => {
                let Some(name) = child.child_by_field_name("name") else {
                    continue;
                };
                if !first_char_uppercase(name, ctx) {
                    continue;
                }
                let line = render_filtered(child, ctx, &["block"], &["body"]);
                lines.push(SurfaceEntry::single(child, finalize_line(line)));
            }
            _ => {}
        }
    }
    lines
}

fn extract_go_value_decl(node: Node, ctx: &Ctx, lines: &mut Vec<SurfaceEntry>) {
    let keyword = if node.kind() == "const_declaration" {
        "const"
    } else {
        "var"
    };
    let mut cursor = node.walk();
    let mut specs = Vec::new();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "const_spec" | "var_spec" => specs.push(child),
            "var_spec_list" | "const_spec_list" => {
                let mut inner = child.walk();
                for spec in child.named_children(&mut inner) {
                    if spec.kind() == "const_spec" || spec.kind() == "var_spec" {
                        specs.push(spec);
                    }
                }
            }
            _ => {}
        }
    }
    for spec in specs {
        let type_text = spec
            .child_by_field_name("type")
            .map(|type_node| render_filtered(type_node, ctx, &[], &[]));
        let mut names = Vec::new();
        let mut inner = spec.walk();
        for child in spec.named_children(&mut inner) {
            if child.kind() == "identifier" {
                names.push(trim_text(child, ctx));
            }
        }
        if names.is_empty() {
            continue;
        }
        for name in names {
            if !name.chars().next().is_some_and(char::is_uppercase) {
                continue;
            }
            let rendered = match &type_text {
                Some(type_text) => format!("{name} {type_text}"),
                None => name,
            };
            lines.push(SurfaceEntry::single(
                spec,
                finalize_line(format!("{keyword} {rendered}")),
            ));
        }
    }
}

fn render_go_type_spec(spec: Node, ctx: &Ctx) -> String {
    let mut pieces = Vec::new();
    let mut cursor = spec.walk();
    for (idx, child) in spec.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let field = spec.field_name_for_child(idx as u32);
        if field == Some("type") {
            pieces.push(render_go_type(child, ctx));
        } else {
            collect_tokens(child, ctx, &mut pieces);
        }
    }
    join_tokens(&pieces)
}

fn render_go_type(node: Node, ctx: &Ctx) -> String {
    match node.kind() {
        "struct_type" => {
            let mut members = Vec::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == "field_declaration_list" {
                    let mut inner = child.walk();
                    for field in child.named_children(&mut inner) {
                        if field.kind() != "field_declaration" {
                            continue;
                        }
                        if go_field_exported(field, ctx) {
                            let rendered = render_filtered(field, ctx, &[], &[]);
                            if !rendered.is_empty() {
                                members.push(rendered);
                            }
                        }
                    }
                }
            }
            if members.is_empty() {
                "struct {}".to_string()
            } else {
                format!("struct {{ {} }}", members.join("; "))
            }
        }
        "interface_type" => {
            let mut members = Vec::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "method_elem" => {
                        let Some(name) = child.child_by_field_name("name") else {
                            continue;
                        };
                        if first_char_uppercase(name, ctx) {
                            let rendered = render_filtered(child, ctx, &[], &[]);
                            if !rendered.is_empty() {
                                members.push(rendered);
                            }
                        }
                    }
                    "type_elem" if go_embedded_exported(child, ctx) => {
                        let rendered = render_filtered(child, ctx, &[], &[]);
                        if !rendered.is_empty() {
                            members.push(rendered);
                        }
                    }
                    _ => {}
                }
            }
            if members.is_empty() {
                "interface {}".to_string()
            } else {
                format!("interface {{ {} }}", members.join("; "))
            }
        }
        "generic_type" => {
            let mut pieces = Vec::new();
            if let Some(child) = node.child_by_field_name("type") {
                pieces.push(render_go_type(child, ctx));
            } else {
                collect_tokens(node, ctx, &mut pieces);
            }
            if let Some(args) = node.child_by_field_name("type_arguments") {
                collect_tokens(args, ctx, &mut pieces);
            }
            join_tokens(&pieces)
        }
        _ => render_filtered(node, ctx, &[], &[]),
    }
}

fn go_field_exported(field: Node, ctx: &Ctx) -> bool {
    let mut cursor = field.walk();
    let mut has_name = false;
    for child in field.named_children(&mut cursor) {
        match child.kind() {
            "field_identifier" | "identifier" => {
                has_name = true;
                if !first_char_uppercase(child, ctx) {
                    return false;
                }
            }
            _ => {}
        }
    }
    if has_name {
        true
    } else {
        go_embedded_exported(field, ctx)
    }
}

fn go_embedded_exported(node: Node, ctx: &Ctx) -> bool {
    let rendered = text(node, ctx);
    let cleaned = rendered.replace(['*', '(', ')'], " ").trim().to_string();
    let last = cleaned
        .split_whitespace()
        .last()
        .unwrap_or("")
        .rsplit('.')
        .next()
        .unwrap_or("");
    let name = last.split('[').next().unwrap_or(last);
    name.chars().next().is_some_and(char::is_uppercase)
}

// ---------------------------------------------------------------------------
// TypeScript / JavaScript
// ---------------------------------------------------------------------------

fn extract_ts(root: Node, ctx: &Ctx) -> Vec<SurfaceEntry> {
    let locals = collect_ts_locals(root, ctx);
    let mut emitted_locals: HashSet<String> = HashSet::new();
    let mut lines = Vec::new();
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        match child.kind() {
            "export_statement" => {
                extract_ts_export(child, ctx, &locals, &mut emitted_locals, &mut lines);
            }
            "expression_statement" => {
                extract_cjs_export(child, ctx, &locals, &mut emitted_locals, &mut lines);
            }
            _ => {}
        }
    }
    lines
}

fn collect_ts_locals(root: Node, ctx: &Ctx) -> BTreeMap<String, Vec<SurfaceEntry>> {
    let mut locals: BTreeMap<String, Vec<SurfaceEntry>> = BTreeMap::new();
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        match child.kind() {
            "type_alias_declaration" => {
                if let Some(name) = child.child_by_field_name("name") {
                    let rendered = finalize_line(render_filtered(child, ctx, &[], &[]));
                    if !rendered.is_empty() {
                        locals
                            .entry(trim_text(name, ctx))
                            .or_default()
                            .push(SurfaceEntry::single(child, rendered));
                    }
                }
            }
            "interface_declaration" => {
                if let Some(name) = child.child_by_field_name("name") {
                    let rendered = finalize_line(render_ts_interface(child, ctx));
                    if !rendered.is_empty() {
                        locals
                            .entry(trim_text(name, ctx))
                            .or_default()
                            .push(SurfaceEntry::single(child, rendered));
                    }
                }
            }
            "enum_declaration" => {
                if let Some(name) = child.child_by_field_name("name") {
                    let rendered = finalize_line(render_ts_enum(child, ctx));
                    if !rendered.is_empty() {
                        locals
                            .entry(trim_text(name, ctx))
                            .or_default()
                            .push(SurfaceEntry::single(child, rendered));
                    }
                }
            }
            "class_declaration" | "abstract_class_declaration" => {
                if let Some(name) = child.child_by_field_name("name") {
                    let rendered = finalize_line(render_ts_class(child, ctx));
                    if !rendered.is_empty() {
                        locals
                            .entry(trim_text(name, ctx))
                            .or_default()
                            .push(SurfaceEntry::single(child, rendered));
                    }
                }
            }
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                if let Some(name) = child.child_by_field_name("name") {
                    let rendered =
                        finalize_line(render_filtered(child, ctx, &["statement_block"], &["body"]));
                    if !rendered.is_empty() {
                        locals
                            .entry(trim_text(name, ctx))
                            .or_default()
                            .push(SurfaceEntry::single(child, rendered));
                    }
                }
            }
            "lexical_declaration" | "variable_declaration" => {
                let keyword = ts_var_keyword(child);
                let mut inner = child.walk();
                for decl in child.named_children(&mut inner) {
                    if decl.kind() != "variable_declarator" {
                        continue;
                    }
                    let Some(name_node) = decl.child_by_field_name("name") else {
                        continue;
                    };
                    if name_node.kind() != "identifier" {
                        continue;
                    }
                    if let Some(rendered) = render_ts_variable_declarator(&keyword, decl, ctx) {
                        locals
                            .entry(trim_text(name_node, ctx))
                            .or_default()
                            .push(SurfaceEntry::single(decl, finalize_line(rendered)));
                    }
                }
            }
            _ => {}
        }
    }
    locals
}

fn emit_ts_local(
    name: &str,
    locals: &BTreeMap<String, Vec<SurfaceEntry>>,
    emitted: &mut HashSet<String>,
    lines: &mut Vec<SurfaceEntry>,
) {
    if !emitted.insert(name.to_string()) {
        return;
    }
    if let Some(decls) = locals.get(name) {
        for decl in decls {
            if !decl.canonical.is_empty() {
                lines.push(decl.clone());
            }
        }
    }
}

fn render_ts_callable_signature(node: Node, ctx: &Ctx) -> String {
    let mut parts = Vec::new();
    if let Some(type_params) = node.child_by_field_name("type_parameters") {
        collect_tokens(type_params, ctx, &mut parts);
    }
    if let Some(params) = node.child_by_field_name("parameters") {
        collect_tokens(params, ctx, &mut parts);
    } else if let Some(param) = node.child_by_field_name("parameter") {
        let rendered = render_filtered(param, ctx, &[], &[]);
        parts.push(format!("({rendered})"));
    }
    if let Some(return_type) = node.child_by_field_name("return_type") {
        collect_tokens(return_type, ctx, &mut parts);
    }
    join_tokens(&parts)
}

fn prefix_entry(entry: SurfaceEntry, prefix: &str) -> SurfaceEntry {
    let mut rendered = entry.canonical.trim().to_string();
    if let Some(rest) = rendered.strip_prefix("export ") {
        rendered = rest.to_string();
    }
    if let Some(rest) = rendered.strip_prefix("default ") {
        rendered = rest.to_string();
    }
    entry.retext(finalize_line(format!("{prefix}{rendered}")))
}

fn extract_ts_export(
    node: Node,
    ctx: &Ctx,
    locals: &BTreeMap<String, Vec<SurfaceEntry>>,
    emitted_locals: &mut HashSet<String>,
    lines: &mut Vec<SurfaceEntry>,
) {
    let is_default = has_direct_token(node, "default");
    let prefix = if is_default {
        "export default "
    } else {
        "export "
    };
    let declaration = node.child_by_field_name("declaration");
    if let Some(decl) = declaration {
        let rendered = match decl.kind() {
            "type_alias_declaration" => {
                vec![SurfaceEntry::single(
                    decl,
                    render_filtered(decl, ctx, &[], &[]),
                )]
            }
            "interface_declaration" => {
                vec![SurfaceEntry::single(decl, render_ts_interface(decl, ctx))]
            }
            "enum_declaration" => {
                vec![SurfaceEntry::single(decl, render_ts_enum(decl, ctx))]
            }
            "class_declaration" | "abstract_class_declaration" => {
                vec![SurfaceEntry::single(decl, render_ts_class(decl, ctx))]
            }
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                vec![SurfaceEntry::single(
                    decl,
                    render_filtered(decl, ctx, &["statement_block"], &["body"]),
                )]
            }
            "lexical_declaration" | "variable_declaration" => render_ts_variables(decl, ctx),
            _ => {
                vec![SurfaceEntry::single(
                    decl,
                    render_filtered(
                        decl,
                        ctx,
                        &["statement_block", "class_body"],
                        &["body", "value"],
                    ),
                )]
            }
        };
        for entry in rendered {
            if entry.canonical.trim().is_empty() {
                continue;
            }
            lines.push(prefix_entry(entry, prefix));
        }
        return;
    }

    // Re-export from another module (e.g. `export { Foo } from "./bar"`).
    if node.child_by_field_name("source").is_some() {
        let rendered = render_filtered(node, ctx, &["statement_block"], &["body"]);
        if !rendered.is_empty() {
            lines.push(SurfaceEntry::single(node, finalize_line(rendered)));
        }
        return;
    }

    // Deferred local export clause (e.g. `export { compute, format as fmt }`).
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "export_clause" {
            let mut inner = child.walk();
            for spec in child.named_children(&mut inner) {
                if spec.kind() == "export_specifier"
                    && let Some(name) = spec.child_by_field_name("name")
                {
                    emit_ts_local(&trim_text(name, ctx), locals, emitted_locals, lines);
                }
            }
            let rendered = render_filtered(node, ctx, &["statement_block"], &["body"]);
            if !rendered.is_empty() {
                lines.push(SurfaceEntry::single(node, finalize_line(rendered)));
            }
            return;
        }
    }

    // Default export of an expression or local identifier (e.g. `export default entry`).
    if is_default && let Some(value) = node.child_by_field_name("value") {
        match value.kind() {
            "identifier" => {
                let ident = trim_text(value, ctx);
                emit_ts_local(&ident, locals, emitted_locals, lines);
                lines.push(SurfaceEntry::single(
                    node,
                    finalize_line(format!("export default {ident}")),
                ));
                return;
            }
            "arrow_function" | "function_expression" | "generator_function" => {
                let sig = render_ts_callable_signature(value, ctx);
                if !sig.is_empty() {
                    lines.push(SurfaceEntry::single(
                        node,
                        finalize_line(format!("export default {sig}")),
                    ));
                }
                return;
            }
            "class" => {
                let rendered = render_ts_class(value, ctx);
                if !rendered.is_empty() {
                    lines.push(SurfaceEntry::single(
                        node,
                        finalize_line(format!("export default {rendered}")),
                    ));
                }
                return;
            }
            _ => {}
        }
    }

    let rendered = render_filtered(node, ctx, &["statement_block"], &["body"]);
    if !rendered.is_empty() {
        lines.push(SurfaceEntry::single(node, finalize_line(rendered)));
    }
}

fn extract_cjs_export(
    stmt: Node,
    ctx: &Ctx,
    locals: &BTreeMap<String, Vec<SurfaceEntry>>,
    emitted_locals: &mut HashSet<String>,
    lines: &mut Vec<SurfaceEntry>,
) {
    let mut cursor = stmt.walk();
    let Some(expr) = stmt
        .named_children(&mut cursor)
        .find(|child| child.kind() == "assignment_expression")
    else {
        return;
    };
    let Some(left) = expr.child_by_field_name("left") else {
        return;
    };
    let Some(right) = expr.child_by_field_name("right") else {
        return;
    };
    let left_text = render_filtered(left, ctx, &[], &[]);
    let is_cjs = left_text == "module.exports"
        || left_text.starts_with("module.exports.")
        || left_text.starts_with("exports.");
    if !is_cjs {
        return;
    }

    match right.kind() {
        "identifier" => {
            let ident = trim_text(right, ctx);
            emit_ts_local(&ident, locals, emitted_locals, lines);
            lines.push(SurfaceEntry::single(
                stmt,
                finalize_line(format!("{left_text} = {ident}")),
            ));
        }
        "arrow_function" | "function_expression" | "generator_function" => {
            let sig = render_ts_callable_signature(right, ctx);
            if !sig.is_empty() {
                lines.push(SurfaceEntry::single(
                    stmt,
                    finalize_line(format!("{left_text} = {sig}")),
                ));
            }
        }
        "class" => {
            let rendered = render_ts_class(right, ctx);
            if !rendered.is_empty() {
                lines.push(SurfaceEntry::single(
                    stmt,
                    finalize_line(format!("{left_text} = {rendered}")),
                ));
            }
        }
        "object" => {
            let mut members = Vec::new();
            let mut inner = right.walk();
            for member in right.named_children(&mut inner) {
                if is_comment_kind(member.kind()) {
                    continue;
                }
                match member.kind() {
                    "shorthand_property_identifier" => {
                        let name = trim_text(member, ctx);
                        if !name.is_empty() {
                            emit_ts_local(&name, locals, emitted_locals, lines);
                            members.push(name);
                        }
                    }
                    "pair" => {
                        let Some(key_node) = member.child_by_field_name("key") else {
                            continue;
                        };
                        let key = trim_text(key_node, ctx);
                        if key.is_empty() {
                            continue;
                        }
                        if let Some(val) = member.child_by_field_name("value") {
                            match val.kind() {
                                "identifier" => {
                                    let ident = trim_text(val, ctx);
                                    emit_ts_local(&ident, locals, emitted_locals, lines);
                                    members.push(format!("{key}: {ident}"));
                                }
                                "arrow_function" | "function_expression" | "generator_function" => {
                                    let sig = render_ts_callable_signature(val, ctx);
                                    if !sig.is_empty() {
                                        members.push(format!("{key}: {sig}"));
                                    } else {
                                        members.push(key);
                                    }
                                }
                                "class" => {
                                    let rendered = render_ts_class(val, ctx);
                                    if !rendered.is_empty() {
                                        members.push(format!("{key}: {rendered}"));
                                    } else {
                                        members.push(key);
                                    }
                                }
                                _ => members.push(key),
                            }
                        } else {
                            members.push(key);
                        }
                    }
                    "method_definition" => {
                        let rendered =
                            render_filtered(member, ctx, &["statement_block"], &["body"]);
                        if !rendered.is_empty() {
                            members.push(rendered);
                        }
                    }
                    _ => {}
                }
            }
            if members.is_empty() {
                lines.push(SurfaceEntry::single(
                    stmt,
                    finalize_line(format!("{left_text} = {{}}")),
                ));
            } else {
                lines.push(SurfaceEntry::single(
                    stmt,
                    finalize_line(format!("{left_text} = {{ {} }}", members.join("; "))),
                ));
            }
        }
        _ => {
            lines.push(SurfaceEntry::single(stmt, finalize_line(left_text)));
        }
    }
}

fn render_ts_interface(node: Node, ctx: &Ctx) -> String {
    let mut header_parts = Vec::new();
    let mut members = Vec::new();
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let _ = idx;
        if child.kind() == "interface_body" {
            let mut inner = child.walk();
            for member in child.named_children(&mut inner) {
                if is_comment_kind(member.kind()) {
                    continue;
                }
                let rendered = render_filtered(member, ctx, &[], &[]);
                if !rendered.is_empty() {
                    members.push(rendered);
                }
            }
        } else {
            collect_tokens(child, ctx, &mut header_parts);
        }
    }
    let header = join_tokens(&header_parts);
    if members.is_empty() {
        format!("{header} {{}}")
    } else {
        format!("{header} {{ {} }}", members.join("; "))
    }
}

fn render_ts_enum(node: Node, ctx: &Ctx) -> String {
    let mut header_parts = Vec::new();
    let mut members = Vec::new();
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let _ = idx;
        if child.kind() == "enum_body" {
            let mut inner = child.walk();
            for member in child.named_children(&mut inner) {
                if is_comment_kind(member.kind()) {
                    continue;
                }
                let rendered = render_filtered(member, ctx, &[], &[]);
                if !rendered.is_empty() {
                    members.push(rendered);
                }
            }
        } else {
            collect_tokens(child, ctx, &mut header_parts);
        }
    }
    let header = join_tokens(&header_parts);
    if members.is_empty() {
        format!("{header} {{}}")
    } else {
        format!("{header} {{ {} }}", members.join("; "))
    }
}

fn ts_member_is_private(member: Node, ctx: &Ctx) -> bool {
    let mut cursor = member.walk();
    for child in member.children(&mut cursor) {
        if child.kind() == "accessibility_modifier" {
            let value = trim_text(child, ctx);
            if value == "private" || value == "protected" {
                return true;
            }
        }
        if child.kind() == "private_property_identifier" {
            return true;
        }
    }
    if let Some(name) = member.child_by_field_name("name")
        && (name.kind() == "private_property_identifier"
            || trim_text(name, ctx).starts_with('#')
            || trim_text(name, ctx).starts_with("private")
            || trim_text(name, ctx).starts_with("protected"))
    {
        return true;
    }
    false
}

fn render_ts_class_member(member: Node, ctx: &Ctx) -> String {
    if member.kind() == "public_field_definition" || member.kind() == "field_definition" {
        let pieces = render_token_range(member, ctx, Some("value"), Some("="));
        return join_tokens(&pieces);
    }
    render_filtered(member, ctx, &["statement_block"], &["body"])
}

fn render_ts_class(node: Node, ctx: &Ctx) -> String {
    let mut header_parts = Vec::new();
    let mut members = Vec::new();
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let _ = idx;
        if child.kind() == "class_body" {
            let mut inner = child.walk();
            for member in child.named_children(&mut inner) {
                if is_comment_kind(member.kind()) {
                    continue;
                }
                if matches!(member.kind(), "class_static_block") {
                    continue;
                }
                if ts_member_is_private(member, ctx) {
                    continue;
                }
                let rendered = render_ts_class_member(member, ctx);
                if !rendered.is_empty() {
                    members.push(rendered);
                }
            }
        } else {
            collect_tokens(child, ctx, &mut header_parts);
        }
    }
    let header = join_tokens(&header_parts);
    if members.is_empty() {
        format!("{header} {{}}")
    } else {
        format!("{header} {{ {} }}", members.join("; "))
    }
}

fn ts_var_keyword(node: Node) -> String {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let kind = child.kind();
        if matches!(kind, "const" | "let" | "var") {
            return kind.to_string();
        }
    }
    "const".to_string()
}

fn render_ts_variable_declarator(keyword: &str, child: Node, ctx: &Ctx) -> Option<String> {
    let mut pieces = Vec::new();
    pieces.push(keyword.to_string());
    if let Some(name) = child.child_by_field_name("name") {
        collect_tokens(name, ctx, &mut pieces);
    }
    if let Some(type_node) = child.child_by_field_name("type") {
        collect_tokens(type_node, ctx, &mut pieces);
    }
    if let Some(value) = child.child_by_field_name("value")
        && matches!(
            value.kind(),
            "arrow_function" | "function_expression" | "generator_function"
        )
    {
        let signature = render_ts_callable_signature(value, ctx);
        if !signature.is_empty() {
            pieces.push("=".to_string());
            pieces.push(signature);
        }
    }
    let rendered = join_tokens(&pieces);
    if rendered.is_empty() {
        None
    } else {
        Some(rendered)
    }
}

fn render_ts_variables(node: Node, ctx: &Ctx) -> Vec<SurfaceEntry> {
    let keyword = ts_var_keyword(node);
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() != "variable_declarator" {
            continue;
        }
        if let Some(rendered) = render_ts_variable_declarator(&keyword, child, ctx) {
            out.push(SurfaceEntry::single(child, rendered));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Rust
// ---------------------------------------------------------------------------

fn extract_rust(root: Node, ctx: &Ctx) -> Vec<SurfaceEntry> {
    extract_rust_items(root, ctx)
}

fn extract_rust_items(container: Node, ctx: &Ctx) -> Vec<SurfaceEntry> {
    let mut lines = Vec::new();
    let mut cursor = container.walk();
    for child in container.named_children(&mut cursor) {
        match child.kind() {
            "mod_item" => {
                if rust_is_public(child) {
                    let header = render_filtered(child, ctx, &["declaration_list"], &["body"]);
                    if header.is_empty() {
                        continue;
                    }
                    if let Some(body) = child.child_by_field_name("body") {
                        let inner = extract_rust_items(body, ctx);
                        if inner.is_empty() {
                            lines.push(SurfaceEntry::single(
                                child,
                                finalize_line(format!("{header} {{}}")),
                            ));
                        } else {
                            let members: Vec<String> =
                                inner.into_iter().map(|entry| entry.canonical).collect();
                            lines.push(SurfaceEntry::single(
                                child,
                                finalize_line(format!(
                                    "{header} {{ {} }}",
                                    members.join("; ")
                                )),
                            ));
                        }
                    } else {
                        lines.push(SurfaceEntry::single(child, finalize_line(header)));
                    }
                }
            }
            "struct_item" => {
                if rust_is_public(child) {
                    lines.push(SurfaceEntry::single(
                        child,
                        finalize_line(render_rust_struct(child, ctx)),
                    ));
                }
            }
            "union_item" => {
                if rust_is_public(child) {
                    lines.push(SurfaceEntry::single(
                        child,
                        finalize_line(render_rust_struct(child, ctx)),
                    ));
                }
            }
            "enum_item" => {
                if rust_is_public(child) {
                    lines.push(SurfaceEntry::single(
                        child,
                        finalize_line(render_rust_enum(child, ctx)),
                    ));
                }
            }
            "trait_item" => {
                if rust_is_public(child) {
                    lines.push(SurfaceEntry::single(
                        child,
                        finalize_line(render_rust_trait(child, ctx)),
                    ));
                }
            }
            "type_item" => {
                if rust_is_public(child) {
                    let rendered = render_filtered(child, ctx, &[], &[]);
                    if !rendered.is_empty() {
                        lines.push(SurfaceEntry::single(child, finalize_line(rendered)));
                    }
                }
            }
            "const_item" | "static_item" => {
                if rust_is_public(child) {
                    let pieces = render_token_range(child, ctx, Some("value"), Some("="));
                    let rendered = join_tokens(&pieces);
                    if !rendered.is_empty() {
                        lines.push(SurfaceEntry::single(child, finalize_line(rendered)));
                    }
                }
            }
            "function_item" => {
                if rust_is_public(child) {
                    let rendered = render_filtered(child, ctx, &["block"], &["body"]);
                    if !rendered.is_empty() {
                        lines.push(SurfaceEntry::single(child, finalize_line(rendered)));
                    }
                }
            }
            "impl_item" => {
                if let Some(line) = render_rust_impl(child, ctx) {
                    lines.push(SurfaceEntry::single(child, finalize_line(line)));
                }
            }
            _ => {}
        }
    }
    lines
}

fn rust_is_public(node: Node) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|child| child.kind() == "visibility_modifier")
}

fn rust_list_members(list: Node, ctx: &Ctx, include: impl Fn(Node) -> bool) -> Vec<String> {
    let mut members = Vec::new();
    let mut cursor = list.walk();
    for child in list.named_children(&mut cursor) {
        if is_comment_kind(child.kind()) {
            continue;
        }
        if !include(child) {
            continue;
        }
        let rendered = match child.kind() {
            "function_item" => render_filtered(child, ctx, &["block"], &["body"]),
            "const_item" | "static_item" => {
                let pieces = render_token_range(child, ctx, Some("value"), Some("="));
                join_tokens(&pieces)
            }
            _ => render_filtered(child, ctx, &["block", "declaration_list"], &["body"]),
        };
        let rendered = rendered.trim().trim_end_matches(';').trim().to_string();
        if !rendered.is_empty() {
            members.push(rendered);
        }
    }
    members
}

fn render_rust_struct(node: Node, ctx: &Ctx) -> String {
    let mut header_parts = Vec::new();
    let mut body_text: Option<String> = None;
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let _ = idx;
        match child.kind() {
            ";" => {}
            "field_declaration_list" => {
                let members = rust_list_members(child, ctx, |field| {
                    field.kind() == "field_declaration" && rust_is_public(field)
                });
                body_text = Some(if members.is_empty() {
                    "{}".to_string()
                } else {
                    format!("{{ {} }}", members.join("; "))
                });
            }
            "ordered_field_declaration_list" => {
                let mut fields = Vec::new();
                let mut chunks: Vec<Vec<String>> = vec![Vec::new()];
                let mut inner = child.walk();
                for part in child.children(&mut inner) {
                    if is_comment_kind(part.kind()) {
                        continue;
                    }
                    if part.kind() == "," {
                        chunks.push(Vec::new());
                        continue;
                    }
                    if matches!(part.kind(), "(" | ")") {
                        continue;
                    }
                    let mut piece = Vec::new();
                    collect_tokens(part, ctx, &mut piece);
                    if let Some(last) = chunks.last_mut() {
                        last.extend(piece);
                    }
                }
                for chunk in chunks {
                    if chunk.is_empty() {
                        continue;
                    }
                    if chunk.iter().any(|value| value == "pub") {
                        fields.push(join_tokens(&chunk));
                    }
                }
                body_text = Some(if fields.is_empty() {
                    "()".to_string()
                } else {
                    format!("({})", fields.join("; "))
                });
            }
            _ => collect_tokens(child, ctx, &mut header_parts),
        }
    }
    let header = join_tokens(&header_parts);
    match body_text {
        Some(body) => format!("{header} {body}"),
        None => header,
    }
}

fn render_rust_enum(node: Node, ctx: &Ctx) -> String {
    let mut header_parts = Vec::new();
    let mut members = Vec::new();
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let _ = idx;
        if child.kind() == "enum_variant_list" {
            let mut inner = child.walk();
            for variant in child.named_children(&mut inner) {
                if variant.kind() != "enum_variant" {
                    continue;
                }
                let rendered = render_filtered(variant, ctx, &[], &[]);
                if !rendered.is_empty() {
                    members.push(rendered);
                }
            }
        } else {
            collect_tokens(child, ctx, &mut header_parts);
        }
    }
    let header = join_tokens(&header_parts);
    if members.is_empty() {
        format!("{header} {{}}")
    } else {
        format!("{header} {{ {} }}", members.join("; "))
    }
}

fn render_rust_trait(node: Node, ctx: &Ctx) -> String {
    let mut header_parts = Vec::new();
    let mut members = Vec::new();
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let _ = idx;
        if child.kind() == "declaration_list" {
            members = rust_list_members(child, ctx, |_| true);
        } else {
            collect_tokens(child, ctx, &mut header_parts);
        }
    }
    let header = join_tokens(&header_parts);
    if members.is_empty() {
        format!("{header} {{}}")
    } else {
        format!("{header} {{ {} }}", members.join("; "))
    }
}

fn render_rust_impl(node: Node, ctx: &Ctx) -> Option<String> {
    let trait_impl = node.child_by_field_name("trait").is_some();
    let mut header_parts = Vec::new();
    let mut members = Vec::new();
    let mut cursor = node.walk();
    for (idx, child) in node.children(&mut cursor).enumerate() {
        if is_comment_kind(child.kind()) {
            continue;
        }
        let _ = idx;
        if child.kind() == "declaration_list" {
            members = rust_list_members(child, ctx, |item| match item.kind() {
                "function_item" | "function_signature_item" | "const_item" | "type_item" => {
                    trait_impl || rust_is_public(item)
                }
                _ => false,
            });
        } else {
            collect_tokens(child, ctx, &mut header_parts);
        }
    }
    if members.is_empty() && !trait_impl {
        return None;
    }
    let header = join_tokens(&header_parts);
    if members.is_empty() {
        Some(format!("{header} {{}}"))
    } else {
        Some(format!("{header} {{ {} }}", members.join("; ")))
    }
}

// ---------------------------------------------------------------------------
// Zig
// ---------------------------------------------------------------------------

fn extract_zig(root: Node, ctx: &Ctx) -> Vec<SurfaceEntry> {
    let mut lines = Vec::new();
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        match child.kind() {
            "variable_declaration" => {
                if !has_direct_token(child, "pub") {
                    continue;
                }
                if let Some(entry) = render_zig_variable(child, ctx) {
                    lines.push(entry);
                }
            }
            "function_declaration" => {
                if !has_direct_token(child, "pub") {
                    continue;
                }
                let rendered = render_filtered(child, ctx, &["block"], &["body"]);
                if !rendered.is_empty() {
                    lines.push(SurfaceEntry::single(child, finalize_line(rendered)));
                }
            }
            _ => {}
        }
    }
    lines
}

fn render_zig_variable(node: Node, ctx: &Ctx) -> Option<SurfaceEntry> {
    let keyword = if has_direct_token(node, "const") {
        "const"
    } else if has_direct_token(node, "var") {
        "var"
    } else {
        return None;
    };
    let mut name: Option<String> = None;
    let mut type_parts = Vec::new();
    let mut value_node: Option<Node> = None;
    let mut saw_colon = false;
    let mut saw_equal = false;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if is_comment_kind(child.kind()) {
            continue;
        }
        match child.kind() {
            "pub" | "const" | "var" | ";" | "=" => {
                if child.kind() == "=" {
                    saw_equal = true;
                }
                continue;
            }
            ":" => {
                saw_colon = true;
                continue;
            }
            _ => {}
        }
        if !saw_equal {
            if name.is_none() && child.is_named() && child.kind() == "identifier" {
                name = Some(trim_text(child, ctx));
            } else if saw_colon && child.is_named() {
                collect_tokens(child, ctx, &mut type_parts);
            }
        } else if value_node.is_none() && child.is_named() {
            value_node = Some(child);
        }
    }
    let name = name?;
    if let Some(value) = value_node
        && matches!(
            value.kind(),
            "struct_declaration" | "enum_declaration" | "union_declaration"
        )
    {
        let (container, members) = render_zig_container(value, ctx);
        let canonical = finalize_line(format!("pub {keyword} {name} = {container}"));
        if members.is_empty() {
            return Some(SurfaceEntry::single(node, canonical));
        }
        let header = container.split(" { ").next().unwrap_or(&container).to_string();
        let mut display = Vec::new();
        display.push(DisplayLine {
            text: format!("pub {keyword} {name} = {header} {{"),
            line: node.start_position().row + 1,
        });
        for (text, line) in members {
            display.push(DisplayLine {
                text: format!("  {text}"),
                line,
            });
        }
        display.push(DisplayLine {
            text: "}".to_string(),
            line: value.end_position().row + 1,
        });
        return Some(SurfaceEntry { canonical, display });
    }
    let mut pieces = vec!["pub".to_string(), keyword.to_string(), name];
    if !type_parts.is_empty() {
        pieces.push(":".to_string());
        pieces.extend(type_parts);
    }
    Some(SurfaceEntry::single(node, finalize_line(join_tokens(&pieces))))
}

fn render_zig_container(node: Node, ctx: &Ctx) -> (String, Vec<(String, usize)>) {
    let mut header_parts = Vec::new();
    let mut members: Vec<(String, usize)> = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if is_comment_kind(child.kind()) {
            continue;
        }
        match child.kind() {
            "{" | "}" | "," => continue,
            "container_field" => {
                let pieces = render_token_range(child, ctx, Some("value"), Some("="));
                let rendered = join_tokens(&pieces);
                if !rendered.is_empty() {
                    members.push((rendered, child.start_position().row + 1));
                }
            }
            "function_declaration" => {
                if has_direct_token(child, "pub") {
                    let rendered = render_filtered(child, ctx, &["block"], &["body"]);
                    if !rendered.is_empty() {
                        members.push((rendered, child.start_position().row + 1));
                    }
                }
            }
            _ => collect_tokens(child, ctx, &mut header_parts),
        }
    }
    let header = join_tokens(&header_parts);
    if members.is_empty() {
        (format!("{header} {{}}"), members)
    } else {
        let member_texts: Vec<&str> = members.iter().map(|(text, _)| text.as_str()).collect();
        (
            format!("{header} {{ {} }}", member_texts.join("; ")),
            members,
        )
    }
}
