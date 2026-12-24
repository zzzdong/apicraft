//! Bottom response panel with status line, JSON / Raw / Headers / Test Results tabs and code body.

use std::path::PathBuf;

use anomaly_rune_ui::{Callout, EmptyState, Paint, SurfaceLevel, Tone, surface};
use rune::{Align, Color, El, FileDialogOptions, ScrollSpec, Span, Tx, col, el, row, text};
use rune_kit::IconButtonVariant;
use rune_theme_opencode::icons;
use serde_json::Value;

use crate::state::{PostmanState, ResponseView};
use crate::ui::{PRIMARY_KEY, hairline, icon_btn, status_tone};

/// Cap rendered code lines so a 64 KiB single-line-per-char body cannot stall a frame.
const MAX_BODY_LINES: usize = 1500;
const LINE_H: f32 = 18.0;
const GUTTER_W: f32 = 46.0;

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

fn is_json_response(response: &ResponseView, body: &str) -> bool {
    response_content_type(response).is_some_and(|ct| {
        ct.contains("application/json") || ct.ends_with("/json") || ct.contains("+json")
    }) || body.trim_start().starts_with(['{', '['])
}

fn pretty_json(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| body.to_owned())
}

/// Syntax colours for a single pretty-printed JSON line: keys, string values, literals, punctuation.
pub(crate) fn json_line_spans(line: &str, p: Paint) -> Vec<Span> {
    let bytes = line.as_bytes();
    let key_color = p.tone(Tone::Danger);
    let string_color = p.tone(Tone::Accent);
    let literal_color = p.tone(Tone::Warning);
    let punctuation_color = p.muted();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let color = if bytes.get(j) == Some(&b':') {
                key_color
            } else {
                string_color
            };
            spans.push(Span::new(start, i).color(color));
        } else if bytes[i].is_ascii_digit()
            || (bytes[i] == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            spans.push(Span::new(start, i).color(literal_color));
        } else if line.get(i..).is_some_and(|rest| {
            rest.starts_with("true") || rest.starts_with("false") || rest.starts_with("null")
        }) {
            let len = if line[i..].starts_with("true") {
                4
            } else if line[i..].starts_with("false") {
                5
            } else {
                4
            };
            spans.push(Span::new(i, i + len).color(literal_color));
            i += len;
        } else if matches!(bytes[i], b'{' | b'}' | b'[' | b']' | b':' | b',') {
            spans.push(Span::new(i, i + 1).color(punctuation_color));
            i += 1;
        } else {
            i += 1;
        }
    }
    spans
}

pub(crate) fn hairline_ink(p: Paint) -> Color {
    if p.dark() {
        Color::WHITE.alpha(0.06)
    } else {
        Color::BLACK.alpha(0.06)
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
                .truncate(),
        )
        .child(
            text(value.clone())
                .key(format!("response-header-value-{index}"))
                .font(p.meta())
                .color(p.text())
                .grow(1.0)
                .shrink()
                .truncate(),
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
    let list = col()
        .key("response-headers-list")
        .w_full()
        .gap(0.0)
        .pb(6.0)
        .children(rows);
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
}

/// A tab with an active underline and an optional count badge (Postman-style response tabs).
fn response_tab(
    key: &'static str,
    label: &'static str,
    active: bool,
    badge: Option<usize>,
    p: Paint,
    on_click: impl Fn(&mut PostmanState) + 'static,
) -> El {
    let ink = if active { p.text() } else { p.muted() };
    let font = if active { p.strong() } else { p.row_title() };
    let mut label_row = row()
        .key("tab-label")
        .gap(6.0)
        .center_y()
        .child(text(label).key("label").font(font).color(ink));
    if let Some(count) = badge {
        label_row = label_row.child(
            row()
                .key("tab-badge")
                .h(17.0)
                .px(5.0)
                .radius(4.0)
                .fill(p.k.c.hover)
                .center_y()
                .child(
                    text(count.to_string())
                        .key("tab-badge-text")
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
            el().key("underline")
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

/// Line-numbered code viewport with JSON syntax spans.
fn code_viewport(body: &str, json: bool, p: Paint) -> El {
    let lines: Vec<&str> = body.split('\n').collect();
    let total = lines.len();
    let visible = total.min(MAX_BODY_LINES);
    let mut rows: Vec<El> = Vec::with_capacity(visible);
    for (index, raw_line) in lines[..visible].iter().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        let spans = if json {
            json_line_spans(line, p)
        } else {
            Vec::new()
        };
        rows.push(
            row()
                .key(format!("response-line-{index}"))
                .w_full()
                .h(LINE_H)
                .center_y()
                .child(
                    text((index + 1).to_string())
                        .key(format!("response-line-no-{index}"))
                        .w(GUTTER_W)
                        .pr(10.0)
                        .font(p.mono())
                        .color(p.muted().alpha(0.75))
                        .align(Align::End),
                )
                .child(
                    el().key(format!("response-gutter-divider-{index}"))
                        .w(1.0)
                        .h(LINE_H - 2.0)
                        .fill(hairline_ink(p))
                        .a11y_hidden(),
                )
                .child(
                    text(line.to_owned())
                        .key(if index == 0 {
                            "response-body-text".to_string()
                        } else {
                            format!("response-body-line-{index}")
                        })
                        .pl(12.0)
                        .font(p.mono())
                        .color(p.text())
                        .spans(spans),
                ),
        );
    }
    if total > visible {
        rows.push(
            row()
                .key("response-lines-truncated")
                .w_full()
                .h(LINE_H)
                .pl(GUTTER_W + 12.0)
                .center_y()
                .child(
                    text(format!("… {} more lines omitted", total - visible))
                        .key("response-lines-truncated-text")
                        .font(p.meta())
                        .color(p.muted()),
                ),
        );
    }
    let viewport = col()
        .key("response-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(rows);
    rune_kit::scroll_bar(p.k, "response-body-area", "response-body", viewport)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
}

/// Text copied by the single response toolbar button: whatever the active tab displays.
fn active_tab_copy_text(
    tab: &str,
    response: &ResponseView,
    raw_body: &str,
    formatted_body: &str,
) -> String {
    match tab {
        "raw" => raw_body.to_owned(),
        "headers" => response
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join("\n"),
        "tests" => response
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
        _ => formatted_body.to_owned(),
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
        let status = row()
            .key("status")
            .w_full()
            .gap(16.0)
            .center_y()
            .child(
                text(format!("Status: {} · {}", response.status, response.reason))
                    .key("status-code")
                    .font(p.meta())
                    .color(p.tone(tone)),
            )
            .child(
                text(format!("Time: {} ms", response.duration_ms))
                    .key("status-time")
                    .font(p.meta())
                    .color(p.tone(tone)),
            )
            .child(
                text(format!("Size: {}", format_size(response.bytes_received)))
                    .key("status-size")
                    .font(p.meta())
                    .color(p.tone(tone)),
            );

        let raw_body = draft.response_body.text.clone();
        let json = is_json_response(response, &raw_body);
        let formatted_body = if s.response_pretty && json {
            pretty_json(&raw_body)
        } else {
            raw_body.clone()
        };

        let active_tab = match s.response_body_view.as_str() {
            "raw" => "raw",
            "headers" => "headers",
            "tests" => "tests",
            _ => "json",
        };
        let tabs = row()
            .key("response-tabs")
            .w_full()
            .gap(20.0)
            .items_center()
            .child(response_tab(
                "response-tab-json",
                "JSON",
                active_tab == "json",
                None,
                p,
                |s: &mut PostmanState| s.response_body_view = "json".to_string(),
            ))
            .child(response_tab(
                "response-tab-raw",
                "Raw",
                active_tab == "raw",
                None,
                p,
                |s: &mut PostmanState| s.response_body_view = "raw".to_string(),
            ))
            .child(response_tab(
                "response-tab-headers",
                "Headers",
                active_tab == "headers",
                Some(response.headers.len()),
                p,
                |s: &mut PostmanState| s.response_body_view = "headers".to_string(),
            ))
            .child(response_tab(
                "response-tab-tests",
                "Test Results",
                active_tab == "tests",
                None,
                p,
                |s: &mut PostmanState| s.response_body_view = "tests".to_string(),
            ));

        let section_title = match active_tab {
            "headers" => "Response Headers",
            "tests" => "Test Results",
            _ => "Response Body",
        };
        let mut toolbar: Vec<El> = Vec::new();
        if active_tab == "json" {
            toolbar.push(
                icon_btn(
                    &icons::OUTLINE_SLIDERS,
                    "Toggle pretty print",
                    IconButtonVariant::GhostMuted,
                )
                .on_press(|s: &mut PostmanState, _: &mut Tx| {
                    s.response_pretty = !s.response_pretty;
                })
                .build(p.k)
                .key("toggle-pretty"),
            );
        }
        let copy_help = match active_tab {
            "raw" => "Copy raw body",
            "headers" => "Copy response headers",
            "tests" => "Copy test results",
            _ => "Copy JSON body",
        };
        let copy_text = active_tab_copy_text(active_tab, response, &raw_body, &formatted_body);
        toolbar.push(
            icon_btn(
                &icons::OUTLINE_COPY,
                copy_help,
                IconButtonVariant::GhostMuted,
            )
            .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
                tx.copy(copy_text.clone());
            })
            .build(p.k)
            .key("copy-response"),
        );
        if matches!(active_tab, "json" | "raw")
            && let Some(path) = &response.body_file
        {
            let source = path.clone();
            toolbar.push(
                icon_btn(
                    &icons::DOWNLOAD,
                    "Save response body to file",
                    IconButtonVariant::GhostMuted,
                )
                .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
                    save_response(source.clone(), tx);
                })
                .build(p.k)
                .key("save-response"),
            );
        }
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
            .children(toolbar);

        let body: El = match active_tab {
            "headers" => response_headers_panel(response, p),
            "tests" => test_results_panel(response, p),
            "raw" => code_viewport(&raw_body, false, p),
            _ => code_viewport(&formatted_body, json, p),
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

    #[test]
    fn copy_button_follows_the_active_response_tab() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "{\"a\":1}".to_owned(),
            bytes_received: 7,
            body_file: None,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            duration_ms: 12,
            test_results: vec![TestResult {
                name: "Status is 200".to_owned(),
                passed: true,
                error: None,
            }],
        };
        let raw = "{\"a\":1}";
        let pretty = "{\n  \"a\": 1\n}";
        assert_eq!(active_tab_copy_text("json", &response, raw, pretty), pretty);
        assert_eq!(active_tab_copy_text("raw", &response, raw, pretty), raw);
        assert_eq!(
            active_tab_copy_text("headers", &response, raw, pretty),
            "content-type: application/json"
        );
        assert_eq!(
            active_tab_copy_text("tests", &response, raw, pretty),
            "✓ Status is 200"
        );
    }
}
