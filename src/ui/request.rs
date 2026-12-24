//! Request tabs, URL bar and Headers / Body / Script editor panels.

use anomaly_rune_ui::surface;
use anomaly_rune_ui::{
    Button, ButtonTone, Paint, Picker, PickerStyle, SettingsRow, SurfaceLevel, caption,
};
use rune::{Align, Color, El, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use rune_kit::{IconButtonVariant, TextArea, TextInput};
use rune_theme_opencode::icons;

use crate::state::{
    ApiKeyLocation, AuthType, BodyType, HeaderRow, MethodChoice, PostmanState, RequestTab,
};
use crate::ui::{REQUEST_PANEL_H, hairline, icon_btn, method_color};

pub(crate) fn request_tab_strip(s: &PostmanState, p: Paint) -> El {
    let tabs: Vec<El> = s
        .open_tabs
        .iter()
        .filter_map(|&id| {
            let draft = s.draft_by_id(id)?;
            let active = id == s.active_request_id;
            let close = icon_btn(
                &icons::CLOSE_SMALL,
                "Close request tab",
                IconButtonVariant::GhostMuted,
            )
            .on_press(move |s: &mut PostmanState| s.close_tab(id))
            .build(p.k)
            .key(format!("close-tab-{id}"));
            Some(
                row()
                    .key(format!("request-tab-{id}"))
                    .h(34.0)
                    .px(10.0)
                    .gap(8.0)
                    .center_y()
                    .fill(if active {
                        p.k.c.bg_base
                    } else {
                        Color::WHITE.alpha(0.0)
                    })
                    .radius(p.m.radii.sm)
                    .continuous_corners()
                    .child(
                        text(draft.method.label())
                            .key("method")
                            .font(p.meta())
                            .color(method_color(p, draft.method)),
                    )
                    .child(
                        text(draft.name.clone())
                            .key("name")
                            .font(if active { p.strong() } else { p.row_title() })
                            .color(if active { p.text() } else { p.muted() })
                            .truncate(),
                    )
                    .child(close)
                    .on_press(move |s: &mut PostmanState| s.open_request(id)),
            )
        })
        .collect();
    let add = icon_btn(
        &icons::PLUS,
        "New request tab",
        IconButtonVariant::GhostMuted,
    )
    .on_press(|s: &mut PostmanState, tx: &mut Tx| {
        let parent = s.selected_folder_id();
        s.new_request(parent);
        tx.instant();
    })
    .build(p.k)
    .key("new-tab");
    row()
        .key("request-tab-strip")
        .w_full()
        .gap(6.0)
        .items_center()
        .children(tabs)
        .child(add)
}

/// The request line: method dropdown, URL and Send in one toolbar card across the top.
pub(crate) fn request_bar(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let draft = s.active_draft().expect("active request draft");
    let options = MethodChoice::picker_options();
    let method = Picker::new(
        "method",
        &options,
        Some(draft.method.id()),
        &draft.method_picker,
        |s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active request draft")
                .method_picker
        },
    )
    .style(PickerStyle::Field)
    .label("Method")
    .width(118.0)
    .min_width(260.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            draft.method = MethodChoice::from_id(id);
        }
    })
    .build(p, layer);

    let url = TextInput::new(&draft.url)
        .large()
        .placeholder("{{base_url}}/hello")
        .label("URL")
        .width(None)
        .on_edit(|s: &mut PostmanState| &mut s.active_draft_mut().expect("draft").url)
        .on_submit(|s: &mut PostmanState, tx: &mut Tx| s.send_active(tx))
        .build(p.k)
        .key("url");

    let curl = icon_btn(
        &icons::TERMINAL,
        "Import / export cURL",
        IconButtonVariant::GhostMuted,
    )
    .on_press(|s: &mut PostmanState| s.open_curl_dialog())
    .build(p.k)
    .key("open-curl");

    let send = Button::new(if draft.in_flight {
        "Sending…"
    } else {
        "Send"
    })
    .tone(ButtonTone::Primary)
    .key("send")
    .disabled(draft.in_flight)
    .on_press(|s: &mut PostmanState, tx: &mut Tx| s.send_active(tx))
    .build(p);

    let bar = row()
        .key("request-bar")
        .w_full()
        .gap(12.0)
        .center_y()
        .px(12.0)
        .py(10.0)
        .child(method)
        .child(
            col()
                .key("url-field")
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .child(url),
        )
        .child(curl)
        .child(send);
    surface::apply(bar, p, SurfaceLevel::Card, p.m.radii.lg)
}

pub(crate) fn header_row(index: usize, header: &HeaderRow, p: Paint) -> El {
    let name = TextInput::new(&header.name)
        .placeholder("Header name")
        .label("Header name")
        .width(Some(240.0))
        .on_edit(move |s: &mut PostmanState| {
            &mut s.active_draft_mut().expect("draft").headers[index].name
        })
        .build(p.k)
        .key(format!("header-name-{index}"));
    let value = TextInput::new(&header.value)
        .placeholder("Value")
        .label("Header value")
        .width(None)
        .on_edit(move |s: &mut PostmanState| {
            &mut s.active_draft_mut().expect("draft").headers[index].value
        })
        .build(p.k)
        .key(format!("header-value-{index}"));
    let remove = icon_btn(
        &icons::TRASH,
        "Remove header",
        IconButtonVariant::GhostDanger,
    )
    .on_press(move |s: &mut PostmanState, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            draft.remove_header(index);
        }
    })
    .build(p.k)
    .key(format!("header-remove-{index}"));
    row()
        .key(format!("header-row-{index}"))
        .w_full()
        .px(12.0)
        .py(5.0)
        .gap(8.0)
        .center_y()
        .child(name)
        .child(
            col()
                .key(format!("header-value-wrap-{index}"))
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .child(value),
        )
        .child(remove)
}

pub(crate) fn headers_panel(s: &PostmanState, p: Paint) -> El {
    let draft = s.active_draft().expect("active request draft");
    let labels = row()
        .key("headers-columns")
        .w_full()
        .px(12.0)
        .pt(8.0)
        .pb(2.0)
        .gap(8.0)
        .center_y()
        .child(
            text("Key")
                .key("header-key-label")
                .font(p.meta())
                .color(p.muted())
                .w(240.0),
        )
        .child(
            text("Value")
                .key("header-value-label")
                .font(p.meta())
                .color(p.muted())
                .grow(1.0),
        )
        .child(el().key("header-remove-spacer").w(24.0));

    let rows: Vec<El> = draft
        .headers
        .iter()
        .enumerate()
        .map(|(index, header)| header_row(index, header, p))
        .collect();
    let list = col()
        .key("headers-list")
        .w_full()
        .gap(0.0)
        .pb(6.0)
        .children(rows);
    let viewport = col()
        .key("headers-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list);
    let list_area = rune_kit::scroll_bar(p.k, "headers-area", "headers-viewport", viewport)
        .w_full()
        .grow(1.0)
        .min_h(0.0);

    let panel = col()
        .key("headers-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .child(labels)
        .child(list_area);
    surface::apply(panel, p, SurfaceLevel::Card, p.m.radii.lg)
}

/// Params tab: URL query parameters, always appended to the request URL.
pub(crate) fn params_panel(s: &PostmanState, p: Paint) -> El {
    let draft = s.active_draft().expect("active request draft");
    let labels = row()
        .key("params-columns")
        .w_full()
        .px(12.0)
        .pt(8.0)
        .pb(2.0)
        .gap(8.0)
        .center_y()
        .child(
            text("Key")
                .key("param-key-label")
                .font(p.meta())
                .color(p.muted())
                .w(240.0),
        )
        .child(
            text("Value")
                .key("param-value-label")
                .font(p.meta())
                .color(p.muted())
                .grow(1.0),
        )
        .child(el().key("param-remove-spacer").w(24.0));

    let rows: Vec<El> = draft
        .params
        .iter()
        .enumerate()
        .map(|(index, param)| {
            let name = TextInput::new(&param.name)
                .placeholder("Parameter name")
                .label("Parameter name")
                .width(Some(240.0))
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").params[index].name
                })
                .build(p.k)
                .key(format!("param-name-{index}"));
            let value = TextInput::new(&param.value)
                .placeholder("Value")
                .label("Parameter value")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").params[index].value
                })
                .build(p.k)
                .key(format!("param-value-{index}"));
            let remove = icon_btn(
                &icons::TRASH,
                "Remove parameter",
                IconButtonVariant::GhostDanger,
            )
            .on_press(move |s: &mut PostmanState, _: &mut Tx| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.remove_param(index);
                }
            })
            .build(p.k)
            .key(format!("param-remove-{index}"));
            row()
                .key(format!("param-row-{index}"))
                .w_full()
                .px(12.0)
                .py(5.0)
                .gap(8.0)
                .center_y()
                .child(name)
                .child(
                    col()
                        .key(format!("param-value-wrap-{index}"))
                        .grow(1.0)
                        .min_w(0.0)
                        .shrink()
                        .child(value),
                )
                .child(remove)
        })
        .collect();
    let list = col()
        .key("params-list")
        .w_full()
        .gap(0.0)
        .pb(6.0)
        .children(rows);
    let viewport = col()
        .key("params-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list);
    let list_area = rune_kit::scroll_bar(p.k, "params-area", "params-viewport", viewport)
        .w_full()
        .grow(1.0)
        .min_h(0.0);

    let add = icon_btn(&icons::PLUS, "Add parameter", IconButtonVariant::GhostMuted)
        .on_press(|s: &mut PostmanState, _: &mut Tx| {
            if let Some(draft) = s.active_draft_mut() {
                draft.add_param();
            }
        })
        .build(p.k)
        .key("add-param");

    let panel = col()
        .key("params-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .child(labels)
        .child(list_area)
        .child(
            row()
                .key("params-add-row")
                .w_full()
                .px(12.0)
                .py(6.0)
                .child(add),
        );
    surface::apply(panel, p, SurfaceLevel::Card, p.m.radii.lg)
}

pub(crate) fn body_panel(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let draft = s.active_draft().expect("active request draft");
    let options: Vec<anomaly_rune_ui::PickerOption> = BodyType::ALL
        .iter()
        .map(|bt| anomaly_rune_ui::PickerOption::new(bt.id(), bt.label()))
        .collect();

    let body_type = Picker::new(
        "body-type-picker",
        &options,
        Some(draft.body_type.id()),
        &draft.body_picker,
        |s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active request draft")
                .body_picker
        },
    )
    .style(PickerStyle::Field)
    .label("Content type")
    .width(230.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            draft.body_type = BodyType::from_id(id);
        }
    })
    .build(p, layer);

    let type_row = row()
        .key("body-type-row")
        .w_full()
        .h(38.0)
        .shrink()
        .px(p.m.row_px)
        .gap(10.0)
        .center_y()
        .child(
            text("Content Type")
                .key("body-type-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(body_type)
        .child(el().key("body-type-spacer").grow(1.0));

    let is_kv = matches!(
        draft.body_type,
        BodyType::UrlEncoded | BodyType::MultipartForm
    );
    let section_title = if is_kv {
        "Key / Value"
    } else {
        "Raw Request Body"
    };

    let mut toolbar: Vec<El> = Vec::new();
    let editor: El = if is_kv {
        toolbar.push(
            icon_btn(&icons::PLUS, "Add item", IconButtonVariant::GhostMuted)
                .on_press(|s: &mut PostmanState, _: &mut Tx| {
                    if let Some(draft) = s.active_draft_mut() {
                        draft.add_param();
                    }
                })
                .build(p.k)
                .key("add-body-kv"),
        );
        // Key/Value grid, shared with params storage.
        let rows: Vec<El> = draft
            .params
            .iter()
            .enumerate()
            .map(|(index, param)| {
                let name = TextInput::new(&param.name)
                    .placeholder("Key")
                    .label("Key")
                    .width(Some(240.0))
                    .on_edit(move |s: &mut PostmanState| {
                        &mut s.active_draft_mut().expect("draft").params[index].name
                    })
                    .build(p.k)
                    .key(format!("body-kv-name-{index}"));
                let value = TextInput::new(&param.value)
                    .placeholder("Value")
                    .label("Value")
                    .width(None)
                    .on_edit(move |s: &mut PostmanState| {
                        &mut s.active_draft_mut().expect("draft").params[index].value
                    })
                    .build(p.k)
                    .key(format!("body-kv-value-{index}"));
                let remove = icon_btn(&icons::TRASH, "Remove item", IconButtonVariant::GhostDanger)
                    .on_press(move |s: &mut PostmanState, _: &mut Tx| {
                        if let Some(draft) = s.active_draft_mut() {
                            draft.remove_param(index);
                        }
                    })
                    .build(p.k)
                    .key(format!("body-kv-remove-{index}"));
                row()
                    .key(format!("body-kv-row-{index}"))
                    .w_full()
                    .px(12.0)
                    .py(5.0)
                    .gap(8.0)
                    .center_y()
                    .child(name)
                    .child(
                        col()
                            .key(format!("body-kv-value-wrap-{index}"))
                            .grow(1.0)
                            .min_w(0.0)
                            .shrink()
                            .child(value),
                    )
                    .child(remove)
            })
            .collect();
        let list = col()
            .key("body-kv-list")
            .w_full()
            .gap(0.0)
            .pb(6.0)
            .children(rows);
        let viewport = col()
            .key("body-kv-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list);
        rune_kit::scroll_bar(p.k, "body-kv-area", "body-kv-viewport", viewport)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
    } else {
        let body_text = &draft.body.text;
        if draft.body_type == BodyType::Json {
            toolbar.push(
                icon_btn(
                    &icons::CODE_LINES,
                    "Format JSON",
                    IconButtonVariant::GhostMuted,
                )
                .on_press(|s: &mut PostmanState, _: &mut Tx| {
                    if let Some(draft) = s.active_draft_mut()
                        && let Ok(value) =
                            serde_json::from_str::<serde_json::Value>(&draft.body.text)
                        && let Ok(pretty) = serde_json::to_string_pretty(&value)
                    {
                        draft.body = TextEdit::new(pretty);
                    }
                })
                .build(p.k)
                .key("format-body"),
            );
        }
        let copied = body_text.clone();
        toolbar.push(
            icon_btn(
                &icons::OUTLINE_COPY,
                "Copy body",
                IconButtonVariant::GhostMuted,
            )
            .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
                tx.copy(copied.clone());
            })
            .build(p.k)
            .key("copy-body"),
        );
        toolbar.push(
            icon_btn(
                &icons::OUTLINE_TRASH,
                "Clear body",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, _: &mut Tx| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.body = TextEdit::new("");
                }
            })
            .build(p.k)
            .key("clear-body"),
        );

        let style = p.mono();
        let line_h = style.line_px();
        let gutter_w = 42.0;
        let line_count = body_text.split('\n').count().max(1);
        let gutter: Vec<El> = (1..=line_count)
            .map(|n| {
                row()
                    .key(format!("body-line-{n}"))
                    .w(gutter_w)
                    .h(line_h)
                    .center_y()
                    .child(
                        text(n.to_string())
                            .key(format!("body-line-no-{n}"))
                            .w(gutter_w)
                            .pr(10.0)
                            .font(style)
                            .color(p.muted().alpha(0.75))
                            .align(Align::End),
                    )
            })
            .collect();
        let mut spans = Vec::new();
        let mut offset = 0usize;
        for line in body_text.split('\n') {
            for mut span in crate::ui::response::json_line_spans(line.trim_end_matches('\r'), p) {
                span.start += offset as u32;
                span.end += offset as u32;
                spans.push(span);
            }
            offset += line.len() + 1;
        }
        let code = text_input(&draft.body, p.mono())
            .key("request-body")
            .pl(12.0)
            .grow(1.0)
            .min_w(0.0)
            .spans(spans)
            .no_wrap_range(0..body_text.len())
            .on_edit(|s: &mut PostmanState| &mut s.active_draft_mut().expect("draft").body)
            .on_submit(|s: &mut PostmanState, tx: &mut Tx| s.send_active(tx));
        let line_row = row()
            .key("body-editor-row")
            .w_full()
            .gap(0.0)
            .child(
                col()
                    .key("body-gutter")
                    .w(gutter_w)
                    .shrink()
                    .gap(0.0)
                    .children(gutter),
            )
            .child(
                el().key("body-gutter-divider")
                    .w(1.0)
                    .h_full()
                    .fill(crate::ui::response::hairline_ink(p))
                    .a11y_hidden(),
            )
            .child(code);
        col()
            .key("body-editor-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .py(6.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(line_row)
    };

    let subheader = row()
        .key("body-subheader")
        .w_full()
        .h(32.0)
        .shrink()
        .px(p.m.row_px)
        .gap(8.0)
        .center_y()
        .child(
            text(section_title)
                .key("body-subheader-title")
                .font(p.meta())
                .color(p.muted())
                .grow(1.0),
        )
        .children(toolbar);

    let content = col()
        .key("body-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .gap(0.0)
        .child(type_row)
        .child(hairline(p, "body-type-divider"))
        .child(subheader)
        .child(hairline(p, "body-subheader-divider"))
        .child(editor);

    surface::apply(content, p, SurfaceLevel::Card, p.m.radii.lg)
}

pub(crate) fn script_panel(s: &PostmanState, p: Paint) -> El {
    let draft = s.active_draft().expect("active request draft");
    let enabled = SettingsRow::new("script-enabled-row", "Run pre-request script")
        .switch(draft.script_enabled, |s: &mut PostmanState, on| {
            if let Some(draft) = s.active_draft_mut() {
                draft.script_enabled = on;
            }
        })
        .build(p);

    let script = TextArea::new(&draft.script)
        .rows(4)
        .width(None)
        .return_inserts_newline(true)
        .label("Pre-request script")
        .placeholder("setHeader(\"X-Client\", \"apicraft\");\nsetQuery(\"source\", \"rune\");")
        .on_edit(|s: &mut PostmanState| &mut s.active_draft_mut().expect("draft").script)
        .on_submit(|s: &mut PostmanState, tx: &mut Tx| s.send_active(tx))
        .build(p.k)
        .key("script");

    let mut editor = col()
        .key("script-editor")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .shrink()
        .gap(8.0)
        .child(script);
    if !draft.script_output.text.is_empty() {
        let output = TextArea::new(&draft.script_output)
            .rows(2)
            .width(None)
            .read_only(true)
            .label("Script output")
            .on_edit(|s: &mut PostmanState| &mut s.active_draft_mut().expect("draft").script_output)
            .build(p.k)
            .key("script-output");
        editor = editor.child(output);
    }

    let help = col()
        .key("script-help")
        .w(310.0)
        .shrink()
        .gap(6.0)
        .child(
            text("Pre-request scripts run in a sandboxed rune-psychoscript VM before the request is sent.")
                .key("script-help-copy")
                .font(p.description())
                .color(p.muted())
                .wrap(),
        )
        .child(
            text("setHeader(name, value)\nsetQuery(name, value)\ngetEnv(name)")
                .key("script-help-api")
                .font(p.mono())
                .color(p.text()),
        );

    let content = row()
        .key("script-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(16.0)
        .px(p.m.row_px)
        .pt(8.0)
        .pb(10.0)
        .items_start()
        .child(editor)
        .child(help);

    let panel = col()
        .key("script-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .child(enabled)
        .child(hairline(p, "script-divider"))
        .child(content);
    surface::apply(panel, p, SurfaceLevel::Card, p.m.radii.lg)
}

/// Auth tab: configure authentication for the request (Basic Auth, Bearer Token, API Key).
pub(crate) fn auth_panel(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let draft = s.active_draft().expect("active request draft");
    let options: Vec<anomaly_rune_ui::PickerOption> = AuthType::ALL
        .iter()
        .map(|at| anomaly_rune_ui::PickerOption::new(at.id(), at.label()))
        .collect();

    let auth_type = Picker::new(
        "auth-type-picker",
        &options,
        Some(draft.auth.auth_type.id()),
        &draft.auth_picker,
        |s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active request draft")
                .auth_picker
        },
    )
    .style(PickerStyle::Field)
    .label("Auth type")
    .width(180.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            draft.auth.auth_type = AuthType::from_id(id);
        }
    })
    .build(p, layer);

    let type_row = SettingsRow::new("auth-type-row", "Auth")
        .description("Request authentication type.")
        .control(auth_type)
        .build(p);

    // Basic Auth fields
    let basic = col()
        .key("auth-basic")
        .w_full()
        .gap(8.0)
        .px(12.0)
        .py(12.0)
        .child(
            TextInput::new(&draft.auth.username)
                .label("Username")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").auth.username
                })
                .build(p.k)
                .key("auth-username"),
        )
        .child(
            TextInput::new(&draft.auth.password)
                .label("Password")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").auth.password
                })
                .build(p.k)
                .key("auth-password"),
        );

    // Bearer Token field
    let bearer = col()
        .key("auth-bearer")
        .w_full()
        .gap(8.0)
        .px(12.0)
        .py(12.0)
        .child(
            TextInput::new(&draft.auth.token)
                .label("Token")
                .placeholder("Bearer token")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").auth.token
                })
                .build(p.k)
                .key("auth-token"),
        );

    // API Key location picker
    let api_key_location_options: Vec<anomaly_rune_ui::PickerOption> = vec![
        anomaly_rune_ui::PickerOption::new("header", "Header"),
        anomaly_rune_ui::PickerOption::new("query", "Query Param"),
    ];
    let api_key_location = Picker::new(
        "auth-api-key-location-picker",
        &api_key_location_options,
        Some(match draft.auth.api_key_location {
            ApiKeyLocation::Header => "header",
            ApiKeyLocation::Query => "query",
        }),
        &draft.auth_picker,
        |s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active request draft")
                .auth_picker
        },
    )
    .style(PickerStyle::Field)
    .label("Add to")
    .width(180.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            draft.auth.api_key_location = match id {
                "query" => ApiKeyLocation::Query,
                _ => ApiKeyLocation::Header,
            };
        }
    })
    .build(p, layer);

    // API Key fields
    let api_key = col()
        .key("auth-api-key")
        .w_full()
        .gap(8.0)
        .px(12.0)
        .py(12.0)
        .child(
            TextInput::new(&draft.auth.api_key)
                .label("Key")
                .placeholder("Header name or query param name")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").auth.api_key
                })
                .build(p.k)
                .key("auth-api-key-name"),
        )
        .child(
            TextInput::new(&draft.auth.api_key_value)
                .label("Value")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").auth.api_key_value
                })
                .build(p.k)
                .key("auth-api-key-value"),
        )
        .child(
            row()
                .key("auth-api-key-location-row")
                .w_full()
                .gap(8.0)
                .child(api_key_location),
        );

    let content = match draft.auth.auth_type {
        AuthType::None => col()
            .key("auth-none")
            .w_full()
            .h(REQUEST_PANEL_H)
            .min_h(0.0)
            .px(12.0)
            .py(12.0)
            .child(
                text("No authentication")
                    .key("auth-none-hint")
                    .font(p.description())
                    .color(p.muted()),
            ),
        AuthType::BasicAuth => basic,
        AuthType::BearerToken => bearer,
        AuthType::ApiKey => api_key,
    };

    let panel = col()
        .key("auth-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .gap(8.0)
        .px(12.0)
        .child(type_row)
        .child(content);

    surface::apply(panel, p, SurfaceLevel::Card, p.m.radii.lg)
}

pub(crate) fn request_tab(tab: RequestTab, active: bool, p: Paint) -> El {
    let ink = if active { p.text() } else { p.muted() };
    let font = if active { p.strong() } else { p.row_title() };
    let accent = p.k.c.text_accent;
    let item = col()
        .key(tab.key())
        .px(12.0)
        .pt(6.0)
        .pb(7.0)
        .gap(0.0)
        .radius(p.m.radii.sm)
        .continuous_corners()
        .child(text(tab.label()).key("label").font(font).color(ink))
        .child(
            el().key("underline")
                .mt(5.0)
                .w_full()
                .h(2.0)
                .radius(1.0)
                .fill(if active { accent } else { accent.alpha(0.0) })
                .a11y_hidden(),
        );
    p.k.interactive(item)
        .role("tab")
        .label(tab.label())
        .checked(active)
        .focusable(true)
        .focus_ring(2.0, 2.0, p.k.c.border_focus)
        .on_press(move |s: &mut PostmanState| {
            if let Some(draft) = s.active_draft_mut() {
                draft.active_tab = tab;
            }
        })
}

pub(crate) fn request_tabs(s: &PostmanState, p: Paint) -> El {
    let active = s.active_draft().expect("active request draft").active_tab;
    let tabs: Vec<El> = RequestTab::ALL
        .iter()
        .map(|tab| request_tab(*tab, active == *tab, p))
        .collect();
    let list = row()
        .key("request-tab-list")
        .gap(2.0)
        .items_center()
        .children(tabs);
    let trailing = match active {
        RequestTab::Headers => icon_btn(&icons::PLUS, "Add header", IconButtonVariant::GhostMuted)
            .on_press(|s: &mut PostmanState, _: &mut Tx| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.add_header();
                }
            })
            .build(p.k)
            .key("add-header"),
        RequestTab::Params => {
            icon_btn(&icons::PLUS, "Add parameter", IconButtonVariant::GhostMuted)
                .on_press(|s: &mut PostmanState, _: &mut Tx| {
                    if let Some(draft) = s.active_draft_mut() {
                        draft.add_param();
                    }
                })
                .build(p.k)
                .key("add-param")
        }
        RequestTab::Body => caption(p, "Plain text · POST / PUT / PATCH"),
        RequestTab::Script => caption(p, "rune-psychoscript · 250 ms · 64 MB"),
        RequestTab::Auth => caption(p, "Basic Auth · Bearer Token · API Key"),
        RequestTab::Tests => caption(p, "Tests · pm.test API"),
    };
    row()
        .key("request-tabs")
        .w_full()
        .gap(8.0)
        .center_y()
        .justify_between()
        .child(list)
        .child(trailing)
}

/// Tests tab: write and run post-response test assertions using a pm.test API.
pub(crate) fn tests_panel(s: &PostmanState, p: Paint) -> El {
    let draft = s.active_draft().expect("active request draft");

    let enabled = SettingsRow::new("tests-enabled-row", "Run tests after request")
        .switch(draft.tests_enabled, |s: &mut PostmanState, on| {
            if let Some(draft) = s.active_draft_mut() {
                draft.tests_enabled = on;
            }
        })
        .build(p);

    let tests = TextArea::new(&draft.tests)
        .rows(8)
        .width(None)
        .return_inserts_newline(true)
        .label("Test script")
        .placeholder("pm.test(\"Status code is 200\", function () {\n  pm.response.to.have.status(200);\n});")
        .on_edit(|s: &mut PostmanState| &mut s.active_draft_mut().expect("draft").tests)
        .build(p.k)
        .key("tests");

    let content = col()
        .key("tests-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .gap(8.0)
        .px(12.0)
        .pt(8.0)
        .child(enabled)
        .child(tests);

    surface::apply(content, p, SurfaceLevel::Card, p.m.radii.lg)
}

pub(crate) fn request_tab_panel(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    match s.active_draft().expect("active request draft").active_tab {
        RequestTab::Headers => headers_panel(s, p),
        RequestTab::Params => params_panel(s, p),
        RequestTab::Body => body_panel(s, p, layer),
        RequestTab::Script => script_panel(s, p),
        RequestTab::Auth => auth_panel(s, p, layer),
        RequestTab::Tests => tests_panel(s, p),
    }
}
