use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ignore::gitignore::GitignoreBuilder;
use serde_yaml_ng::Value;

use crate::config::HashMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static [u8] {
        match self {
            LineEnding::Lf => b"\n",
            LineEnding::CrLf => b"\r\n",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Line {
    pub start: usize,
    pub content_end: usize,
    pub end: usize,
}

pub fn split_lines(bytes: &[u8]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    let len = bytes.len();
    while start < len {
        let mut i = start;
        while i < len && bytes[i] != b'\n' {
            i += 1;
        }
        if i < len {
            let mut content_end = i;
            if content_end > start && bytes[content_end - 1] == b'\r' {
                content_end -= 1;
            }
            lines.push(Line {
                start,
                content_end,
                end: i + 1,
            });
            start = i + 1;
        } else {
            lines.push(Line {
                start,
                content_end: len,
                end: len,
            });
            break;
        }
    }
    lines
}

pub fn detect_line_ending(bytes: &[u8]) -> LineEnding {
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if i > 0 && bytes[i - 1] == b'\r' {
                return LineEnding::CrLf;
            }
            return LineEnding::Lf;
        }
        i += 1;
    }
    LineEnding::Lf
}

#[derive(Debug, Clone)]
pub struct Frontmatter {
    pub watches: Option<Vec<String>>,
    pub ignore: Vec<String>,
    pub hash_mode: Option<HashMode>,
    pub code_hash: Option<String>,
    pub code_hash_line: Option<usize>,
    pub code_hash_line_start: Option<usize>,
    pub code_hash_line_end: Option<usize>,
    pub code_hash_line_index: Option<usize>,
}

impl Frontmatter {
    pub fn unmanaged() -> Self {
        Self {
            watches: None,
            ignore: Vec::new(),
            hash_mode: None,
            code_hash: None,
            code_hash_line: None,
            code_hash_line_start: None,
            code_hash_line_end: None,
            code_hash_line_index: None,
        }
    }

    pub fn is_managed(&self) -> bool {
        self.watches.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct ParsedDoc {
    pub bytes: Vec<u8>,
    pub has_frontmatter: bool,
    pub has_closing: bool,
    pub frontmatter: Option<Frontmatter>,
    pub invalid_reason: Option<String>,
    pub body_start: usize,
    pub body_bytes: Vec<u8>,
    pub closing_line_start: Option<usize>,
    pub line_ending: LineEnding,
}

impl ParsedDoc {
    pub fn invalid(&self) -> bool {
        self.invalid_reason.is_some()
    }

    pub fn is_managed(&self) -> bool {
        self.frontmatter
            .as_ref()
            .map(|fm| fm.is_managed())
            .unwrap_or(false)
    }

    pub fn stored_hash(&self) -> Option<&str> {
        self.frontmatter
            .as_ref()
            .and_then(|fm| fm.code_hash.as_deref())
    }

    pub fn hash_mode(&self, default_mode: HashMode) -> HashMode {
        self.frontmatter
            .as_ref()
            .and_then(|fm| fm.hash_mode)
            .unwrap_or(default_mode)
    }

    pub fn code_hash_line(&self) -> Option<usize> {
        self.frontmatter.as_ref().and_then(|fm| fm.code_hash_line)
    }

    pub fn body(&self) -> &[u8] {
        &self.body_bytes
    }
}

pub fn parse_document(bytes: Vec<u8>) -> ParsedDoc {
    let line_ending = detect_line_ending(&bytes);
    let lines = split_lines(&bytes);

    let has_open = lines
        .first()
        .map(|line| &bytes[line.start..line.content_end] == b"---")
        .unwrap_or(false);

    if !has_open {
        return ParsedDoc {
            body_bytes: bytes.clone(),
            bytes,
            has_frontmatter: false,
            has_closing: false,
            frontmatter: Some(Frontmatter::unmanaged()),
            invalid_reason: None,
            body_start: 0,
            closing_line_start: None,
            line_ending,
        };
    }

    let first_line_end = lines[0].end;
    let close_idx = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| &bytes[line.start..line.content_end] == b"---")
        .map(|(idx, _)| idx);

    let Some(close_idx) = close_idx else {
        return ParsedDoc {
            body_bytes: Vec::new(),
            bytes,
            has_frontmatter: true,
            has_closing: false,
            frontmatter: Some(Frontmatter::unmanaged()),
            invalid_reason: Some("frontmatter has no closing --- delimiter".to_string()),
            body_start: lines.last().map(|line| line.end).unwrap_or(0),
            closing_line_start: None,
            line_ending,
        };
    };

    let close_line = &lines[close_idx];
    let fm_slice = &bytes[first_line_end..close_line.start];
    let body_start = close_line.end;
    let body_bytes = bytes[body_start..].to_vec();

    let mut frontmatter = Frontmatter::unmanaged();
    let mut invalid_reason: Option<String> = None;

    let fm_text = match std::str::from_utf8(fm_slice) {
        Ok(text) => text,
        Err(_) => {
            invalid_reason = Some("frontmatter is not valid UTF-8".to_string());
            ""
        }
    };

    if invalid_reason.is_none() {
        match serde_yaml_ng::from_str::<Value>(fm_text) {
            Ok(Value::Null) => {}
            Ok(Value::Mapping(map)) => {
                let mut parse_error: Option<String> = None;
                for (key, value) in map.iter() {
                    let Some(key_str) = key.as_str() else {
                        parse_error = Some("frontmatter keys must be strings".to_string());
                        break;
                    };
                    match key_str {
                        "watches" => match parse_watches(value) {
                            Ok(watches) => frontmatter.watches = Some(watches),
                            Err(err) => {
                                parse_error = Some(err);
                                break;
                            }
                        },
                        "ignore" => match parse_string_list(value, "ignore", true) {
                            Ok(list) => {
                                if let Err(err) = validate_ignore_patterns(&list) {
                                    parse_error = Some(format!("invalid ignore pattern: {err}"));
                                    break;
                                }
                                frontmatter.ignore = list;
                            }
                            Err(err) => {
                                parse_error = Some(err);
                                break;
                            }
                        },
                        "hash_mode" => match value.as_str().and_then(HashMode::parse) {
                            Some(mode) => frontmatter.hash_mode = Some(mode),
                            None => {
                                parse_error = Some(
                                    "hash_mode must be one of surface, raw or paths".to_string(),
                                );
                                break;
                            }
                        },
                        "code_hash" => match value {
                            Value::Null => frontmatter.code_hash = None,
                            Value::String(text) => {
                                if text.is_empty() {
                                    frontmatter.code_hash = None;
                                } else if is_valid_code_hash(text) {
                                    frontmatter.code_hash = Some(text.clone());
                                } else {
                                    parse_error =
                                        Some("code_hash has an invalid format".to_string());
                                    break;
                                }
                            }
                            _ => {
                                parse_error = Some("code_hash must be a string".to_string());
                                break;
                            }
                        },
                        _ => {}
                    }
                }
                if let Some(err) = parse_error {
                    invalid_reason = Some(err);
                }
            }
            Ok(_) => {
                invalid_reason = Some("frontmatter must be a YAML mapping".to_string());
            }
            Err(err) => {
                invalid_reason = Some(format!("invalid frontmatter YAML: {err}"));
            }
        }
    }

    // Find the top-level code_hash line for surgical updates and git blame.
    for (relative_idx, line) in lines
        .iter()
        .enumerate()
        .skip(1)
        .take(close_idx.saturating_sub(1))
    {
        let content = &bytes[line.start..line.content_end];
        if is_top_level_code_hash_line(content) {
            let file_line = relative_idx + 1;
            frontmatter.code_hash_line = Some(file_line);
            frontmatter.code_hash_line_start = Some(line.start);
            frontmatter.code_hash_line_end = Some(line.content_end);
            frontmatter.code_hash_line_index = Some(relative_idx);
            break;
        }
    }

    ParsedDoc {
        bytes,
        has_frontmatter: true,
        has_closing: true,
        frontmatter: Some(frontmatter),
        invalid_reason,
        body_start,
        body_bytes,
        closing_line_start: Some(close_line.start),
        line_ending,
    }
}

fn parse_watches(value: &Value) -> std::result::Result<Vec<String>, String> {
    let list = parse_string_list(value, "watches", false)?;
    if list.is_empty() {
        return Err("watches must be a non-empty list".to_string());
    }
    for pattern in &list {
        validate_watch_pattern(pattern)?;
    }
    Ok(list)
}

fn parse_string_list(
    value: &Value,
    field: &str,
    allow_empty: bool,
) -> std::result::Result<Vec<String>, String> {
    let Some(seq) = value.as_sequence() else {
        return Err(format!("{field} must be a list of strings"));
    };
    if seq.is_empty() && !allow_empty {
        return Err(format!("{field} must not be empty"));
    }
    let mut out = Vec::with_capacity(seq.len());
    for item in seq {
        let Some(text) = item.as_str() else {
            return Err(format!("{field} must be a list of strings"));
        };
        if field == "watches" && text.is_empty() {
            return Err("watch pattern must not be empty".to_string());
        }
        out.push(text.to_string());
    }
    Ok(out)
}

pub fn validate_watch_pattern(pattern: &str) -> std::result::Result<(), String> {
    if pattern.is_empty() {
        return Err("watch pattern must not be empty".to_string());
    }
    if pattern.starts_with('/') || pattern.starts_with('\\') {
        return Err(format!("watch pattern must be relative: {pattern}"));
    }
    if pattern.as_bytes().get(1) == Some(&b':')
        && pattern
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic())
    {
        return Err(format!("watch pattern must be relative: {pattern}"));
    }
    if pattern.split('/').any(|part| part == "..") {
        return Err(format!("watch pattern must not contain ..: {pattern}"));
    }
    compile_watch_set(&[pattern.to_string()])
        .map(|_| ())
        .map_err(|e| format!("invalid watch pattern {pattern:?}: {e}"))
}

pub fn compile_watch_set(patterns: &[String]) -> std::result::Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern)
            .literal_separator(true)
            .backslash_escape(false)
            .build()
            .map_err(|e| e.to_string())?;
        builder.add(glob);
    }
    builder.build().map_err(|e| e.to_string())
}

pub fn validate_ignore_patterns(patterns: &[String]) -> std::result::Result<(), String> {
    let mut builder = GitignoreBuilder::new(".");
    for pattern in patterns {
        builder
            .add_line(None, pattern)
            .map_err(|e| format!("{pattern:?}: {e}"))?;
    }
    builder.build().map(|_| ()).map_err(|e| e.to_string())
}

pub fn is_valid_code_hash(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("sha256:") else {
        return false;
    };
    rest.len() == 64
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_top_level_code_hash_line(content: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(content) else {
        return false;
    };
    if text.starts_with(' ') || text.starts_with('\t') {
        return false;
    }
    let Some(rest) = text.strip_prefix("code_hash") else {
        return false;
    };
    let rest = rest.trim_start_matches([' ', '\t']);
    rest.starts_with(':')
}

/// Replace or append code_hash while preserving the rest of the document byte-for-byte.
pub fn set_code_hash(doc: &ParsedDoc, new_hash: &str) -> Result<Vec<u8>, String> {
    if !doc.has_frontmatter || !doc.has_closing {
        return Err("document has no valid frontmatter block".to_string());
    }
    let fm = doc
        .frontmatter
        .as_ref()
        .ok_or_else(|| "document has no frontmatter".to_string())?;

    let mut out = doc.bytes.clone();
    if let (Some(start), Some(end), Some(index)) = (
        fm.code_hash_line_start,
        fm.code_hash_line_end,
        fm.code_hash_line_index,
    ) {
        let _ = index;
        let mut line = doc.bytes.clone();
        let replace = rewrite_code_hash_line(&line[start..end], new_hash)?;
        line.splice(start..end, replace);
        return Ok(line);
    }

    // Append a new code_hash line before the closing --- line.
    let insert_at = doc
        .closing_line_start
        .ok_or_else(|| "document has no closing frontmatter delimiter".to_string())?;
    let eol = doc.line_ending.as_str();
    let mut insertion = Vec::new();
    insertion.extend_from_slice(b"code_hash: ");
    insertion.extend_from_slice(new_hash.as_bytes());
    insertion.extend_from_slice(eol);
    out.splice(insert_at..insert_at, insertion);
    Ok(out)
}

fn rewrite_code_hash_line(line: &[u8], new_hash: &str) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(line).map_err(|_| "code_hash line is not UTF-8".to_string())?;
    let Some(colon_idx) = text.find(':') else {
        return Err("code_hash line has no colon".to_string());
    };
    let prefix = &text[..=colon_idx];
    let after_colon = &text[colon_idx + 1..];
    // Preserve inline YAML comment and surrounding scalar spacing.
    let trimmed_start = after_colon.trim_start_matches([' ', '\t']);
    let leading_ws_len = after_colon.len() - trimmed_start.len();
    let leading_ws = &after_colon[..leading_ws_len];

    // Find trailing comment outside quotes and scalar end.
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut comment_pos: Option<usize> = None;
    for (idx, ch) in trimmed_start.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => {
                // A comment only starts after whitespace in YAML.
                if idx == 0 || trimmed_start[..idx].ends_with([' ', '\t']) {
                    comment_pos = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }

    let (scalar_part, comment_part) = match comment_pos {
        Some(pos) => (&trimmed_start[..pos], &trimmed_start[pos..]),
        None => (trimmed_start, ""),
    };
    let trimmed_scalar = scalar_part.trim_end();
    let quote = if trimmed_scalar.starts_with('"')
        && trimmed_scalar.ends_with('"')
        && trimmed_scalar.len() >= 2
    {
        Some('"')
    } else if trimmed_scalar.starts_with('\'')
        && trimmed_scalar.ends_with('\'')
        && trimmed_scalar.len() >= 2
    {
        Some('\'')
    } else {
        None
    };

    let mut result = String::new();
    result.push_str(prefix);
    if leading_ws.is_empty() {
        result.push(' ');
    } else {
        result.push_str(leading_ws);
    }
    if let Some(q) = quote {
        result.push(q);
        result.push_str(new_hash);
        result.push(q);
    } else {
        result.push_str(new_hash);
    }
    if !comment_part.is_empty() {
        if trimmed_scalar.is_empty() || comment_part.starts_with('#') {
            result.push(' ');
        }
        result.push_str(comment_part);
    }
    Ok(result.into_bytes())
}
