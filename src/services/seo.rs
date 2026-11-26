//! Pure-Rust SEO, OpenGraph / Twitter Card / JSON-LD (`schema.org/Event`) head enrichment,
//! `O(n)` Markdown-to-plain-text snippet extraction, `/robots.txt` & `/sitemap.xml` rendering,
//! and boot-cached `SpaShellTemplate` pre-splitting (Wave 3 Finding 17).
//!
//! Enforces:
//! - Zero `Content-Security-Policy` loosening (`<script type="application/ld+json">` is a
//!   non-executable data block under HTML Living Standard §4.12.1.1 & W3C CSP Level 3 §6.1.3).
//! - Zero `<script>` breakout: `serialize_safe_json_ld` escapes `<` (`\u003c`), `>` (`\u003e`),
//!   `&` (`\u0026`), `\u{2028}` (`\u2028`), and `\u{2029}` (`\u2029`).
//! - Zero HTML attribute / XML injection: `escape_html` and `escape_xml`.
//! - Zero `events.online_url` or PII disclosure (`ADR-022`): `VirtualLocation.url` always points
//!   to canonical `{frontend_url}/events/{pid}`.

use std::{path::Path, sync::Arc};

use loco_rs::{app::AppContext, environment::Environment};
use serde::Serialize;

use crate::{
    errors::AppError,
    models::events::{ActiveBannerSeoRow, PublicEventSeoRow, SitemapEventRow},
    settings::SeoSettings,
    views::common::rfc3339,
};

pub const SEO_START_MARKER: &str = "<!-- fcaj-seo:start -->";
pub const SEO_END_MARKER: &str = "<!-- fcaj-seo:end -->";
pub const META_DESCRIPTION_MAX_CHARS: usize = 160;
pub const JSON_LD_DESCRIPTION_MAX_CHARS: usize = 1000;

/// Embedded fallback SPA shell for `Development` and `Test` environments when neither
/// `frontend/dist/index.html` nor `frontend/index.html` is present on disk.
pub const FALLBACK_DEV_INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <!-- fcaj-seo:start -->
    <title>FCAJ Da Nang</title>
    <meta name="description" content="Events, registration, and tickets for AWS First Cloud AI Journey Da Nang." />
    <meta property="og:site_name" content="FCAJ Da Nang" />
    <meta property="og:locale" content="en_US" />
    <meta property="og:type" content="website" />
    <meta property="og:title" content="FCAJ Da Nang" />
    <meta property="og:description" content="Events, registration, and tickets for AWS First Cloud AI Journey Da Nang." />
    <meta name="twitter:card" content="summary" />
    <meta name="twitter:title" content="FCAJ Da Nang" />
    <meta name="twitter:description" content="Events, registration, and tickets for AWS First Cloud AI Journey Da Nang." />
    <!-- fcaj-seo:end -->
  </head>
  <body>
    <div id="root"></div>
    <script type="module" src="/src/main.tsx"></script>
  </body>
</html>
"#;

/// Pre-split SPA HTML shell cached in `ctx.shared_store` at boot (`Hooks::after_context`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaShellTemplate {
    /// Full unmodified HTML returned for `draft`, unknown, or invalid event IDs.
    default_html: Arc<str>,
    /// Everything in `index.html` before the replaceable SEO slot inside `<head>`.
    head_prefix: Arc<str>,
    /// Everything in `index.html` after the replaceable SEO slot (including Vite `/assets/*` tags and `</head><body>...`).
    head_suffix: Arc<str>,
}

impl SpaShellTemplate {
    /// Parse and pre-split an `index.html` document into `(default_html, head_prefix, head_suffix)`.
    ///
    /// # Errors
    /// Returns an error when `raw` does not contain a valid `<head>...</head>` block.
    pub fn from_html(raw: impl Into<String>) -> std::result::Result<Self, String> {
        let raw = raw.into();
        let lower = raw.to_ascii_lowercase();
        let head_open = lower
            .find("<head")
            .ok_or_else(|| "SPA shell HTML is missing <head>".to_string())?;
        let head_open_end_rel = raw[head_open..]
            .find('>')
            .ok_or_else(|| "SPA shell HTML has an unclosed <head> tag".to_string())?;
        let head_content_start = head_open + head_open_end_rel + 1;
        let head_close = lower
            .find("</head>")
            .ok_or_else(|| "SPA shell HTML is missing </head>".to_string())?;
        if head_content_start > head_close {
            return Err("SPA shell HTML has </head> before <head>".to_string());
        }

        // Primary path: locate `<!-- fcaj-seo:start -->` and `<!-- fcaj-seo:end -->` inside `<head>`.
        if let (Some(start), Some(end)) = (raw.find(SEO_START_MARKER), raw.find(SEO_END_MARKER)) {
            let end_after = end + SEO_END_MARKER.len();
            if start >= head_content_start && start < end && end_after <= head_close {
                let head_prefix: Arc<str> = Arc::from(&raw[..start]);
                let head_suffix: Arc<str> = Arc::from(&raw[end_after..]);
                let default_html: Arc<str> = Arc::from(raw.as_str());
                return Ok(Self {
                    default_html,
                    head_prefix,
                    head_suffix,
                });
            }
        }

        // Markerless fallback (defensive against HTML minifiers that strip comments):
        // Strip existing `<title>...</title>`, `<meta name="description">`, `og:*`, `twitter:*`,
        // and `<link rel="canonical">` inside `<head>`, then split before the first Vite asset tag.
        let inner_head = &raw[head_content_start..head_close];
        let cleaned_head = strip_replaceable_seo_tags_from_head(inner_head);
        let split_offset = find_first_asset_tag_offset(&cleaned_head);

        let mut prefix = String::with_capacity(head_content_start + split_offset + 1);
        prefix.push_str(&raw[..head_content_start]);
        prefix.push_str(&cleaned_head[..split_offset]);

        let mut suffix =
            String::with_capacity(cleaned_head.len() - split_offset + (raw.len() - head_close));
        suffix.push_str(&cleaned_head[split_offset..]);
        suffix.push_str(&raw[head_close..]);

        Ok(Self {
            default_html: Arc::from(raw.as_str()),
            head_prefix: Arc::from(prefix),
            head_suffix: Arc::from(suffix),
        })
    }

    /// Load the SPA shell at boot according to `ctx.environment` and `static_assets` middleware settings.
    ///
    /// # Errors
    /// Fails fast in `Production` (or when `static.enable && static.must_exist`) if the target HTML
    /// file cannot be read or lacks a valid `<head>...</head>`.
    pub fn load_for_boot(ctx: &AppContext) -> loco_rs::Result<Self> {
        let static_cfg = ctx.config.server.middlewares.static_assets.as_ref();
        let configured_path = static_cfg
            .map(|s| s.fallback.as_path())
            .unwrap_or_else(|| Path::new("frontend/dist/index.html"));
        let strict = ctx.environment == Environment::Production
            || static_cfg.is_some_and(|s| s.enable && s.must_exist);

        Self::load_from_paths(configured_path, Path::new("frontend/index.html"), strict)
            .map_err(loco_rs::Error::Message)
    }

    /// Internal loader parameterized for deterministic unit testing of strict vs non-strict boot policy.
    ///
    /// # Errors
    /// Returns an error string when strict loading fails or a present file is malformed.
    pub fn load_from_paths(
        primary_path: &Path,
        dev_fallback_path: &Path,
        strict: bool,
    ) -> std::result::Result<Self, String> {
        if strict {
            let html = std::fs::read_to_string(primary_path).map_err(|e| {
                format!(
                    "failed to read required SPA shell at `{}`: {e}",
                    primary_path.display()
                )
            })?;
            return Self::from_html(html);
        }

        for candidate in [primary_path, dev_fallback_path] {
            if let Ok(html) = std::fs::read_to_string(candidate) {
                return Self::from_html(html);
            }
        }
        Self::from_html(FALLBACK_DEV_INDEX_HTML)
    }

    /// Retrieve the boot-cached `Arc<SpaShellTemplate>` from `ctx.shared_store`, loading on demand if absent.
    ///
    /// # Errors
    /// Returns an error if loading fails.
    pub fn get_or_load(ctx: &AppContext) -> loco_rs::Result<Arc<Self>> {
        if let Some(cached) = ctx.shared_store.get::<Arc<Self>>() {
            return Ok(cached);
        }
        Self::load_for_boot(ctx).map(Arc::new)
    }

    /// Full unmodified HTML returned for `draft`, unknown, or invalid event UUIDs.
    #[must_use]
    pub fn default_html(&self) -> &str {
        &self.default_html
    }

    /// Splice a pre-escaped SEO head fragment into the template's SEO slot.
    #[must_use]
    pub fn render_with_head_block(&self, seo_block: &str) -> String {
        let mut out = String::with_capacity(
            self.head_prefix.len() + seo_block.len() + self.head_suffix.len(),
        );
        out.push_str(&self.head_prefix);
        out.push_str(seo_block);
        out.push_str(&self.head_suffix);
        out
    }
}

fn strip_replaceable_seo_tags_from_head(inner_head: &str) -> String {
    let mut current = inner_head.to_string();

    // 1. Strip any `<title...>...</title>` blocks.
    loop {
        let lower = current.to_ascii_lowercase();
        let Some(start) = lower.find("<title") else {
            break;
        };
        if let Some(end_rel) = lower[start..].find("</title>") {
            let end = start + end_rel + "</title>".len();
            current.replace_range(start..end, "");
        } else {
            break;
        }
    }

    // 2. Strip replaceable `<meta ...>` and `<link rel="canonical" ...>` tags.
    let mut out = String::with_capacity(current.len());
    let mut cursor = 0;
    while cursor < current.len() {
        let Some(tag_rel) = current[cursor..].find('<') else {
            out.push_str(&current[cursor..]);
            break;
        };
        let tag_start = cursor + tag_rel;
        out.push_str(&current[cursor..tag_start]);

        let Some(tag_end_rel) = current[tag_start..].find('>') else {
            out.push_str(&current[tag_start..]);
            break;
        };
        let tag_end = tag_start + tag_end_rel + 1;
        let tag_slice = &current[tag_start..tag_end];
        let tag_lower = tag_slice.to_ascii_lowercase();

        let is_replaceable_meta = tag_lower.starts_with("<meta")
            && (tag_lower.contains("name=\"description\"")
                || tag_lower.contains("name='description'")
                || tag_lower.contains("property=\"og:")
                || tag_lower.contains("property='og:")
                || tag_lower.contains("name=\"twitter:")
                || tag_lower.contains("name='twitter:"));
        let is_canonical_link = tag_lower.starts_with("<link")
            && (tag_lower.contains("rel=\"canonical\"") || tag_lower.contains("rel='canonical'"));

        if !is_replaceable_meta && !is_canonical_link {
            out.push_str(tag_slice);
        }
        cursor = tag_end;
    }

    out
}

fn find_first_asset_tag_offset(cleaned_head: &str) -> usize {
    let lower = cleaned_head.to_ascii_lowercase();
    let mut best = cleaned_head.len();
    for needle in [
        "<script",
        "<link rel=\"stylesheet\"",
        "<link rel='stylesheet'",
        "<link rel=\"modulepreload\"",
        "<link rel='modulepreload'",
        "<style",
    ] {
        if let Some(idx) = lower.find(needle) {
            if idx < best {
                best = idx;
            }
        }
    }
    best
}

/// Escape an HTML text node or quoted attribute value (`<title>`, `<meta content="...">`,
/// `<link href="...">`). Collapses `\r`, `\n`, `\t` into single spaces, strips other ASCII
/// control characters (`0x00..=0x1F`, `0x7F`), and escapes `&`, `<`, `>`, `"`, `'`.
#[must_use]
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    let mut pending_space = false;
    for ch in raw.chars() {
        match ch {
            '\r' | '\n' | '\t' => {
                pending_space = true;
            }
            c if c.is_ascii_control() => {}
            ' ' => {
                if !pending_space {
                    out.push(' ');
                }
            }
            other => {
                if pending_space {
                    if !out.ends_with(' ') && !out.is_empty() {
                        out.push(' ');
                    }
                    pending_space = false;
                }
                match other {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&#x27;"),
                    c => out.push(c),
                }
            }
        }
    }
    out
}

/// Escape an XML 1.0 text node or attribute value (`/sitemap.xml` `<loc>` and `<lastmod>`).
/// Strips XML 1.0 §2.2 forbidden / ASCII control characters (`0x00..=0x1F`, `0x7F`, `\u{FFFE}`,
/// `\u{FFFF}`) and escapes `&`, `<`, `>`, `"`, `'`.
#[must_use]
pub fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            c if c.is_ascii_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Serialize a typed value as JSON-LD with `<`, `>`, `&`, `\u{2028}`, and `\u{2029}` unicode-escaped
/// so `<script type="application/ld+json">` can never be broken out of via `</script>` or `<!--<script>`.
///
/// # Errors
/// Returns `AppError::Internal` if `serde_json::to_string` fails.
pub fn serialize_safe_json_ld<T: Serialize>(value: &T) -> Result<String, AppError> {
    let raw_json = serde_json::to_string(value)
        .map_err(|e| AppError::Internal(format!("failed to serialize JSON-LD: {e}")))?;
    let mut safe = String::with_capacity(raw_json.len() + 32);
    for ch in raw_json.chars() {
        match ch {
            '<' => safe.push_str("\\u003c"),
            '>' => safe.push_str("\\u003e"),
            '&' => safe.push_str("\\u0026"),
            '\u{2028}' => safe.push_str("\\u2028"),
            '\u{2029}' => safe.push_str("\\u2029"),
            c => safe.push(c),
        }
    }
    Ok(safe)
}

/// Single-pass `O(n)` Markdown-to-plain-text stripper with zero regex backtracking (§2.5.3).
///
/// Handles all CommonMark constructs supported by Plan 7's `SafeMarkdown`:
/// - Drops fenced code delimiter lines (` ``` ` / `~~~`) while keeping inner code text
/// - Strips ATX `#` heading prefixes/suffixes, leading `>` blockquote markers, `-`/`*`/`+`/`1.`/`1)` list prefixes
/// - Drops thematic-break-only lines (`---`, `***`, `___`)
/// - Replaces `![alt](url)` with `alt` and `[label](url)` with `label` (discarding raw URLs)
/// - Strips inline backticks and `**`/`__`/`*`/`_`/`~~` emphasis delimiters (preserving intra-word underscores like `event_participations`)
/// - Strips raw `<...>` HTML tag tokens and `<!--` / `-->` comment markers
/// - Collapses whitespace into single spaces.
#[must_use]
pub fn strip_markdown_to_plain_text(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(raw.len());
    let mut in_fence: Option<char> = None;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Check fenced code delimiter (` ``` ` or `~~~`).
        if let Some(fence_ch) = detect_fence_delimiter(trimmed) {
            match in_fence {
                None => {
                    in_fence = Some(fence_ch);
                    continue;
                }
                Some(active) if active == fence_ch => {
                    in_fence = None;
                    continue;
                }
                Some(_) => {}
            }
        }

        if in_fence.is_some() {
            append_collapsed_segment(&mut out, &strip_inline_html_tags_only(trimmed));
            continue;
        }

        let mut line = trimmed;

        // Strip leading blockquote markers (`>`).
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim_start();
        }
        if line.is_empty() || is_thematic_break_line(line) {
            continue;
        }

        // Strip ATX heading prefixes (`#`..`######`) and optional trailing `#`s.
        line = strip_atx_heading(line);

        // Strip unordered (`- `, `* `, `+ `) or ordered (`1. `, `1) `) list prefixes.
        line = strip_list_prefix(line);

        if line.is_empty() || is_thematic_break_line(line) {
            continue;
        }

        let inline_plain = strip_inline_markdown_line(line);
        append_collapsed_segment(&mut out, &inline_plain);
    }

    out
}

fn detect_fence_delimiter(trimmed: &str) -> Option<char> {
    for ch in ['`', '~'] {
        let count = trimmed.chars().take_while(|&c| c == ch).count();
        if count >= 3 {
            let rest = trimmed[count * ch.len_utf8()..].trim();
            if !rest.contains(ch) {
                return Some(ch);
            }
        }
    }
    None
}

fn is_thematic_break_line(trimmed: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0_usize;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') && (marker.is_none() || marker == Some(ch)) {
            marker = Some(ch);
            count += 1;
        } else {
            return false;
        }
    }
    count >= 3
}

fn strip_atx_heading(line: &str) -> &str {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let after = &line[hashes..];
        if after.is_empty() {
            return "";
        }
        if after.starts_with([' ', '\t']) {
            let mut body = after.trim();
            // Strip optional trailing `#` sequence preceded by whitespace.
            let trailing_hashes = body.bytes().rev().take_while(|&b| b == b'#').count();
            if trailing_hashes > 0 {
                let without_hashes = &body[..body.len() - trailing_hashes];
                if without_hashes.is_empty() || without_hashes.ends_with([' ', '\t']) {
                    body = without_hashes.trim_end();
                }
            }
            return body;
        }
    }
    line
}

fn strip_list_prefix(line: &str) -> &str {
    for prefix in ["- ", "* ", "+ ", "-\t", "*\t", "+\t"] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.trim_start();
        }
    }
    let digit_count = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digit_count) {
        let rest = &line[digit_count..];
        if let Some(after_punct) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) {
            if after_punct.starts_with([' ', '\t']) {
                return after_punct.trim_start();
            }
        }
    }
    line
}

fn strip_inline_html_tags_only(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if line[i..].starts_with("<!--") {
            i += 4;
            continue;
        }
        if line[i..].starts_with("-->") {
            i += 3;
            continue;
        }
        if bytes[i] == b'<' {
            if let Some(tag_end) = try_consume_html_tag(line, i) {
                i = tag_end;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        if !ch.is_ascii_control() {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out
}

fn try_consume_html_tag(line: &str, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let next = *bytes.get(start + 1)?;
    if !(next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?')) {
        return None;
    }
    let mut j = start + 2;
    while j < bytes.len() {
        match bytes[j] {
            b'>' => return Some(j + 1),
            b'<' => return None,
            _ => j += 1,
        }
    }
    None
}

fn find_inline_link(line: &str, open_bracket: usize) -> Option<(&str, usize)> {
    let bytes = line.as_bytes();
    let mut balance = 1_i32;
    let mut i = open_bracket + 1;
    let mut close_bracket = None;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => balance += 1,
            b']' => {
                balance -= 1;
                if balance == 0 {
                    close_bracket = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let close_bracket = close_bracket?;
    if bytes.get(close_bracket + 1).copied() != Some(b'(') {
        return None;
    }

    let mut paren_balance = 1_i32;
    let mut j = close_bracket + 2;
    while j < bytes.len() {
        match bytes[j] {
            b'(' => paren_balance += 1,
            b')' => {
                paren_balance -= 1;
                if paren_balance == 0 {
                    let label = &line[open_bracket + 1..close_bracket];
                    return Some((label, j + 1));
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

fn strip_inline_markdown_line(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut no_link_after: Option<usize> = None;

    while i < bytes.len() {
        // 1. HTML comment markers `<!--` and `-->`
        if line[i..].starts_with("<!--") {
            i += 4;
            continue;
        }
        if line[i..].starts_with("-->") {
            i += 3;
            continue;
        }

        // 2. Raw `<tag...>` or `</tag>` token
        if bytes[i] == b'<' {
            if let Some(tag_end) = try_consume_html_tag(line, i) {
                i = tag_end;
                continue;
            }
        }

        // 3. Markdown image `![alt](url)` -> `alt`
        if bytes[i] == b'!'
            && bytes.get(i + 1) == Some(&b'[')
            && no_link_after.is_none_or(|limit| i < limit)
        {
            if let Some((alt, end_idx)) = find_inline_link(line, i + 1) {
                out.push_str(&strip_inline_markdown_delimiters_only(alt));
                i = end_idx;
                continue;
            } else if line[i + 2..].find("](").is_none() {
                no_link_after = Some(i);
            }
        }

        // 4. Markdown link `[label](url)` -> `label`
        if bytes[i] == b'[' && no_link_after.is_none_or(|limit| i < limit) {
            if let Some((label, end_idx)) = find_inline_link(line, i) {
                out.push_str(&strip_inline_markdown_delimiters_only(label));
                i = end_idx;
                continue;
            } else if line[i + 1..].find("](").is_none() {
                no_link_after = Some(i);
            }
        }

        // 5. Inline code backticks `` ` ``, asterisk emphasis `*` / `**`, strikethrough `~~`
        if matches!(bytes[i], b'`' | b'*') {
            i += 1;
            continue;
        }
        if bytes[i] == b'~' && bytes.get(i + 1) == Some(&b'~') {
            while i < bytes.len() && bytes[i] == b'~' {
                i += 1;
            }
            continue;
        }

        // 6. Underscore emphasis `_` / `__` (preserve intra-word underscores like `event_participations`)
        if bytes[i] == b'_' {
            if bytes.get(i + 1) == Some(&b'_') {
                while i < bytes.len() && bytes[i] == b'_' {
                    i += 1;
                }
                continue;
            }
            let prev_alnum = line[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
            let next_alnum = line[i + 1..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
            if prev_alnum && next_alnum {
                out.push('_');
            }
            i += 1;
            continue;
        }

        let ch = line[i..].chars().next().unwrap_or(' ');
        if !ch.is_ascii_control() {
            out.push(ch);
        }
        i += ch.len_utf8();
    }

    out
}

fn strip_inline_markdown_delimiters_only(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if text[i..].starts_with("<!--") {
            i += 4;
            continue;
        }
        if text[i..].starts_with("-->") {
            i += 3;
            continue;
        }
        if bytes[i] == b'<' {
            if let Some(tag_end) = try_consume_html_tag(text, i) {
                i = tag_end;
                continue;
            }
        }
        if matches!(bytes[i], b'`' | b'*') {
            i += 1;
            continue;
        }
        if bytes[i] == b'~' && bytes.get(i + 1) == Some(&b'~') {
            while i < bytes.len() && bytes[i] == b'~' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'_' {
            if bytes.get(i + 1) == Some(&b'_') {
                while i < bytes.len() && bytes[i] == b'_' {
                    i += 1;
                }
                continue;
            }
            let prev_alnum = text[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
            let next_alnum = text[i + 1..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
            if prev_alnum && next_alnum {
                out.push('_');
            }
            i += 1;
            continue;
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        if !ch.is_ascii_control() {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out
}

fn append_collapsed_segment(out: &mut String, segment: &str) {
    for word in segment.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
}

/// Truncate a UTF-8 string cleanly on a `char` / word boundary to at most `max_chars` Unicode
/// scalar values, appending `…` (`U+2026`) when truncated.
#[must_use]
pub fn truncate_chars_cleanly(raw: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let total_chars = raw.chars().count();
    if total_chars <= max_chars {
        return raw.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }

    let budget = max_chars - 1;
    let mut cut_byte = raw.len();
    let mut last_space_byte: Option<usize> = None;
    let mut last_space_char_idx = 0_usize;

    for (char_idx, (byte_idx, ch)) in raw.char_indices().enumerate() {
        if char_idx == budget {
            cut_byte = byte_idx;
            break;
        }
        if ch == ' ' {
            last_space_byte = Some(byte_idx);
            last_space_char_idx = char_idx;
        }
    }

    let next_is_space = raw[cut_byte..].starts_with(' ');
    let slice_end = if next_is_space {
        cut_byte
    } else if let Some(space_byte) = last_space_byte {
        if budget.saturating_sub(last_space_char_idx) <= 24 && last_space_char_idx > 0 {
            space_byte
        } else {
            cut_byte
        }
    } else {
        cut_byte
    };

    let trimmed = raw[..slice_end].trim_end_matches([' ', ',', ';', '.', ':', '-', '—', '·', '\t']);
    let mut out = String::with_capacity(trimmed.len() + '…'.len_utf8());
    out.push_str(trimmed);
    out.push('…');
    out
}

/// Build the `<= 160`-character Vietnamese `<meta name="description">` / `og:description` snippet
/// for a public non-draft event (Finding 17 §2.5.4).
///
/// Format: `"{status_prefix}{vn_time} · {location_label} — {plain_description}"`, never exposing
/// `events.online_url`.
#[must_use]
pub fn build_event_meta_description(event: &PublicEventSeoRow) -> String {
    let vn_time = event
        .starts_at
        .with_timezone(&chrono_tz::Asia::Ho_Chi_Minh)
        .format("%d/%m/%Y %H:%M");
    let venue_clean = event
        .venue_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let location_label = match event.location_type.as_str() {
        "online" => "Online".to_string(),
        "hybrid" => match venue_clean {
            Some(v) => format!("{v} · Hybrid"),
            None => "Hybrid".to_string(),
        },
        _ => venue_clean.unwrap_or("In-person").to_string(),
    };

    let status_prefix = if event.status == "cancelled" {
        "[Canceled] "
    } else {
        ""
    };

    let plain_description = strip_markdown_to_plain_text(&event.description);
    let combined = if plain_description.is_empty() {
        format!("{status_prefix}{vn_time} · {location_label}")
    } else {
        format!("{status_prefix}{vn_time} · {location_label} — {plain_description}")
    };

    truncate_chars_cleanly(&combined, META_DESCRIPTION_MAX_CHARS)
}

#[derive(Debug, Clone, Serialize)]
struct EventJsonLd {
    #[serde(rename = "@context")]
    context: &'static str,
    #[serde(rename = "@type")]
    kind: &'static str,
    name: String,
    description: String,
    #[serde(rename = "startDate")]
    start_date: String,
    #[serde(rename = "endDate")]
    end_date: String,
    #[serde(rename = "eventStatus")]
    event_status: &'static str,
    #[serde(rename = "eventAttendanceMode")]
    event_attendance_mode: &'static str,
    location: EventJsonLdLocation,
    url: String,
    organizer: EventJsonLdOrganizer,
    #[serde(rename = "maximumAttendeeCapacity")]
    maximum_attendee_capacity: i32,
    #[serde(rename = "isAccessibleForFree")]
    is_accessible_for_free: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
enum EventJsonLdLocation {
    Place(EventJsonLdPlace),
    Virtual(EventJsonLdVirtualLocation),
    Mixed(Vec<EventJsonLdLocationItem>),
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
enum EventJsonLdLocationItem {
    Place(EventJsonLdPlace),
    Virtual(EventJsonLdVirtualLocation),
}

#[derive(Debug, Clone, Serialize)]
struct EventJsonLdPlace {
    #[serde(rename = "@type")]
    kind: &'static str,
    name: String,
    address: String,
}

#[derive(Debug, Clone, Serialize)]
struct EventJsonLdVirtualLocation {
    #[serde(rename = "@type")]
    kind: &'static str,
    url: String,
}

#[derive(Debug, Clone, Serialize)]
struct EventJsonLdOrganizer {
    #[serde(rename = "@type")]
    kind: &'static str,
    name: String,
    url: String,
}

fn clean_single_line_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for word in raw
        .chars()
        .map(|c| if c.is_ascii_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Render the enriched SPA HTML shell for a public non-draft event (`GET /events/{event_id}`, §3.3).
///
/// # Errors
/// Returns `AppError::Internal` if JSON-LD serialization fails.
pub fn render_event_shell(
    template: &SpaShellTemplate,
    frontend_url: &str,
    seo: &SeoSettings,
    event: &PublicEventSeoRow,
    banner: Option<&ActiveBannerSeoRow>,
) -> Result<String, AppError> {
    let base_url = frontend_url
        .chars()
        .filter(|c| !c.is_ascii_control())
        .collect::<String>();
    let base_url = base_url.trim().trim_end_matches('/');
    let canonical_url = format!("{base_url}/events/{}", event.pid);

    let site_name = clean_single_line_text(&seo.site_name);
    let clean_title = clean_single_line_text(&event.title);
    let page_title = if event.status == "cancelled" {
        format!("[Canceled] {clean_title} — {site_name}")
    } else {
        format!("{clean_title} — {site_name}")
    };

    let meta_description = build_event_meta_description(event);
    let plain_description = truncate_chars_cleanly(
        &strip_markdown_to_plain_text(&event.description),
        JSON_LD_DESCRIPTION_MAX_CHARS,
    );

    let escaped_page_title = escape_html(&page_title);
    let escaped_event_title = escape_html(&clean_title);
    let escaped_meta_description = escape_html(&meta_description);
    let escaped_canonical_url = escape_html(&canonical_url);
    let escaped_site_name = escape_html(&site_name);

    let banner_url =
        banner.map(|b| format!("{base_url}/api/v1/events/{}/banner/{}", event.pid, b.pid));

    let place_for_event = || {
        let name = event
            .venue_name
            .as_deref()
            .map(clean_single_line_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "In-person".to_string());
        let address = event
            .venue_address
            .as_deref()
            .map(clean_single_line_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.clone());
        EventJsonLdPlace {
            kind: "Place",
            name,
            address,
        }
    };

    let (attendance_mode, location) = match event.location_type.as_str() {
        "online" => (
            "https://schema.org/OnlineEventAttendanceMode",
            EventJsonLdLocation::Virtual(EventJsonLdVirtualLocation {
                kind: "VirtualLocation",
                url: canonical_url.clone(),
            }),
        ),
        "hybrid" => (
            "https://schema.org/MixedEventAttendanceMode",
            EventJsonLdLocation::Mixed(vec![
                EventJsonLdLocationItem::Place(place_for_event()),
                EventJsonLdLocationItem::Virtual(EventJsonLdVirtualLocation {
                    kind: "VirtualLocation",
                    url: canonical_url.clone(),
                }),
            ]),
        ),
        _ => (
            "https://schema.org/OfflineEventAttendanceMode",
            EventJsonLdLocation::Place(place_for_event()),
        ),
    };

    let event_status = if event.status == "cancelled" {
        "https://schema.org/EventCancelled"
    } else {
        "https://schema.org/EventScheduled"
    };

    let json_ld = EventJsonLd {
        context: "https://schema.org",
        kind: "Event",
        name: clean_title,
        description: plain_description,
        start_date: rfc3339(event.starts_at),
        end_date: rfc3339(event.ends_at),
        event_status,
        event_attendance_mode: attendance_mode,
        location,
        url: canonical_url,
        organizer: EventJsonLdOrganizer {
            kind: "Organization",
            name: site_name,
            url: base_url.to_string(),
        },
        maximum_attendee_capacity: event.capacity,
        is_accessible_for_free: true,
        image: banner_url.clone().map(|u| vec![u]),
    };

    let safe_json_ld = serialize_safe_json_ld(&json_ld)?;

    let mut head_block = String::with_capacity(1536);
    head_block.push_str(&format!("<title>{escaped_page_title}</title>\n"));
    head_block.push_str(&format!(
        "    <meta name=\"description\" content=\"{escaped_meta_description}\" />\n"
    ));
    head_block.push_str(&format!(
        "    <link rel=\"canonical\" href=\"{escaped_canonical_url}\" />\n"
    ));
    head_block.push_str(&format!(
        "    <meta property=\"og:site_name\" content=\"{escaped_site_name}\" />\n"
    ));
    head_block.push_str("    <meta property=\"og:locale\" content=\"en_US\" />\n");
    head_block.push_str("    <meta property=\"og:type\" content=\"website\" />\n");
    head_block.push_str(&format!(
        "    <meta property=\"og:title\" content=\"{escaped_page_title}\" />\n"
    ));
    head_block.push_str(&format!(
        "    <meta property=\"og:description\" content=\"{escaped_meta_description}\" />\n"
    ));
    head_block.push_str(&format!(
        "    <meta property=\"og:url\" content=\"{escaped_canonical_url}\" />\n"
    ));

    if let (Some(b), Some(b_url)) = (banner, banner_url.as_deref()) {
        let escaped_banner_url = escape_html(b_url);
        let escaped_content_type = escape_html(&b.content_type);
        head_block.push_str(&format!(
            "    <meta property=\"og:image\" content=\"{escaped_banner_url}\" />\n"
        ));
        head_block.push_str(&format!(
            "    <meta property=\"og:image:type\" content=\"{escaped_content_type}\" />\n"
        ));
        head_block.push_str(&format!(
            "    <meta property=\"og:image:width\" content=\"{}\" />\n",
            b.width
        ));
        head_block.push_str(&format!(
            "    <meta property=\"og:image:height\" content=\"{}\" />\n",
            b.height
        ));
        head_block.push_str(&format!(
            "    <meta property=\"og:image:alt\" content=\"{escaped_event_title}\" />\n"
        ));
        head_block.push_str("    <meta name=\"twitter:card\" content=\"summary_large_image\" />\n");
        head_block.push_str(&format!(
            "    <meta name=\"twitter:image\" content=\"{escaped_banner_url}\" />\n"
        ));
    } else {
        head_block.push_str("    <meta name=\"twitter:card\" content=\"summary\" />\n");
    }

    head_block.push_str(&format!(
        "    <meta name=\"twitter:title\" content=\"{escaped_page_title}\" />\n"
    ));
    head_block.push_str(&format!(
        "    <meta name=\"twitter:description\" content=\"{escaped_meta_description}\" />\n"
    ));
    head_block.push_str(&format!(
        "    <script type=\"application/ld+json\">{safe_json_ld}</script>"
    ));

    Ok(template.render_with_head_block(&head_block))
}

/// Render `GET /robots.txt` (§3.1).
#[must_use]
pub fn render_robots_txt(frontend_url: &str) -> String {
    let base = frontend_url
        .chars()
        .filter(|c| !c.is_ascii_control())
        .collect::<String>();
    let base = base.trim().trim_end_matches('/');
    format!(
        "User-agent: *\n\
         Allow: /\n\
         Allow: /api/v1/events/*/banner/\n\
         Allow: /api/v1/speakers/*/avatar/\n\
         Disallow: /api/\n\
         Disallow: /admin/\n\
         Disallow: /me/\n\
         Disallow: /settings/\n\
         Disallow: /verify-email\n\
         Disallow: /reset-password\n\
         Disallow: /forgot-password\n\
         Disallow: /unsubscribe\n\
         Disallow: /account-suspended\n\
         Disallow: /certificates/\n\
         \n\
         Sitemap: {base}/sitemap.xml\n"
    )
}

/// Render `GET /sitemap.xml` (§3.2).
#[must_use]
pub fn render_sitemap_xml(frontend_url: &str, events: &[SitemapEventRow]) -> String {
    let base = frontend_url
        .chars()
        .filter(|c| !c.is_ascii_control())
        .collect::<String>();
    let base = base.trim().trim_end_matches('/');
    let escaped_home_loc = escape_xml(&format!("{base}/"));
    let escaped_events_loc = escape_xml(&format!("{base}/events"));
    let escaped_privacy_loc = escape_xml(&format!("{base}/privacy"));
    let escaped_terms_loc = escape_xml(&format!("{base}/terms"));
    let max_updated = events.iter().map(|e| e.updated_at).max();

    let mut xml = String::with_capacity(512 + events.len() * 160);
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for loc in [
        &escaped_home_loc,
        &escaped_events_loc,
        &escaped_privacy_loc,
        &escaped_terms_loc,
    ] {
        xml.push_str("  <url>\n");
        xml.push_str(&format!("    <loc>{loc}</loc>\n"));
        if let Some(latest) = max_updated {
            let escaped_lastmod = escape_xml(&rfc3339(latest));
            xml.push_str(&format!("    <lastmod>{escaped_lastmod}</lastmod>\n"));
        }
        xml.push_str("  </url>\n");
    }

    for ev in events {
        let loc = escape_xml(&format!("{base}/events/{}", ev.pid));
        let lastmod = escape_xml(&rfc3339(ev.updated_at));
        xml.push_str("  <url>\n");
        xml.push_str(&format!("    <loc>{loc}</loc>\n"));
        xml.push_str(&format!("    <lastmod>{lastmod}</lastmod>\n"));
        xml.push_str("  </url>\n");
    }

    xml.push_str("</urlset>\n");
    xml
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, TimeZone, Utc};
    use serde_json::Value;
    use uuid::Uuid;

    use super::*;

    fn sample_seo_event(status: &str, location_type: &str) -> PublicEventSeoRow {
        // 2026-12-20 02:00:00Z == 2026-12-20 09:00:00+07:00 (Asia/Ho_Chi_Minh)
        let starts = Utc
            .with_ymd_and_hms(2026, 12, 20, 2, 0, 0)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(0).unwrap());
        let ends = Utc
            .with_ymd_and_hms(2026, 12, 20, 5, 30, 0)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(0).unwrap());
        PublicEventSeoRow {
            id: 101,
            pid: Uuid::parse_str("a1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d").unwrap(),
            title: "Rust & PostgreSQL Deep Dive".to_string(),
            description: "Chia sẻ kỹ thuật chuyên sâu tại Đà Nẵng.".to_string(),
            starts_at: starts,
            ends_at: ends,
            timezone: "Asia/Ho_Chi_Minh".to_string(),
            location_type: location_type.to_string(),
            venue_name: Some("Hội trường FPT".to_string()),
            venue_address: Some("Khu đô thị FPT City, Đà Nẵng".to_string()),
            capacity: 120,
            status: status.to_string(),
            updated_at: starts,
        }
    }

    #[test]
    fn strip_markdown_and_build_meta_description_handle_commonmark_vietnamese_utf8_and_timezones() {
        let md = "\
# Tiêu đề chính ##
### Mục 1: Tổng quan

> Trích dẫn **quan trọng** về *hiệu năng*, _kiến trúc_, __bảo mật__, ~~cũ~~ và bảng `event_participations`.

- Mục danh sách 1 kèm [Tài liệu FCAJ](https://events.example.com/docs(v1))
* Mục danh sách 2 kèm ![Ảnh minh họa](https://events.example.com/banner.webp)
1. Bước một
2) Bước hai

---

```rust
let pool = connect();
```

Đoạn văn có thẻ <b>HTML</b> và <script>evil()</script> bị loại bỏ.";

        let plain = strip_markdown_to_plain_text(md);
        assert_eq!(
            plain,
            "Tiêu đề chính Mục 1: Tổng quan Trích dẫn quan trọng về hiệu năng, kiến trúc, bảo mật, cũ và bảng event_participations. Mục danh sách 1 kèm Tài liệu FCAJ Mục danh sách 2 kèm Ảnh minh họa Bước một Bước hai let pool = connect(); Đoạn văn có thẻ HTML và evil() bị loại bỏ."
        );
        assert!(!plain.contains("https://"));
        assert!(!plain.contains("```"));
        assert!(!plain.contains("<b>"));
        assert!(!plain.contains("<script>"));

        let mut ev = sample_seo_event("published", "hybrid");
        ev.description = format!(
            "{md} {}",
            "Đặc biệt tối ưu hóa hệ thống phân tán tiếng Việt.".repeat(6)
        );
        let desc = build_event_meta_description(&ev);
        assert!(
            desc.starts_with("20/12/2026 09:00 · Hội trường FPT · Hybrid — Tiêu đề chính"),
            "unexpected description prefix: {desc}"
        );
        assert!(
            desc.chars().count() <= META_DESCRIPTION_MAX_CHARS,
            "meta description exceeded 160 chars ({}): {desc}",
            desc.chars().count()
        );
        assert!(desc.ends_with('…'));
        assert!(!desc.contains('\u{FFFD}'));

        // Cancelled online event prepends `[Canceled] ` and uses `Online`.
        let cancelled_online = sample_seo_event("cancelled", "online");
        let cancelled_desc = build_event_meta_description(&cancelled_online);
        assert_eq!(
            cancelled_desc,
            "[Canceled] 20/12/2026 09:00 · Online — Chia sẻ kỹ thuật chuyên sâu tại Đà Nẵng."
        );
    }

    #[test]
    fn adversarial_xss_script_breakout_and_sentinel_vs_markerless_template_replacement() {
        let mut ev = sample_seo_event("published", "in_person");
        ev.title = "</script><script>alert(1)</script>\"'&\u{2028}\u{2029}".to_string();
        ev.description = "<!--<script>evil()</script>--> & **bold**".to_string();
        ev.venue_name = Some("Room </script><b>1</b>".to_string());

        let seo = SeoSettings::default();
        let banner = ActiveBannerSeoRow {
            pid: Uuid::parse_str("11111111-2222-4333-8444-555555555555").unwrap(),
            width: 1280,
            height: 720,
            content_type: "image/webp".to_string(),
        };

        // 1. Sentinel-wrapped template
        let sentinel_html = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <!-- fcaj-seo:start -->
    <title>FCAJ Da Nang</title>
    <meta name="description" content="Default desc" />
    <meta property="og:title" content="Default OG" />
    <!-- fcaj-seo:end -->
    <script type="module" crossorigin src="/assets/index-hash.js"></script>
    <link rel="stylesheet" crossorigin href="/assets/index-hash.css" />
  </head>
  <body><div id="root"></div></body>
</html>"#;
        let tpl = SpaShellTemplate::from_html(sentinel_html).expect("valid template");
        let rendered = render_event_shell(
            &tpl,
            "https://events.example.com/",
            &seo,
            &ev,
            Some(&banner),
        )
        .expect("render event shell");

        assert_eq!(rendered.matches("<title>").count(), 1);
        assert_eq!(rendered.matches("og:title").count(), 1);
        assert!(!rendered.contains("Default desc"));
        assert!(!rendered.contains("Default OG"));
        assert!(rendered.contains(
            r#"<script type="module" crossorigin src="/assets/index-hash.js"></script>"#
        ));
        assert!(rendered
            .contains(r#"<link rel="stylesheet" crossorigin href="/assets/index-hash.css" />"#));
        assert!(rendered.contains(
            "<title>&lt;/script&gt;&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#x27;&amp;"
        ));

        // Extract JSON-LD block and verify zero raw `<`, `>`, `&`, U+2028, or U+2029 inside it.
        let ld_prefix = r#"<script type="application/ld+json">"#;
        let ld_start = rendered.find(ld_prefix).expect("json-ld tag") + ld_prefix.len();
        let ld_end = rendered[ld_start..]
            .find("</script>")
            .expect("json-ld close")
            + ld_start;
        let raw_ld = &rendered[ld_start..ld_end];
        assert!(!raw_ld.contains('<'), "unescaped `<` in JSON-LD: {raw_ld}");
        assert!(!raw_ld.contains('>'), "unescaped `>` in JSON-LD: {raw_ld}");
        assert!(!raw_ld.contains('&'), "unescaped `&` in JSON-LD: {raw_ld}");
        assert!(!raw_ld.contains('\u{2028}'));
        assert!(!raw_ld.contains('\u{2029}'));

        let parsed_ld: Value = serde_json::from_str(raw_ld).expect("valid RFC 8259 JSON-LD");
        assert_eq!(parsed_ld["@context"], "https://schema.org");
        assert_eq!(parsed_ld["@type"], "Event");
        assert_eq!(parsed_ld["name"], "</script><script>alert(1)</script>\"'&");
        // Directly verify serialize_safe_json_ld escapes U+2028 / U+2029 too (clean_single_line_text normalizes Unicode whitespace).
        let direct_ld = serialize_safe_json_ld(&serde_json::json!({
            "payload": "</script><script>alert(1)</script>\"'&\u{2028}\u{2029}"
        }))
        .expect("serialize_safe_json_ld");
        assert!(!direct_ld.contains('<'));
        assert!(!direct_ld.contains('>'));
        assert!(!direct_ld.contains('&'));
        assert!(!direct_ld.contains('\u{2028}'));
        assert!(!direct_ld.contains('\u{2029}'));
        assert!(direct_ld.contains(r"\u003c/script\u003e"));
        assert!(direct_ld.contains(r"\u0026"));
        assert!(direct_ld.contains(r"\u2028"));
        assert!(direct_ld.contains(r"\u2029"));
        let roundtrip: Value = serde_json::from_str(&direct_ld).expect("roundtrip JSON-LD");
        assert_eq!(
            roundtrip["payload"],
            "</script><script>alert(1)</script>\"'&\u{2028}\u{2029}"
        );
        assert_eq!(
            parsed_ld["image"][0],
            format!(
                "https://events.example.com/api/v1/events/{}/banner/{}",
                ev.pid, banner.pid
            )
        );

        // 2. Markerless template (comments stripped by external minifier)
        let markerless_html = r#"<!doctype html><html lang="vi"><head><meta charset="UTF-8"><title>FCAJ DN</title><meta name="description" content="Old"><meta property="og:title" content="Old"><meta name="twitter:card" content="summary"><link rel="canonical" href="https://old.example.com"><script type="module" crossorigin src="/assets/index-hash.js"></script><link rel="stylesheet" crossorigin href="/assets/index-hash.css"></head><body><div id="root"></div></body></html>"#;
        let markerless_tpl =
            SpaShellTemplate::from_html(markerless_html).expect("markerless template");
        let rendered_markerless = render_event_shell(
            &markerless_tpl,
            "https://events.example.com",
            &seo,
            &ev,
            None,
        )
        .expect("render markerless");
        assert_eq!(rendered_markerless.matches("<title>").count(), 1);
        assert_eq!(rendered_markerless.matches("og:title").count(), 1);
        assert_eq!(rendered_markerless.matches("twitter:card").count(), 1);
        assert_eq!(rendered_markerless.matches("rel=\"canonical\"").count(), 1);
        assert!(!rendered_markerless.contains("FCAJ DN"));
        assert!(!rendered_markerless.contains("og:image"));
        assert!(rendered_markerless.contains(r#"<meta name="twitter:card" content="summary" />"#));
        assert!(rendered_markerless.contains(
            r#"<script type="module" crossorigin src="/assets/index-hash.js"></script>"#
        ));
    }

    #[test]
    fn strict_vs_dev_boot_loading_and_robots_sitemap_xml_escaping() {
        let missing_primary = Path::new("nonexistent/dist/index.html");
        let missing_fallback = Path::new("nonexistent/index.html");
        assert!(
            SpaShellTemplate::load_from_paths(missing_primary, missing_fallback, true).is_err(),
            "strict mode must fail when dist/index.html is missing"
        );
        let dev_tpl = SpaShellTemplate::load_from_paths(missing_primary, missing_fallback, false)
            .expect("non-strict mode falls back to embedded dev HTML");
        assert!(dev_tpl.default_html().contains("<div id=\"root\"></div>"));

        let robots = render_robots_txt("https://events.example.com/");
        assert!(robots.contains(
            "Allow: /api/v1/events/*/banner/\nAllow: /api/v1/speakers/*/avatar/\nDisallow: /api/\n"
        ));
        assert!(robots.contains("Sitemap: https://events.example.com/sitemap.xml\n"));

        let t1 = Utc
            .with_ymd_and_hms(2026, 11, 18, 8, 0, 0)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(0).unwrap());
        let t2 = Utc
            .with_ymd_and_hms(2026, 11, 18, 12, 30, 0)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(0).unwrap());
        let rows = vec![
            SitemapEventRow {
                pid: Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap(),
                updated_at: t1,
            },
            SitemapEventRow {
                pid: Uuid::parse_str("22222222-2222-4222-8222-222222222222").unwrap(),
                updated_at: t2,
            },
        ];
        let xml = render_sitemap_xml(
            "https://events.example.com/?a=1&b=\"2\"'<3>\u{0007}/",
            &rows,
        );
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("&amp;b=&quot;2&quot;&apos;&lt;3&gt;/</loc>"));
        assert!(xml.contains("&amp;b=&quot;2&quot;&apos;&lt;3&gt;/events</loc>"));
        assert!(xml.contains("&amp;b=&quot;2&quot;&apos;&lt;3&gt;/privacy</loc>"));
        assert!(xml.contains("&amp;b=&quot;2&quot;&apos;&lt;3&gt;/terms</loc>"));
        assert!(xml.contains("<lastmod>2026-11-18T12:30:00Z</lastmod>"));
        assert!(!xml.contains('\u{0007}'));
    }
}
