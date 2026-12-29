//! Bottom response panel with status line, format-aware body / Raw / Headers / Test Results tabs and code body.

use std::borrow::Cow;
use std::path::PathBuf;

use anomaly_rune_ui::{Callout, EmptyState, Paint, SurfaceLevel, Tone, surface};
use rune::{Color, El, FileDialogOptions, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{CodeView, IconButtonVariant, TextInput};
use rune_theme_opencode::icons;
use serde_json::Value;

use crate::state::{PostmanState, ResponseTab, ResponseView};
use crate::ui::{PRIMARY_KEY, hairline, icon_btn, status_tone};

/// Cap rendered code lines so a 64 KiB single-line-per-char body cannot stall a frame.
const MAX_BODY_LINES: usize = 1500;

fn save_response(source: PathBuf, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Save response body".to_owned(),
        file_name: Some("response.bin".to_owned()),
        ..FileDialogOptions::default()
    };
    tx.save_file(options, move |_s: &mut PostmanState, result, _tx| {
        if let Ok(Some(dest)) = result {
            std::fs::copy(&source, &dest).ok();
        }
    });
}

fn save_response_text(text: String, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Save response body".to_owned(),
        file_name: Some("response.txt".to_owned()),
        ..FileDialogOptions::default()
    };
    tx.save_file(options, move |_s: &mut PostmanState, result, _tx| {
        if let Ok(Some(dest)) = result {
            std::fs::write(&dest, text.as_bytes()).ok();
        }
    });
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.2} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Extracts the MIME type (without parameters such as charset) from the response headers.
fn response_content_type(response: &ResponseView) -> Option<String> {
    response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .and_then(|(_, value)| value.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
}

/// Body format detected from the response Content-Type header (or sniffed from the body).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BodyFormat {
    Json,
    Xml,
    Html,
    Text,
}

impl BodyFormat {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Xml => "XML",
            Self::Html => "HTML",
            Self::Text => "Text",
        }
    }

    const fn is_structured(self) -> bool {
        !matches!(self, Self::Text)
    }

    const fn language(self) -> Option<&'static str> {
        match self {
            Self::Json => Some("json"),
            Self::Xml => Some("xml"),
            Self::Html => Some("html"),
            Self::Text => None,
        }
    }
}

fn detect_body_format(response: &ResponseView, body: &str) -> BodyFormat {
    if let Some(ct) = response_content_type(response) {
        // Check html before xml so application/xhtml+xml is treated as HTML.
        if ct.contains("html") {
            return BodyFormat::Html;
        }
        if ct.contains("json") {
            return BodyFormat::Json;
        }
        if ct.contains("xml") {
            return BodyFormat::Xml;
        }
    }
    sniff_body_format(body)
}

/// Sniffs a body's language from its leading characters when no Content-Type is available.
pub(crate) fn detect_body_language(body: &str) -> Option<&'static str> {
    sniff_body_format(body).language()
}

fn sniff_body_format(body: &str) -> BodyFormat {
    let trimmed = body.trim_start();
    if trimmed.starts_with(['{', '[']) {
        return BodyFormat::Json;
    }
    if trimmed.starts_with('<') {
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("<!doctype html")
            || lower.starts_with("<html")
            || lower.starts_with("<head")
            || lower.starts_with("<body")
        {
            return BodyFormat::Html;
        }
        if matches!(
            trimmed.as_bytes().get(1),
            Some(b'a'..=b'z' | b'A'..=b'Z' | b'?' | b'!')
        ) {
            return BodyFormat::Xml;
        }
    }
    BodyFormat::Text
}

fn format_body(body: &str, format: BodyFormat, pretty: bool) -> String {
    if !pretty || !format.is_structured() {
        return body.to_owned();
    }
    match format {
        BodyFormat::Json => pretty_json(body),
        BodyFormat::Xml => pretty_markup(body, false),
        BodyFormat::Html => pretty_markup(body, true),
        BodyFormat::Text => body.to_owned(),
    }
}

fn pretty_json(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| body.to_owned())
}

const HTML_VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

#[derive(Debug)]
enum MarkupToken<'a> {
    Declaration(&'a str),
    Comment(&'a str),
    CData(&'a str),
    Start {
        name: &'a str,
        raw: &'a str,
        self_closing: bool,
    },
    End {
        name: &'a str,
        raw: &'a str,
    },
    Text(&'a str),
}

fn tokenize_markup(input: &str, html: bool) -> Vec<MarkupToken<'_>> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if i > text_start {
            tokens.push(MarkupToken::Text(&input[text_start..i]));
        }
        let start = i;
        if input[i..].starts_with("<!--") {
            if let Some(rel) = input[i + 4..].find("-->") {
                let end = i + 4 + rel + 3;
                tokens.push(MarkupToken::Comment(&input[start..end]));
                i = end;
                text_start = i;
                continue;
            }
            tokens.push(MarkupToken::Text(&input[start..]));
            break;
        }
        if input[i..].starts_with("<![CDATA[") {
            if let Some(rel) = input[i + 9..].find("]]>") {
                let end = i + 9 + rel + 3;
                tokens.push(MarkupToken::CData(&input[start..end]));
                i = end;
                text_start = i;
                continue;
            }
            tokens.push(MarkupToken::Text(&input[start..]));
            break;
        }
        let mut j = i + 1;
        let mut quote = None::<u8>;
        let mut bracket_depth = 0usize;
        while j < bytes.len() {
            let b = bytes[j];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else if matches!(b, b'"' | b'\'') {
                quote = Some(b);
            } else if b == b'[' {
                bracket_depth += 1;
            } else if b == b']' {
                bracket_depth = bracket_depth.saturating_sub(1);
            } else if b == b'>' && bracket_depth == 0 {
                break;
            }
            j += 1;
        }
        if j >= bytes.len() {
            tokens.push(MarkupToken::Text(&input[start..]));
            break;
        }
        let end = j + 1;
        let raw = &input[start..end];
        let inner = input[start + 1..j].trim();
        if inner.starts_with('?') || inner.starts_with("!DOCTYPE") || inner.starts_with("!doctype")
        {
            tokens.push(MarkupToken::Declaration(raw));
        } else if let Some(name_part) = inner.strip_prefix('/') {
            let name = name_part
                .split(|c: char| c.is_ascii_whitespace() || c == '>')
                .next()
                .unwrap_or("");
            if name.is_empty() {
                tokens.push(MarkupToken::Text(raw));
            } else {
                tokens.push(MarkupToken::End { name, raw });
            }
        } else {
            let body = inner.strip_suffix('/').map(str::trim).unwrap_or(inner);
            let name = body
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            if name.is_empty() {
                tokens.push(MarkupToken::Text(raw));
            } else {
                let self_closing = inner.ends_with('/')
                    || (html
                        && HTML_VOID_ELEMENTS
                            .iter()
                            .any(|void| void.eq_ignore_ascii_case(name)));
                tokens.push(MarkupToken::Start {
                    name,
                    raw,
                    self_closing,
                });
            }
        }
        i = end;
        text_start = i;
    }
    if text_start < bytes.len() {
        tokens.push(MarkupToken::Text(&input[text_start..]));
    }
    tokens
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("  ");
    }
}

fn start_markup_line(out: &mut String, indent: usize) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    push_indent(out, indent);
}

/// Indents XML/HTML markup with two spaces per level, keeping leaf text inline.
fn pretty_markup(input: &str, html: bool) -> String {
    let tokens = tokenize_markup(input, html);
    let mut out = String::new();
    let mut indent = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            MarkupToken::Text(t) => {
                let t = t.trim();
                if !t.is_empty() {
                    if out.is_empty() || out.ends_with('\n') {
                        push_indent(&mut out, indent);
                    }
                    out.push_str(t);
                }
                i += 1;
            }
            MarkupToken::Declaration(raw) | MarkupToken::Comment(raw) => {
                start_markup_line(&mut out, indent);
                out.push_str(raw);
                out.push('\n');
                i += 1;
            }
            MarkupToken::CData(raw) => {
                if out.is_empty() || out.ends_with('\n') {
                    push_indent(&mut out, indent);
                }
                out.push_str(raw);
                i += 1;
            }
            MarkupToken::Start {
                raw,
                self_closing: true,
                ..
            } => {
                start_markup_line(&mut out, indent);
                out.push_str(raw);
                out.push('\n');
                i += 1;
            }
            MarkupToken::Start { name, raw, .. } => {
                let mut j = i + 1;
                let mut inline = String::new();
                while j < tokens.len()
                    && matches!(tokens[j], MarkupToken::Text(_) | MarkupToken::CData(_))
                {
                    match &tokens[j] {
                        MarkupToken::Text(t) => inline.push_str(t.trim()),
                        MarkupToken::CData(c) => inline.push_str(c),
                        _ => unreachable!(),
                    }
                    j += 1;
                }
                let matches_end = tokens.get(j).is_some_and(|token| match token {
                    MarkupToken::End {
                        name: end_name,
                        raw: end_raw,
                    } if if html {
                        end_name.eq_ignore_ascii_case(name)
                    } else {
                        end_name == name
                    } =>
                    {
                        inline.push_str(end_raw);
                        true
                    }
                    _ => false,
                });
                if matches_end && !inline.is_empty() {
                    start_markup_line(&mut out, indent);
                    out.push_str(raw);
                    out.push_str(&inline);
                    out.push('\n');
                    i = j + 1;
                } else {
                    start_markup_line(&mut out, indent);
                    out.push_str(raw);
                    out.push('\n');
                    indent += 1;
                    i += 1;
                }
            }
            MarkupToken::End { raw, .. } => {
                indent = indent.saturating_sub(1);
                start_markup_line(&mut out, indent);
                out.push_str(raw);
                out.push('\n');
                i += 1;
            }
        }
    }
    let result = out.trim_end_matches('\n');
    if result.is_empty() {
        input.to_owned()
    } else {
        result.to_owned()
    }
}

/// Renders a single response header row.
fn response_header_row(index: usize, (name, value): &(String, String), p: Paint) -> El {
    row()
        .key(format!("response-header-row-{index}"))
        .w_full()
        .px(12.0)
        .py(3.0)
        .gap(8.0)
        .center_y()
        .child(
            text(name.clone())
                .key(format!("response-header-name-{index}"))
                .font(p.meta())
                .color(p.muted())
                .w(160.0)
                .shrink()
                .wrap_anywhere(),
        )
        .child(
            text(value.clone())
                .key(format!("response-header-value-{index}"))
                .font(p.meta())
                .color(p.text())
                .grow(1.0)
                .shrink()
                .wrap_anywhere(),
        )
}

/// Renders the response headers panel.
fn response_headers_panel(response: &ResponseView, p: Paint) -> El {
    let rows: Vec<El> = response
        .headers
        .iter()
        .enumerate()
        .map(|(index, header)| response_header_row(index, header, p))
        .collect();
    let list = if rows.is_empty() {
        col()
            .key("response-headers-list")
            .w_full()
            .px(12.0)
            .py(12.0)
            .child(
                text("No response headers")
                    .key("response-headers-empty")
                    .font(p.description())
                    .color(p.muted()),
            )
    } else {
        col()
            .key("response-headers-list")
            .w_full()
            .gap(0.0)
            .pb(6.0)
            .children(rows)
    };
    let viewport = col()
        .key("response-headers-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list);
    let list_area = rune_kit::scroll_bar(
        p.k,
        "response-headers-area",
        "response-headers-viewport",
        viewport,
    )
    .w_full()
    .grow(1.0)
    .min_h(0.0);

    let labels = row()
        .key("response-headers-columns")
        .w_full()
        .px(12.0)
        .pt(6.0)
        .pb(4.0)
        .gap(8.0)
        .center_y()
        .child(
            text("Name")
                .key("response-header-name-label")
                .font(p.meta())
                .color(p.muted())
                .w(160.0),
        )
        .child(
            text("Value")
                .key("response-header-value-label")
                .font(p.meta())
                .color(p.muted())
                .grow(1.0),
        );

    let panel = col()
        .key("response-headers-panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(labels)
        .child(hairline(p, "response-headers-columns-divider"))
        .child(list_area);
    surface::apply(panel, p, SurfaceLevel::Card, p.m.radii.lg)
}

/// Renders the collected `pm.test` results for the response.
fn test_results_panel(response: &ResponseView, p: Paint) -> El {
    let rows: Vec<El> = response
        .test_results
        .iter()
        .enumerate()
        .map(|(index, result)| {
            let tone = if result.passed {
                Tone::Success
            } else {
                Tone::Danger
            };
            row()
                .key(format!("response-test-result-{index}"))
                .w_full()
                .px(12.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(if result.passed { "✓" } else { "✗" })
                        .key(format!("response-test-icon-{index}"))
                        .font(p.mono())
                        .color(p.tone(tone)),
                )
                .child(
                    text(&result.name)
                        .key(format!("response-test-name-{index}"))
                        .font(p.row_title())
                        .color(p.text())
                        .grow(1.0),
                )
                .child(if let Some(err) = &result.error {
                    text(err.clone())
                        .key(format!("response-test-error-{index}"))
                        .font(p.description())
                        .color(p.tone(tone))
                } else {
                    el().key(format!("response-test-empty-{index}"))
                })
        })
        .collect();
    let content = if rows.is_empty() {
        col()
            .key("response-tests-empty")
            .w_full()
            .px(12.0)
            .py(12.0)
            .child(
                text("No test results yet")
                    .key("response-tests-empty-text")
                    .font(p.description())
                    .color(p.muted()),
            )
    } else {
        col().key("response-tests-list").w_full().children(rows)
    };
    surface::apply(content, p, SurfaceLevel::Card, p.m.radii.lg)
        .grow(1.0)
        .min_h(0.0)
}

/// A tab with an active underline and an optional count badge (Postman-style response tabs).
fn response_tab(
    key: &'static str,
    label: &str,
    active: bool,
    badge: Option<usize>,
    p: Paint,
    on_click: impl Fn(&mut PostmanState) + 'static,
) -> El {
    let ink = if active { p.text() } else { p.muted() };
    let font = if active { p.strong() } else { p.row_title() };
    let mut label_row = row()
        .key(format!("{key}-label"))
        .gap(6.0)
        .center_y()
        .child(text(label).key("label").font(font).color(ink));
    if let Some(count) = badge {
        label_row = label_row.child(
            row()
                .key(format!("{key}-badge"))
                .h(17.0)
                .px(5.0)
                .radius(4.0)
                .fill(p.k.c.hover)
                .center_y()
                .child(
                    text(count.to_string())
                        .key(format!("{key}-badge-text"))
                        .font(p.meta())
                        .color(p.muted()),
                ),
        );
    }
    let item = col()
        .key(key)
        .px(4.0)
        .pt(4.0)
        .pb(6.0)
        .gap(0.0)
        .child(label_row)
        .child(
            el().key(format!("{key}-underline"))
                .mt(4.0)
                .w_full()
                .h(2.0)
                .radius(1.0)
                .fill(if active {
                    p.k.c.text_accent
                } else {
                    Color::WHITE.alpha(0.0)
                })
                .a11y_hidden(),
        );
    p.k.interactive(item)
        .role("tab")
        .label(label)
        .checked(active)
        .focusable(true)
        .focus_ring(2.0, 2.0, p.k.c.border_focus)
        .on_press(on_click)
}

/// Read-only, syntax-highlighted code viewport backed by rune-kit's `CodeView`.
fn code_viewport(body: &str, format: BodyFormat, p: Paint) -> El {
    let total = body.split('\n').count();
    let visible = total.min(MAX_BODY_LINES);
    let shown: Cow<'_, str> = if total > visible {
        let head = body
            .split('\n')
            .take(visible)
            .collect::<Vec<_>>()
            .join("\n");
        Cow::Owned(format!("{head}\n… {} more lines omitted", total - visible))
    } else {
        Cow::Borrowed(body)
    };
    let mut view = CodeView::new(&shown)
        .plain()
        .wrap(true)
        .internal_scroll(false)
        .padding(12.0, 6.0)
        .key("response-body-code")
        .label(format!("Response body ({})", format.label()));
    if let Some(lang) = format.language() {
        view = view.language(lang);
    }
    let code = view.build(p.k);
    let viewport = col()
        .key("response-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(code);
    rune_kit::scroll_bar(p.k, "response-body-area", "response-body", viewport)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
}

fn is_image_response(response: &ResponseView) -> bool {
    response_content_type(response).is_some_and(|content_type| {
        content_type.starts_with("image/") && !content_type.contains("svg")
    })
}

fn is_binary_response(response: &ResponseView, bytes: &[u8]) -> bool {
    if let Some(content_type) = response_content_type(response) {
        let text_like = content_type.starts_with("text/")
            || content_type.contains("json")
            || content_type.contains("xml")
            || content_type.contains("javascript")
            || content_type.contains("html")
            || content_type.contains("x-www-form-urlencoded")
            || content_type.contains("graphql");
        if !text_like {
            return true;
        }
    }
    bytes.iter().take(1024).any(|byte| *byte == 0)
}

fn hex_dump(bytes: &[u8], max: usize) -> String {
    let shown = bytes.len().min(max);
    let mut out = String::new();
    let mut offset = 0;
    while offset < shown {
        let end = (offset + 16).min(shown);
        out.push_str(&format!("{offset:08x}  "));
        for index in 0..16 {
            if offset + index < end {
                out.push_str(&format!("{:02x} ", bytes[offset + index]));
            } else {
                out.push_str("   ");
            }
            if index == 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        for &byte in &bytes[offset..end] {
            let ch = if (0x20..0x7f).contains(&byte) {
                byte as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push('\n');
        offset = end;
    }
    if bytes.len() > shown {
        out.push_str(&format!(
            "\n… {} more bytes not shown (size={})",
            bytes.len() - shown,
            bytes.len()
        ));
    }
    out
}

fn search_body(body: &str, query: &str) -> (String, usize) {
    if query.is_empty() {
        return (body.to_owned(), 0);
    }
    let lower_query = query.to_lowercase();
    let total = body.to_lowercase().matches(&lower_query).count();
    let lines: Vec<String> = body
        .lines()
        .enumerate()
        .filter(|(_, line)| line.to_lowercase().contains(&lower_query))
        .map(|(index, line)| format!("{}: {}", index + 1, line))
        .collect();
    if lines.is_empty() {
        (String::new(), total)
    } else {
        (lines.join("\n"), total)
    }
}

fn diff_lines(old: &str, new: &str) -> String {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    if old_lines.len() > 400 || new_lines.len() > 400 {
        let mut out = String::new();
        let max = old_lines.len().max(new_lines.len());
        for index in 0..max {
            match (old_lines.get(index), new_lines.get(index)) {
                (Some(a), Some(b)) if a == b => out.push_str(&format!("  {a}\n")),
                (Some(a), Some(b)) => out.push_str(&format!("- {a}\n+ {b}\n")),
                (Some(a), None) => out.push_str(&format!("- {a}\n")),
                (None, Some(b)) => out.push_str(&format!("+ {b}\n")),
                _ => {}
            }
        }
        return out.trim_end_matches('\n').to_owned();
    }
    let n = old_lines.len();
    let m = new_lines.len();
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if old_lines[i] == new_lines[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old_lines[i] == new_lines[j] {
            out.push(format!("  {}", old_lines[i]));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            out.push(format!("- {}", old_lines[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", new_lines[j]));
            j += 1;
        }
    }
    while i < n {
        out.push(format!("- {}", old_lines[i]));
        i += 1;
    }
    while j < m {
        out.push(format!("+ {}", new_lines[j]));
        j += 1;
    }
    if out.is_empty() && old == new {
        "(no differences)".to_owned()
    } else {
        out.join("\n")
    }
}

fn image_preview(response: &ResponseView, p: Paint) -> El {
    let bytes = response.display_bytes(16 * 1024 * 1024);
    match image::load_from_memory(&bytes) {
        Ok(decoded) => {
            let rgba = decoded.to_rgba8();
            let (width, height) = rgba.dimensions();
            let pixels = rune::Pixels::from_rgba(width, height, rgba.into_raw());
            col()
                .key("response-image-panel")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(6.0)
                .px(12.0)
                .py(8.0)
                .child(
                    text(format!(
                        "Image {} × {} ({} bytes)",
                        width,
                        height,
                        bytes.len()
                    ))
                    .key("response-image-meta")
                    .font(p.meta())
                    .color(p.muted()),
                )
                .child(
                    col()
                        .key("response-image-viewport")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(el().key("response-image").w_full().h(240.0).pixels(&pixels)),
                )
        }
        Err(error) => col()
            .key("response-image-error")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(12.0)
            .py(8.0)
            .child(
                text(format!("Could not decode image preview: {error}"))
                    .key("response-image-error-text")
                    .font(p.description())
                    .color(p.tone(Tone::Warning)),
            ),
    }
}

fn examples_panel(examples: &[crate::state::SavedExample], p: Paint) -> El {
    if examples.is_empty() {
        return col()
            .key("examples-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .justify_center()
            .child(
                text("No saved examples yet. Use the save example button in the response toolbar.")
                    .key("examples-empty-text")
                    .font(p.description())
                    .color(p.muted()),
            );
    }
    let rows: Vec<El> = examples
        .iter()
        .enumerate()
        .map(|(index, example)| {
            let preview = truncate_preview(&example.body, 240);
            let delete = crate::ui::icon_btn(
                &rune_theme_opencode::icons::TRASH,
                "Delete saved example",
                IconButtonVariant::GhostDanger,
            )
            .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                if let Some(draft) = s.active_draft_mut()
                    && index < draft.saved_examples.len()
                {
                    draft.saved_examples.remove(index);
                }
                tx.instant();
            })
            .build(p.k)
            .key(format!("example-delete-{index}"));
            row()
                .key(format!("example-row-{index}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .px(12.0)
                .py(6.0)
                .child(
                    col()
                        .key(format!("example-details-{index}"))
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(format!(
                                "{} · {} {} · {} bytes",
                                example.name,
                                example.status,
                                example.reason,
                                example.body.len()
                            ))
                            .key(format!("example-meta-{index}"))
                            .font(p.row_title())
                            .color(p.text()),
                        )
                        .child(
                            text(preview)
                                .key(format!("example-preview-{index}"))
                                .font(p.description())
                                .color(p.muted())
                                .wrap_anywhere(),
                        ),
                )
                .child(delete)
        })
        .collect();
    col()
        .key("response-examples")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().key("examples-list").w_full().children(rows))
}

fn truncate_preview(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        let head: String = text.chars().take(max).collect();
        format!("{head}…")
    } else {
        text.to_owned()
    }
}

fn compare_panel(previous: Option<&ResponseView>, current: &ResponseView, p: Paint) -> El {
    let Some(previous) = previous else {
        return col()
            .key("response-compare-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .justify_center()
            .child(
                text(
                    "No previous response to compare. Send the request again to compare responses.",
                )
                .key("response-compare-empty-text")
                .font(p.description())
                .color(p.muted()),
            );
    };
    let diff = diff_lines(&previous.body, &current.body);
    col()
        .key("response-compare")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(code_viewport(&diff, BodyFormat::Text, p))
}

fn active_tab_is_raw(tab: ResponseTab) -> bool {
    matches!(tab, ResponseTab::Raw)
}

/// Text copied by the single response toolbar button: whatever the active tab displays.
fn active_tab_copy_text(
    tab: ResponseTab,
    response: &ResponseView,
    raw_body: &str,
    formatted_body: &str,
    previous: Option<&ResponseView>,
) -> String {
    match tab {
        ResponseTab::Formatted => formatted_body.to_owned(),
        ResponseTab::Raw => raw_body.to_owned(),
        ResponseTab::Compare => match previous {
            Some(previous) => diff_lines(&previous.body, &response.body),
            None => String::new(),
        },
        ResponseTab::Headers => response
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join("\n"),
        ResponseTab::Tests => response
            .test_results
            .iter()
            .map(|result| {
                let mark = if result.passed { "✓" } else { "✗" };
                match &result.error {
                    Some(err) => format!("{mark} {} ({err})", result.name),
                    None => format!("{mark} {}", result.name),
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        ResponseTab::Examples => String::new(),
    }
}

pub(crate) fn response_panel(s: &PostmanState, p: Paint, _layer: &mut Vec<El>) -> El {
    let draft = s.active_draft().expect("active request draft");
    let content = if let Some(error) = &draft.error {
        let callout = Callout::danger("request-error", "Request failed")
            .description(error.clone())
            .build(p);
        let card = col()
            .key("response")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(12.0)
            .py(12.0)
            .child(callout);
        surface::apply(card, p, SurfaceLevel::Card, p.m.radii.lg)
    } else if draft.in_flight {
        let callout = Callout::info("request-pending", "Sending request…")
            .description("Waiting for the server to answer.")
            .build(p);
        let card = col()
            .key("response")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(12.0)
            .py(12.0)
            .child(callout);
        surface::apply(card, p, SurfaceLevel::Card, p.m.radii.lg)
    } else if let Some(response) = &draft.response {
        let tone = status_tone(response.status);
        let (badge_bg, badge_ink) = match tone {
            Tone::Success => (p.k.c.success.bg, p.k.c.success.fg),
            Tone::Warning => (p.k.c.warning.bg, p.k.c.warning.fg),
            Tone::Danger => (p.k.c.danger.bg, p.k.c.danger.fg),
            Tone::Accent => (p.k.c.info.bg, p.k.c.info.fg),
            Tone::Muted | Tone::Neutral => (p.k.c.hover, p.text()),
        };
        let status = row()
            .key("status")
            .w_full()
            .h(44.0)
            .shrink()
            .px(p.m.row_px)
            .gap(16.0)
            .center_y()
            .child(
                row()
                    .key("status-code")
                    .h(24.0)
                    .px(10.0)
                    .radius(p.m.radii.sm)
                    .continuous_corners()
                    .fill(badge_bg)
                    .center_y()
                    .child(
                        text(format!("{} {}", response.status, response.reason))
                            .key("status-code-text")
                            .font(p.strong())
                            .color(badge_ink)
                            .truncate(),
                    ),
            )
            .child(
                text(format!("Time: {} ms", response.duration_ms))
                    .key("status-time")
                    .font(p.meta())
                    .color(p.muted()),
            )
            .child(
                text(format!("Size: {}", format_size(response.bytes_received)))
                    .key("status-size")
                    .font(p.meta())
                    .color(p.muted()),
            );

        let raw_body = draft.response_body.text.clone();
        let format = detect_body_format(response, &raw_body);
        let formatted_body = format_body(&raw_body, format, s.response_pretty);
        let previous = draft.previous_response.as_ref();
        let search_query = s.response_search.text.trim();
        let raw_bytes = response.display_bytes(2 * 1024 * 1024);
        let image_response = is_image_response(response);
        let binary_response = !image_response && is_binary_response(response, &raw_bytes);
        let (filtered_raw, raw_matches) = if search_query.is_empty() {
            (raw_body.clone(), 0)
        } else {
            search_body(&raw_body, search_query)
        };
        let (filtered_formatted, formatted_matches) = if search_query.is_empty() {
            (formatted_body.clone(), 0)
        } else {
            search_body(&formatted_body, search_query)
        };
        let search_matches = if active_tab_is_raw(s.response_body_view) {
            raw_matches
        } else {
            formatted_matches
        };

        let active_tab = s.response_body_view;
        let tabs = row()
            .key("response-tabs")
            .w_full()
            .gap(20.0)
            .items_center()
            .child(response_tab(
                "response-tab-formatted",
                format.label(),
                active_tab == ResponseTab::Formatted,
                None,
                p,
                |s: &mut PostmanState| s.response_body_view = ResponseTab::Formatted,
            ))
            .child(response_tab(
                "response-tab-raw",
                "Raw",
                active_tab == ResponseTab::Raw,
                None,
                p,
                |s: &mut PostmanState| s.response_body_view = ResponseTab::Raw,
            ))
            .child(response_tab(
                "response-tab-compare",
                "Compare",
                active_tab == ResponseTab::Compare,
                None,
                p,
                |s: &mut PostmanState| s.response_body_view = ResponseTab::Compare,
            ))
            .child(response_tab(
                "response-tab-headers",
                "Headers",
                active_tab == ResponseTab::Headers,
                Some(response.headers.len()),
                p,
                |s: &mut PostmanState| s.response_body_view = ResponseTab::Headers,
            ))
            .child(response_tab(
                "response-tab-tests",
                "Test Results",
                active_tab == ResponseTab::Tests,
                Some(response.test_results.len()),
                p,
                |s: &mut PostmanState| s.response_body_view = ResponseTab::Tests,
            ))
            .child(response_tab(
                "response-tab-examples",
                "Examples",
                active_tab == ResponseTab::Examples,
                Some(draft.saved_examples.len()),
                p,
                |s: &mut PostmanState| s.response_body_view = ResponseTab::Examples,
            ));

        let section_title = match active_tab {
            ResponseTab::Headers => "Response Headers",
            ResponseTab::Tests => "Test Results",
            ResponseTab::Examples => "Saved Examples",
            ResponseTab::Compare => "Response Comparison",
            ResponseTab::Formatted | ResponseTab::Raw => "Response Body",
        };
        let mut toolbar: Vec<El> = Vec::new();
        if active_tab == ResponseTab::Formatted && format.is_structured() {
            toolbar.push(
                icon_btn(
                    &icons::CODE_LINES,
                    "Toggle pretty print",
                    IconButtonVariant::GhostMuted,
                )
                .pressed(s.response_pretty)
                .on_press(|s: &mut PostmanState, _: &mut Tx| {
                    s.response_pretty = !s.response_pretty;
                })
                .build(p.k)
                .key("toggle-pretty"),
            );
        }
        let copy_help = match active_tab {
            ResponseTab::Raw => "Copy raw body".to_owned(),
            ResponseTab::Headers => "Copy response headers".to_owned(),
            ResponseTab::Tests => "Copy test results".to_owned(),
            ResponseTab::Compare => "Copy response diff".to_owned(),
            ResponseTab::Examples => "Copy saved example summary".to_owned(),
            ResponseTab::Formatted => format!("Copy {} body", format.label()),
        };
        let copy_text = active_tab_copy_text(
            active_tab,
            response,
            &filtered_raw,
            &filtered_formatted,
            previous,
        );
        let example_template = crate::state::SavedExample {
            name: format!("Example {}", draft.saved_examples.len() + 1),
            status: response.status,
            reason: response.reason.clone(),
            headers: response.headers.clone(),
            body: response.body.clone(),
        };
        toolbar.push(
            icon_btn(
                &icons::FILE_DOCUMENT,
                "Save response example",
                IconButtonVariant::GhostMuted,
            )
            .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                if let Some(draft) = s.active_draft_mut() {
                    let mut example = example_template.clone();
                    example.name = format!("Example {}", draft.saved_examples.len() + 1);
                    draft.saved_examples.push(example);
                }
                tx.instant();
            })
            .build(p.k)
            .key("save-example"),
        );
        toolbar.push(
            icon_btn(
                &icons::OUTLINE_COPY,
                &copy_help,
                IconButtonVariant::GhostMuted,
            )
            .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
                tx.copy(copy_text.clone());
            })
            .build(p.k)
            .key("copy-response"),
        );
        if matches!(active_tab, ResponseTab::Formatted | ResponseTab::Raw) {
            let source_file = response.body_file.clone();
            let inline_text = raw_body.clone();
            toolbar.push(
                icon_btn(
                    &icons::DOWNLOAD,
                    "Save response body to file",
                    IconButtonVariant::GhostMuted,
                )
                .on_press(
                    move |_s: &mut PostmanState, tx: &mut Tx| match &source_file {
                        Some(source) => save_response(source.clone(), tx),
                        None => save_response_text(inline_text.clone(), tx),
                    },
                )
                .build(p.k)
                .key("save-response"),
            );
        }
        let search_elements: Vec<El> = if matches!(
            active_tab,
            ResponseTab::Formatted | ResponseTab::Raw | ResponseTab::Compare
        ) {
            let input = TextInput::new(&s.response_search)
                .placeholder("Search response")
                .label("Search response")
                .width(Some(180.0))
                .on_edit(|s: &mut PostmanState| &mut s.response_search)
                .build(p.k)
                .key("response-search");
            let mut elements = vec![input];
            if !search_query.is_empty() {
                elements.push(
                    text(format!("{search_matches} matches"))
                        .key("response-search-count")
                        .font(p.meta())
                        .color(p.muted()),
                );
            }
            elements
        } else {
            Vec::new()
        };
        let subheader = row()
            .key("response-subheader")
            .w_full()
            .px(p.m.row_px)
            .py(6.0)
            .center_y()
            .child(
                text(section_title)
                    .key("response-subheader-title")
                    .font(p.meta())
                    .color(p.muted())
                    .grow(1.0),
            )
            .children(search_elements)
            .children(toolbar);

        let body: El = match active_tab {
            ResponseTab::Headers => response_headers_panel(response, p),
            ResponseTab::Tests => test_results_panel(response, p),
            ResponseTab::Examples => examples_panel(&draft.saved_examples, p),
            ResponseTab::Compare => compare_panel(previous, response, p),
            ResponseTab::Raw => {
                if binary_response && search_query.is_empty() {
                    code_viewport(&hex_dump(&raw_bytes, 8192), BodyFormat::Text, p)
                } else {
                    code_viewport(&filtered_raw, BodyFormat::Text, p)
                }
            }
            ResponseTab::Formatted => {
                if image_response && search_query.is_empty() {
                    image_preview(response, p)
                } else if binary_response && search_query.is_empty() {
                    code_viewport(&hex_dump(&raw_bytes, 8192), BodyFormat::Text, p)
                } else {
                    code_viewport(&filtered_formatted, format, p)
                }
            }
        };
        let mut content = col()
            .key("response")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(0.0)
            .child(status)
            .child(hairline(p, "response-status-divider"))
            .child(tabs)
            .child(hairline(p, "response-tabs-divider"))
            .child(subheader)
            .child(hairline(p, "response-subheader-divider"));
        if response.body_file.is_some() {
            let size = response.bytes_received;
            content = content.child(
                row()
                    .key("response-file-row")
                    .w_full()
                    .px(p.m.row_px)
                    .py(4.0)
                    .child(
                        text(format!(
                            "Body streamed to file ({size} bytes) · showing first 64 KiB preview"
                        ))
                        .key("response-file-label")
                        .font(p.meta())
                        .color(p.muted())
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                    ),
            );
        }
        content = content.child(body);
        surface::apply(content, p, SurfaceLevel::Card, p.m.radii.lg)
    } else {
        let empty = EmptyState::new("response-empty", &icons::FILE_DOCUMENT, "No response yet")
            .description("Send a request to see its status and body here.")
            .hint(&[PRIMARY_KEY, "Enter"])
            .build(p);
        let card = col()
            .key("response")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .justify_center()
            .child(empty);
        surface::apply(card, p, SurfaceLevel::Card, p.m.radii.lg)
    };

    col()
        .key("response-panel")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .gap(p.m.label_gap)
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::TestResult;

    fn response_with(content_type: &str, body: &str) -> ResponseView {
        ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: body.to_owned(),
            raw_body: Vec::new(),
            bytes_received: body.len() as u64,
            body_file: None,
            headers: vec![("content-type".to_owned(), content_type.to_owned())],
            duration_ms: 12,
            test_results: vec![],
            final_url: None,
        }
    }

    #[test]
    fn detects_body_format_from_content_type_and_body() {
        assert_eq!(
            detect_body_format(
                &response_with("application/json; charset=utf-8", "plain"),
                "plain"
            ),
            BodyFormat::Json
        );
        assert_eq!(
            detect_body_format(&response_with("text/plain", "{\"a\":1}"), "{\"a\":1}"),
            BodyFormat::Json
        );
        assert_eq!(
            detect_body_format(&response_with("application/xml", "{}"), "{}"),
            BodyFormat::Xml
        );
        assert_eq!(
            detect_body_format(
                &response_with("text/plain", "<root><a>1</a></root>"),
                "<root><a>1</a></root>"
            ),
            BodyFormat::Xml
        );
        assert_eq!(
            detect_body_format(&response_with("application/soap+xml", ""), ""),
            BodyFormat::Xml
        );
        assert_eq!(
            detect_body_format(&response_with("application/xhtml+xml", ""), ""),
            BodyFormat::Html
        );
        assert_eq!(
            detect_body_format(&response_with("text/html", ""), ""),
            BodyFormat::Html
        );
        assert_eq!(
            detect_body_format(
                &response_with("text/plain", "<!DOCTYPE html><html></html>"),
                "<!DOCTYPE html><html></html>"
            ),
            BodyFormat::Html
        );
        assert_eq!(
            detect_body_format(&response_with("text/plain", "hello"), "hello"),
            BodyFormat::Text
        );
    }

    #[test]
    fn pretty_prints_xml_and_html_without_losing_text() {
        let xml =
            r#"<?xml version="1.0"?><root><item id="1"><name>Alice</name></item><empty/></root>"#;
        assert_eq!(
            format_body(xml, BodyFormat::Xml, true),
            "<?xml version=\"1.0\"?>\n<root>\n  <item id=\"1\">\n    <name>Alice</name>\n  </item>\n  <empty/>\n</root>"
        );
        assert_eq!(format_body(xml, BodyFormat::Xml, false), xml);

        let html = "<html><body><p>Hi</p><br><img src=\"a.png\"></body></html>";
        assert_eq!(
            format_body(html, BodyFormat::Html, true),
            "<html>\n  <body>\n    <p>Hi</p>\n    <br>\n    <img src=\"a.png\">\n  </body>\n</html>"
        );
        assert_eq!(
            format_body("plain text", BodyFormat::Text, true),
            "plain text"
        );
    }

    #[test]
    fn copy_button_follows_the_active_response_tab() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "{\"a\":1}".to_owned(),
            raw_body: Vec::new(),
            bytes_received: 7,
            body_file: None,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            duration_ms: 12,
            test_results: vec![TestResult {
                name: "Status is 200".to_owned(),
                passed: true,
                error: None,
            }],
            final_url: None,
        };
        let raw = "{\"a\":1}";
        let pretty = "{\n  \"a\": 1\n}";
        assert_eq!(
            active_tab_copy_text(ResponseTab::Formatted, &response, raw, pretty, None),
            pretty
        );
        assert_eq!(
            active_tab_copy_text(ResponseTab::Raw, &response, raw, pretty, None),
            raw
        );
        assert_eq!(
            active_tab_copy_text(ResponseTab::Headers, &response, raw, pretty, None),
            "content-type: application/json"
        );
        assert_eq!(
            active_tab_copy_text(ResponseTab::Tests, &response, raw, pretty, None),
            "✓ Status is 200"
        );
    }

    #[test]
    fn hex_dump_formats_offsets_ascii_and_truncates() {
        let dump = hex_dump(b"AB\0C", 64);
        assert!(dump.contains("00000000"), "{dump}");
        assert!(dump.contains("41 42 00 43"), "{dump}");
        assert!(dump.contains("AB.C"), "{dump}");
        let truncated = hex_dump(&[1, 2, 3, 4, 5], 2);
        assert!(truncated.contains("3 more bytes not shown"), "{truncated}");
    }

    #[test]
    fn search_body_filters_matching_lines_and_counts_matches() {
        let body = "alpha\nBeta alpha\ngamma";
        let (filtered, count) = search_body(body, "alpha");
        assert_eq!(count, 2);
        assert_eq!(filtered, "1: alpha\n2: Beta alpha");
        let (filtered, count) = search_body(body, "missing");
        assert_eq!(count, 0);
        assert!(filtered.is_empty());
    }

    #[test]
    fn diff_lines_marks_removed_and_added_lines() {
        let diff = diff_lines("a\nb\nc", "a\nx\nc");
        assert_eq!(diff, "  a\n- b\n+ x\n  c");
        assert_eq!(diff_lines("same", "same"), "  same");
    }
}
