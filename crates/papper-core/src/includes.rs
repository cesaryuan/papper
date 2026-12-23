//! Expand standalone `[]{t="include" path="..."}` Markdown directives before Pandoc runs.

use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use crate::metadata::markdown_without_yaml_header;
use crate::paths::pandoc_path;

/// Expanded Markdown body paired with every transitively included source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandedMarkdown {
    pub text: String,
    pub included_files: Vec<PathBuf>,
}

/// Parsed attributes of one standalone `[]{t="include" ...}` directive line.
#[derive(Debug, PartialEq, Eq)]
struct IncludeDirective {
    path: String,
    heading_offset: i32,
}

/// Recursively expand standalone `[]{t="include" ...}` directives relative to `source`.
pub fn expand_markdown_includes(body: &str, source: &Path) -> Result<ExpandedMarkdown> {
    let root_source = normalize_path(source);
    let root_dir = root_source
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut stack = vec![canonical_or_normalized(&root_source)];
    let mut seen_files = BTreeSet::new();
    let mut included_files = Vec::new();
    let text = expand_body(
        body,
        &root_source,
        &root_dir,
        0,
        &mut stack,
        &mut seen_files,
        &mut included_files,
    )?;
    Ok(ExpandedMarkdown {
        text,
        included_files,
    })
}

/// Expand one Markdown body in the context of `current_source` and accumulated heading shift.
fn expand_body(
    body: &str,
    current_source: &Path,
    root_dir: &Path,
    heading_offset: i32,
    stack: &mut Vec<PathBuf>,
    seen_files: &mut BTreeSet<PathBuf>,
    included_files: &mut Vec<PathBuf>,
) -> Result<String> {
    let current_dir = current_source
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let rewrite_assets = canonical_or_normalized(&current_dir) != canonical_or_normalized(root_dir);
    let lines: Vec<&str> = body.split('\n').collect();
    let mut output: Vec<String> = Vec::with_capacity(lines.len());
    let mut fence: Option<(char, usize)> = None;

    for (index, raw_line) in lines.iter().enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((fence_char, fence_len)) = fence {
            output.push(line.to_owned());
            if is_closing_fence(line, fence_char, fence_len) {
                fence = None;
            }
            continue;
        }
        if let Some(opening) = opening_fence(line) {
            fence = Some(opening);
            output.push(line.to_owned());
            continue;
        }

        if let Some(directive) = parse_include_line(line, current_source, index + 1)? {
            let target = resolve_include_path(&current_dir, &directive.path);
            ensure!(
                target.is_file(),
                "Included Markdown file not found: {} (referenced from {}:{})",
                target.display(),
                current_source.display(),
                index + 1
            );
            let identity = canonical_or_normalized(&target);
            if let Some(pos) = stack.iter().position(|entry| entry == &identity) {
                let mut chain: Vec<String> = stack[pos..]
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect();
                chain.push(identity.display().to_string());
                bail!("Include cycle detected: {}", chain.join(" -> "));
            }
            if seen_files.insert(identity.clone()) {
                included_files.push(target.clone());
            }
            let raw_child = std::fs::read_to_string(&target).with_context(|| {
                format!(
                    "Could not read included Markdown file {} (referenced from {}:{})",
                    target.display(),
                    current_source.display(),
                    index + 1
                )
            })?;
            let normalized_child = raw_child.replace("\r\n", "\n").replace('\r', "\n");
            let child_body = markdown_without_yaml_header(&normalized_child);
            stack.push(identity);
            let expanded_child = expand_body(
                child_body,
                &target,
                root_dir,
                heading_offset.saturating_add(directive.heading_offset),
                stack,
                seen_files,
                included_files,
            );
            stack.pop();
            let expanded_child = expanded_child?;
            let trimmed_child = expanded_child.trim_matches('\n');
            if !trimmed_child.is_empty() {
                // Guarantee block separation even when consecutive includes have no blank line between them.
                if output.last().is_some_and(|prev| !prev.trim().is_empty()) {
                    output.push(String::new());
                }
                output.push(trimmed_child.to_owned());
                let next_non_empty = lines
                    .get(index + 1)
                    .map(|next| next.strip_suffix('\r').unwrap_or(next))
                    .is_some_and(|next| !next.trim().is_empty());
                if next_non_empty {
                    output.push(String::new());
                }
            }
            continue;
        }

        let mut transformed = if heading_offset != 0 {
            shift_atx_heading(line, heading_offset)
        } else {
            line.to_owned()
        };
        if rewrite_assets {
            transformed = rewrite_line_asset_paths(&transformed, &current_dir, root_dir);
        }
        output.push(transformed);
    }

    Ok(output.join("\n"))
}

/// Detect the opening line of a Markdown fenced code block (` ``` ` or `~~~`).
fn opening_fence(line: &str) -> Option<(char, usize)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let first = rest.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = rest.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    // CommonMark forbids backticks in backtick-fence info strings.
    if first == '`' && rest[count..].contains('`') {
        return None;
    }
    Some((first, count))
}

/// Detect the closing line of an active Markdown fenced code block.
fn is_closing_fence(line: &str, fence_char: char, fence_len: usize) -> bool {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return false;
    }
    let rest = &line[indent..];
    let count = rest.chars().take_while(|&c| c == fence_char).count();
    count >= fence_len && rest[count..].trim().is_empty()
}

/// Parse a standalone `[]{t="include" ...}` line; returns `Ok(None)` for non-include lines.
fn parse_include_line(
    line: &str,
    source: &Path,
    line_no: usize,
) -> Result<Option<IncludeDirective>> {
    let trimmed = line.trim();
    let Some(inner) = trimmed.strip_prefix("[]{").and_then(|s| s.strip_suffix('}')) else {
        return Ok(None);
    };
    let Some(attrs) = parse_attribute_pairs(inner) else {
        return Ok(None);
    };
    let is_include = attrs
        .iter()
        .any(|(key, value)| key == "t" && value == "include");
    if !is_include {
        return Ok(None);
    }

    let mut path: Option<String> = None;
    let mut heading_offset: i32 = 0;
    for (key, value) in attrs {
        match key.as_str() {
            "t" => {}
            "path" | "src" => {
                if path.is_some() {
                    bail!(
                        "Duplicate include path attribute at {}:{}; specify only one of path or src",
                        source.display(),
                        line_no
                    );
                }
                ensure!(
                    !value.trim().is_empty(),
                    "Empty include path at {}:{}",
                    source.display(),
                    line_no
                );
                path = Some(value);
            }
            "heading-offset" => {
                heading_offset = value.trim().parse::<i32>().with_context(|| {
                    format!(
                        "Invalid heading-offset '{}' at {}:{}; expected an integer such as 1 or -1",
                        value,
                        source.display(),
                        line_no
                    )
                })?;
            }
            other => {
                bail!(
                    "Unsupported include attribute '{}' at {}:{}",
                    other,
                    source.display(),
                    line_no
                );
            }
        }
    }
    let path = path.with_context(|| {
        format!(
            "Missing required 'path' attribute on t=\"include\" at {}:{}",
            source.display(),
            line_no
        )
    })?;
    Ok(Some(IncludeDirective {
        path,
        heading_offset,
    }))
}

/// Parse `key="value"`, `key='value'`, or bare `key=value` pairs inside a Pandoc attribute block.
/// Returns `None` if the block contains non-key-value syntax (classes/ids/unbalanced quotes).
fn parse_attribute_pairs(input: &str) -> Option<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'}'
        {
            i += 1;
        }
        if i == key_start || i >= bytes.len() || bytes[i] != b'=' {
            return None;
        }
        let key = input[key_start..i].to_owned();
        i += 1; // skip '='
        if i >= bytes.len() {
            return None;
        }
        let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let mut buf = String::new();
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    let next = input[i + 1..].chars().next()?;
                    buf.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    closed = true;
                    break;
                }
                let ch = input[i..].chars().next()?;
                buf.push(ch);
                i += ch.len_utf8();
            }
            if !closed {
                return None;
            }
            buf
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'}' {
                i += 1;
            }
            if i == val_start {
                return None;
            }
            input[val_start..i].to_owned()
        };
        pairs.push((key, value));
    }
    Some(pairs)
}

/// Shift ATX heading `#` level by `offset`, clamped to valid Markdown heading levels `1..=6`.
fn shift_atx_heading(line: &str, offset: i32) -> String {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return line.to_owned();
    }
    let rest = &line[indent..];
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return line.to_owned();
    }
    let after = &rest[hashes..];
    if !after.is_empty() && !after.starts_with(' ') && !after.starts_with('\t') {
        return line.to_owned();
    }
    let shifted = (hashes as i32 + offset).clamp(1, 6) as usize;
    format!("{}{}{}", &line[..indent], "#".repeat(shifted), after)
}

/// Rewrite relative image targets and `visio="..."` attributes on one non-code line to root-relative paths.
fn rewrite_line_asset_paths(line: &str, current_dir: &Path, root_dir: &Path) -> String {
    if !line.contains("![") && !line.contains("visio=") {
        return line.to_owned();
    }
    let mut result = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        // Preserve inline code spans verbatim.
        if bytes[i] == b'`' {
            let tick_start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let tick_len = i - tick_start;
            result.push_str(&line[tick_start..i]);
            let mut found_end = None;
            let mut j = i;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let close_start = j;
                    while j < bytes.len() && bytes[j] == b'`' {
                        j += 1;
                    }
                    if j - close_start == tick_len {
                        found_end = Some(j);
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            if let Some(end) = found_end {
                result.push_str(&line[i..end]);
                i = end;
            }
            continue;
        }

        // Rewrite Markdown image destination `![alt](target "optional title")`.
        if bytes[i] == b'!'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'['
            && let Some((end_idx, rewritten)) = rewrite_markdown_image(line, i, current_dir, root_dir)
        {
            result.push_str(&rewritten);
            i = end_idx;
            continue;
        }

        // Rewrite `visio="path"` or `visio='path'` inside attribute lists.
        if line[i..].starts_with("visio=")
            && (i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || bytes[i - 1] == b'{'
                || bytes[i - 1] == b',')
            && let Some((end_idx, rewritten)) = rewrite_visio_attr(line, i, current_dir, root_dir)
        {
            result.push_str(&rewritten);
            i = end_idx;
            continue;
        }

        let ch = line[i..].chars().next().unwrap();
        result.push(ch);
        i += ch.len_utf8();
    }

    result
}

/// Rewrite the URL destination of a Markdown image starting at `start` (`![`).
fn rewrite_markdown_image(
    line: &str,
    start: usize,
    current_dir: &Path,
    root_dir: &Path,
) -> Option<(usize, String)> {
    let bytes = line.as_bytes();
    let mut i = start + 2; // after "!["
    let mut bracket_depth = 1usize;
    while i < bytes.len() && bracket_depth > 0 {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        match bytes[i] {
            b'[' => bracket_depth += 1,
            b']' => bracket_depth -= 1,
            _ => {}
        }
        i += 1;
    }
    if bracket_depth != 0 || i >= bytes.len() || bytes[i] != b'(' {
        return None;
    }
    let open_paren = i;
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let (target_start, target_end, wrapped) = if bytes[i] == b'<' {
        let content_start = i + 1;
        let close = line[content_start..].find('>')?;
        (content_start, content_start + close, true)
    } else {
        let content_start = i;
        let mut paren_depth = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i].is_ascii_whitespace() && paren_depth == 0 {
                break;
            }
            if bytes[i] == b'(' {
                paren_depth += 1;
            } else if bytes[i] == b')' {
                if paren_depth == 0 {
                    break;
                }
                paren_depth -= 1;
            }
            i += 1;
        }
        (content_start, i, false)
    };
    let raw_target = &line[target_start..target_end];
    let rewritten = rewrite_relative_asset(raw_target, current_dir, root_dir);
    let mut out = String::new();
    out.push_str(&line[start..=open_paren]);
    if wrapped {
        out.push('<');
        out.push_str(&rewritten);
        out.push('>');
        Some((target_end + 1, out))
    } else {
        out.push_str(&rewritten);
        Some((target_end, out))
    }
}

/// Rewrite `visio="relative/path"` or `visio='relative/path'` starting at `start`.
fn rewrite_visio_attr(
    line: &str,
    start: usize,
    current_dir: &Path,
    root_dir: &Path,
) -> Option<(usize, String)> {
    let after_eq = start + "visio=".len();
    let bytes = line.as_bytes();
    if after_eq >= bytes.len() {
        return None;
    }
    let quote = bytes[after_eq];
    if quote == b'"' || quote == b'\'' {
        let val_start = after_eq + 1;
        let close_rel = line[val_start..].find(quote as char)?;
        let val_end = val_start + close_rel;
        let rewritten = rewrite_relative_asset(&line[val_start..val_end], current_dir, root_dir);
        Some((
            val_end + 1,
            format!("visio={}{}{}", quote as char, rewritten, quote as char),
        ))
    } else {
        let val_start = after_eq;
        let mut i = val_start;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'}' {
            i += 1;
        }
        if i == val_start {
            return None;
        }
        let rewritten = rewrite_relative_asset(&line[val_start..i], current_dir, root_dir);
        Some((i, format!("visio={rewritten}")))
    }
}

/// Rewrite a relative asset path from `current_dir` into a POSIX path relative to `root_dir`.
fn rewrite_relative_asset(raw: &str, current_dir: &Path, root_dir: &Path) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || has_url_scheme_or_drive(trimmed)
    {
        return raw.to_owned();
    }
    let rel = Path::new(trimmed);
    let candidate = current_dir.join(rel);
    // Prefer files located relative to the included chapter; fall back to root-relative shared folders.
    if !candidate.exists() && root_dir.join(rel).exists() {
        return raw.to_owned();
    }
    let normalized = normalize_path(&candidate);
    let base = normalize_path(root_dir);
    relative_path(&normalized, &base)
        .map(|path| pandoc_path(&path))
        .unwrap_or_else(|| pandoc_path(&normalized))
}

/// Detect URI schemes (`https:`, `data:`, `file:`) and Windows drive prefixes (`C:\`, `C:/`).
fn has_url_scheme_or_drive(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    if let Some(colon) = value.find(':') {
        let scheme = &value[..colon];
        return !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    }
    false
}

/// Resolve an include path relative to the directory containing the referencing file.
fn resolve_include_path(base_dir: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        normalize_path(candidate)
    } else {
        normalize_path(&base_dir.join(candidate))
    }
}

/// Canonicalize when the file exists, falling back to lexical normalization.
fn canonical_or_normalized(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| normalize_path(path))
}

/// Lexically collapse `.` and `..` components without requiring filesystem access.
fn normalize_path(path: &Path) -> PathBuf {
    let mut stack: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match stack.last() {
                Some(Component::Normal(_)) => {
                    stack.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => stack.push(component),
            },
            _ => stack.push(component),
        }
    }
    if stack.is_empty() {
        PathBuf::from(".")
    } else {
        stack.iter().collect()
    }
}

/// Compute a relative path from `base` to `target` when both share the same root/prefix.
fn relative_path(target: &Path, base: &Path) -> Option<PathBuf> {
    let target_parts: Vec<_> = target.components().collect();
    let base_parts: Vec<_> = base.components().collect();
    if target_parts.first() != base_parts.first()
        && matches!(
            target_parts.first(),
            Some(Component::Prefix(_) | Component::RootDir)
        )
    {
        return None;
    }
    let mut common = 0;
    while common < target_parts.len()
        && common < base_parts.len()
        && target_parts[common] == base_parts[common]
    {
        common += 1;
    }
    let mut rel = PathBuf::new();
    for part in &base_parts[common..] {
        if matches!(part, Component::Normal(_)) {
            rel.push("..");
        }
    }
    for part in &target_parts[common..] {
        rel.push(part.as_os_str());
    }
    Some(if rel.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        rel
    })
}

#[cfg(test)]
mod tests {
    use super::expand_markdown_includes;
    use tempfile::tempdir;

    #[test]
    fn expands_nested_includes_shifts_headings_and_rewrites_assets() {
        let dir = tempdir().unwrap();
        let ch1 = dir.path().join("chapters/ch1");
        let ch2 = dir.path().join("chapters/ch2");
        std::fs::create_dir_all(ch1.join("images")).unwrap();
        std::fs::create_dir_all(ch2.join("images")).unwrap();
        std::fs::create_dir_all(dir.path().join("shared")).unwrap();
        std::fs::write(ch1.join("images/fig.svg"), "<svg/>").unwrap();
        std::fs::write(ch1.join("images/diag.vsdx"), "vsdx").unwrap();
        std::fs::write(ch2.join("images/fig.svg"), "<svg/>").unwrap();
        std::fs::write(dir.path().join("shared/logo.svg"), "<svg/>").unwrap();

        std::fs::write(
            ch1.join("sub.md"),
            "---\ntitle: Ignored\n---\n\n# Subheading\n\n![Local](images/fig.svg){visio=\"images/diag.vsdx\"}\n",
        )
        .unwrap();
        std::fs::write(
            ch1.join("intro.md"),
            "---\nlang: zh-CN\n---\n\n# Intro\n\n![Shared](shared/logo.svg)\n\n[]{t=\"include\" src=\"sub.md\" heading-offset=\"1\"}\n",
        )
        .unwrap();
        std::fs::write(
            ch2.join("method.md"),
            "# Method\n\n![Second](images/fig.svg)\n\n```markdown\n[]{t=\"include\" path=\"missing.md\"}\n# Not a heading\n```\n",
        )
        .unwrap();

        let main = dir.path().join("thesis.md");
        let body = "\
[]{t=\"include\" path=\"chapters/ch1/intro.md\" heading-offset=\"1\"}
[]{t=\"include\" path=\"chapters/ch2/method.md\"}
[]{t=\"toc\" depth=\"3\"}
";
        let expanded = expand_markdown_includes(body, &main).unwrap();

        assert!(expanded.text.contains("## Intro"));
        assert!(expanded.text.contains("### Subheading"));
        assert!(expanded.text.contains("# Method"));
        assert!(expanded.text.contains("![Shared](shared/logo.svg)"));
        assert!(
            expanded
                .text
                .contains("![Local](chapters/ch1/images/fig.svg){visio=\"chapters/ch1/images/diag.vsdx\"}")
        );
        assert!(
            expanded
                .text
                .contains("![Second](chapters/ch2/images/fig.svg)")
        );
        assert!(
            expanded
                .text
                .contains("```markdown\n[]{t=\"include\" path=\"missing.md\"}\n# Not a heading\n```")
        );
        assert!(expanded.text.contains("[]{t=\"toc\" depth=\"3\"}"));
        assert_eq!(expanded.included_files.len(), 3);
    }

    #[test]
    fn rejects_include_cycles_and_missing_files() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        std::fs::write(&a, "[]{t=\"include\" path=\"b.md\"}\n").unwrap();
        std::fs::write(&b, "[]{t=\"include\" path=\"a.md\"}\n").unwrap();

        let cycle_err = expand_markdown_includes("[]{t=\"include\" path=\"b.md\"}\n", &a)
            .unwrap_err()
            .to_string();
        assert!(cycle_err.contains("Include cycle detected"));

        let missing_err = expand_markdown_includes("[]{t=\"include\" path=\"nope.md\"}\n", &a)
            .unwrap_err()
            .to_string();
        assert!(missing_err.contains("Included Markdown file not found"));
    }
}
