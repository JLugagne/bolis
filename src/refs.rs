use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::error::{Result, io};
use crate::frontmatter::split_lines;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BrokenRef {
    pub line: usize,
    #[serde(rename = "ref")]
    pub reference: String,
}

pub fn top_level_entries(root: &Path) -> Result<HashSet<String>> {
    let mut names = HashSet::new();
    let read_dir = fs::read_dir(root).map_err(|e| {
        io(format!(
            "cannot read repository root {}: {e}",
            root.display()
        ))
    })?;
    for entry in read_dir {
        let entry = entry.map_err(|e| io(format!("cannot read repository root entry: {e}")))?;
        names.insert(entry.file_name().to_string_lossy().to_string());
    }
    Ok(names)
}

pub fn check_document_references(
    root: &Path,
    doc_rel: &str,
    bytes: &[u8],
    body_start: usize,
    frontmatter_closed: bool,
    top_entries: &HashSet<String>,
) -> Vec<BrokenRef> {
    let lines = split_lines(bytes);
    let mut broken = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let text = String::from_utf8_lossy(bytes);

    // Build line strings with original line numbers while preserving offsets.
    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        if frontmatter_closed && line.start < body_start {
            continue;
        }
        let content = &text[line.start..line.content_end];
        let trimmed = content.trim_start_matches([' ', '\t']);
        if let Some((fence_char, fence_len)) = fence {
            if fence_line(trimmed).is_some_and(|(c, n, rest)| {
                c == fence_char && n >= fence_len && rest.trim().is_empty()
            }) {
                fence = None;
            }
            continue;
        }
        if let Some((c, n, _)) = fence_line(trimmed)
            && n >= 3
        {
            fence = Some((c, n));
            continue;
        }

        let chars: Vec<char> = content.chars().collect();
        let code_spans = extract_code_spans(&chars);
        let mut masked = chars.clone();
        for span in &code_spans {
            for c in &mut masked[span.start..=span.end] {
                *c = ' ';
            }
        }

        // Backtick code spans.
        for span in &code_spans {
            let token: String = chars[span.content_start..span.content_end].iter().collect();
            let token = token.trim();
            if let Some(candidate) = backtick_candidate(token, top_entries)
                && !path_exists_inside(root, &candidate)
            {
                broken.push(BrokenRef {
                    line: line_no,
                    reference: candidate,
                });
            }
        }

        // Markdown links and images.
        for target in extract_markdown_links(&masked) {
            let Some(clean) = clean_link_target(&target) else {
                continue;
            };
            let Some(rel) = resolve_doc_relative(doc_rel, &clean) else {
                broken.push(BrokenRef {
                    line: line_no,
                    reference: clean,
                });
                continue;
            };
            if !path_exists_inside(root, &rel) {
                broken.push(BrokenRef {
                    line: line_no,
                    reference: clean,
                });
            }
        }
    }

    broken.sort_by_key(|item| item.line);
    broken
}

fn fence_line(trimmed: &str) -> Option<(char, usize, &str)> {
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let mut len = 1;
    let mut rest_start = 1;
    for ch in chars {
        if ch == first {
            len += 1;
            rest_start += 1;
        } else {
            break;
        }
    }
    Some((first, len, &trimmed[rest_start..]))
}

#[derive(Debug, Clone)]
struct CodeSpan {
    start: usize,
    end: usize,
    content_start: usize,
    content_end: usize,
}

fn extract_code_spans(chars: &[char]) -> Vec<CodeSpan> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let run_start = i;
        while i < chars.len() && chars[i] == '`' {
            i += 1;
        }
        let run_len = i - run_start;
        let content_start = i;
        let mut j = i;
        let mut found: Option<(usize, usize)> = None;
        while j < chars.len() {
            if chars[j] == '`' {
                let close_start = j;
                while j < chars.len() && chars[j] == '`' {
                    j += 1;
                }
                if j - close_start == run_len {
                    found = Some((close_start, j));
                    break;
                }
            } else {
                j += 1;
            }
        }
        if let Some((close_start, close_end)) = found {
            spans.push(CodeSpan {
                start: run_start,
                end: close_end.saturating_sub(1),
                content_start,
                content_end: close_start,
            });
            i = close_end;
        } else {
            i = content_start;
        }
    }
    spans
}

fn extract_markdown_links(chars: &[char]) -> Vec<String> {
    let mut targets = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '[' {
            i += 1;
            continue;
        }
        // Find the matching closing bracket.
        let mut depth = 1usize;
        let mut j = i + 1;
        while j < chars.len() && depth > 0 {
            match chars[j] {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if depth != 0 {
            i += 1;
            continue;
        }
        let close_bracket = j - 1;
        if chars.get(close_bracket + 1) != Some(&'(') {
            i += 1;
            continue;
        }
        let mut paren_depth = 1usize;
        let mut k = close_bracket + 2;
        while k < chars.len() && paren_depth > 0 {
            match chars[k] {
                '\\' => {
                    k += 2;
                    continue;
                }
                '(' => paren_depth += 1,
                ')' => paren_depth -= 1,
                _ => {}
            }
            if paren_depth == 0 {
                break;
            }
            k += 1;
        }
        if paren_depth != 0 {
            i += 1;
            continue;
        }
        let raw: String = chars[close_bracket + 2..k].iter().collect();
        targets.push(raw);
        i = k + 1;
    }
    targets
}

fn clean_link_target(raw: &str) -> Option<String> {
    let mut dest = raw.trim();
    if dest.is_empty() {
        return None;
    }
    if let Some(rest) = dest.strip_prefix('<') {
        let end = rest.find('>')?;
        dest = &rest[..end];
    } else {
        // Destination ends at the first unescaped whitespace.
        let mut end = dest.len();
        let bytes = dest.as_bytes();
        let mut idx = 0;
        while idx < bytes.len() {
            if bytes[idx] == b'\\' && idx + 1 < bytes.len() {
                idx += 2;
                continue;
            }
            if bytes[idx].is_ascii_whitespace() {
                end = idx;
                break;
            }
            idx += 1;
        }
        dest = &dest[..end];
    }
    let dest = dest.trim();
    if dest.is_empty() || dest.starts_with('#') {
        return None;
    }
    let cut = dest.find(['#', '?']).unwrap_or(dest.len());
    let cleaned = &dest[..cut];
    if cleaned.is_empty() || has_uri_scheme(cleaned) {
        return None;
    }
    Some(cleaned.to_string())
}

fn has_uri_scheme(value: &str) -> bool {
    let Some(colon) = value.find(':') else {
        return false;
    };
    let scheme = &value[..colon];
    !scheme.is_empty()
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn backtick_candidate(token: &str, top_entries: &HashSet<String>) -> Option<String> {
    if !token.contains('/') {
        return None;
    }
    if token.chars().any(char::is_whitespace) {
        return None;
    }
    if token.starts_with('/') || token.starts_with('-') {
        return None;
    }
    if has_uri_scheme(token) {
        return None;
    }
    if token.contains('<')
        || token.contains('>')
        || token.contains('{')
        || token.contains('}')
        || token.contains('*')
        || token.contains('$')
        || token.contains("...")
    {
        return None;
    }
    let stripped = strip_line_suffix(token);
    if stripped.is_empty() {
        return None;
    }
    let starts_dot = stripped.starts_with("./");
    let first = stripped.split('/').next().unwrap_or("");
    let final_segment = stripped.rsplit('/').next().unwrap_or("");
    let has_extension = final_segment
        .rfind('.')
        .is_some_and(|pos| pos > 0 && pos + 1 < final_segment.len());
    let candidate_ok = starts_dot || top_entries.contains(first) || has_extension;
    if !candidate_ok {
        return None;
    }
    Some(stripped.to_string())
}

fn strip_line_suffix(token: &str) -> &str {
    let Some(colon) = token.rfind(':') else {
        return token;
    };
    let suffix = &token[colon + 1..];
    let digits_only = !suffix.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit() || c == '-')
        && suffix
            .split('-')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        && suffix.matches('-').count() <= 1;
    if digits_only { &token[..colon] } else { token }
}

fn resolve_doc_relative(doc_rel: &str, target: &str) -> Option<String> {
    if target.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = doc_rel
        .split('/')
        .collect::<Vec<_>>()
        .split_last()
        .map(|(_, parent)| parent.to_vec())
        .unwrap_or_default();
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            value => parts.push(value),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn normalize_root_relative(path: &str) -> Option<String> {
    let stripped = path.strip_prefix("./").unwrap_or(path);
    let mut parts: Vec<&str> = Vec::new();
    for segment in stripped.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            value => parts.push(value),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn path_exists_inside(root: &Path, rel: &str) -> bool {
    let Some(normalized) = normalize_root_relative(rel) else {
        return false;
    };
    let candidate = root.join(&normalized);
    let Ok(canon) = fs::canonicalize(&candidate) else {
        return false;
    };
    canon.starts_with(root)
}
