//! Request tabs, URL bar and Headers / Body / Script editor panels.

use anomaly_rune_ui::surface;
use anomaly_rune_ui::{
    Button, ButtonTone, Paint, Picker, PickerStyle, SettingsRow, SurfaceLevel, caption,
};
use rune::{Color, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{CodeEditor, IconButtonVariant, TextArea, TextInput};
use rune_theme_opencode::icons;

use crate::state::{
    ApiKeyLocation, AuthType, BodyType, BulkTarget, ContextKind, Dialog, HeaderRow, MethodChoice,
    PostmanState, RequestTab,
};
use crate::ui::request_extras::{
    aws_panel, oauth_panel, request_settings_panel, variable_picker, variable_status_bar,
};
use crate::ui::{REQUEST_PANEL_H, hairline, icon_btn, method_color};
use anomaly_rune_ui::PickerState;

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
                    .on_press(move |s: &mut PostmanState| s.open_request(id))
                    .on_secondary_press(move |s: &mut PostmanState, ev, tx| {
                        let entries = crate::ui::context_menu::tab_entries();
                        s.open_context_menu_as(ContextKind::RequestTab, id, ev.x, ev.y, &entries);
                        tx.instant();
                    }),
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

    let generate = icon_btn(
        &icons::CODE,
        "Generate code for this request",
        IconButtonVariant::GhostMuted,
    )
    .on_press(|s: &mut PostmanState, tx: &mut Tx| {
        let target = s.codegen_target;
        let code = crate::codegen::generate_code(s, target);
        s.dialog = Some(Dialog::CodeGen { target, code });
        tx.instant();
    })
    .build(p.k)
    .key("generate-code");

    let send = if draft.in_flight {
        Button::new("Cancel")
            .tone(ButtonTone::Danger)
            .key("cancel-request")
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.cancel.cancel();
                }
                tx.instant();
            })
            .build(p)
    } else {
        Button::new("Send")
            .tone(ButtonTone::Primary)
            .key("send")
            .on_press(|s: &mut PostmanState, tx: &mut Tx| s.send_active(tx))
            .build(p)
    };

    let variable_insert_picker = variable_picker(s, p, layer);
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
        .child(variable_insert_picker)
        .child(generate)
        .child(send);
    let bar = surface::apply(bar, p, SurfaceLevel::Card, p.m.radii.lg);
    col()
        .key("request-bar-wrap")
        .w_full()
        .gap(4.0)
        .child(bar)
        .children(variable_status_bar(s, p))
}

struct KvPanelConfig {
    singular: &'static str,
    plural: &'static str,
    bulk_target: BulkTarget,
    get_rows: fn(&mut PostmanState) -> &mut Vec<HeaderRow>,
    add_row: fn(&mut PostmanState),
    remove_row: fn(&mut PostmanState, usize),
    add_key: &'static str,
    add_help: &'static str,
    remove_help: &'static str,
}

/// Shared key/value editor used by both the Headers and Params tabs.
fn kv_panel(p: Paint, cfg: &KvPanelConfig, rows: &[HeaderRow]) -> El {
    let singular = cfg.singular;
    let plural = cfg.plural;
    let bulk_target = cfg.bulk_target;
    let get_rows = cfg.get_rows;
    let add_row = cfg.add_row;
    let remove_row = cfg.remove_row;
    let labels = row()
        .key(format!("{plural}-columns"))
        .w_full()
        .px(12.0)
        .pt(8.0)
        .pb(2.0)
        .gap(8.0)
        .center_y()
        .child(
            text("Key")
                .key(format!("{singular}-key-label"))
                .font(p.meta())
                .color(p.muted())
                .w(240.0),
        )
        .child(
            text("Value")
                .key(format!("{singular}-value-label"))
                .font(p.meta())
                .color(p.muted())
                .grow(1.0),
        )
        .child(
            icon_btn(
                &icons::CODE_LINES,
                "Bulk edit",
                IconButtonVariant::GhostMuted,
            )
            .on_press(move |s: &mut PostmanState, _: &mut Tx| {
                s.open_bulk_edit(bulk_target);
            })
            .build(p.k)
            .key(format!("bulk-edit-{plural}")),
        )
        .child(
            icon_btn(&icons::PLUS, cfg.add_help, IconButtonVariant::GhostMuted)
                .on_press(move |s: &mut PostmanState, _: &mut Tx| add_row(s))
                .build(p.k)
                .key(cfg.add_key),
        );

    let rendered: Vec<El> = rows
        .iter()
        .enumerate()
        .map(|(index, row_data)| {
            let name = TextInput::new(&row_data.name)
                .placeholder("Key")
                .label("Key")
                .width(Some(240.0))
                .on_edit(move |s: &mut PostmanState| &mut get_rows(s)[index].name)
                .build(p.k)
                .key(format!("{singular}-name-{index}"));
            let value = TextInput::new(&row_data.value)
                .placeholder("Value")
                .label("Value")
                .width(None)
                .on_edit(move |s: &mut PostmanState| &mut get_rows(s)[index].value)
                .build(p.k)
                .key(format!("{singular}-value-{index}"));
            let remove = icon_btn(
                &icons::TRASH,
                cfg.remove_help,
                IconButtonVariant::GhostDanger,
            )
            .on_press(move |s: &mut PostmanState, _: &mut Tx| remove_row(s, index))
            .build(p.k)
            .key(format!("{singular}-remove-{index}"));
            row()
                .key(format!("{singular}-row-{index}"))
                .w_full()
                .px(12.0)
                .py(5.0)
                .gap(8.0)
                .center_y()
                .child(name)
                .child(
                    col()
                        .key(format!("{singular}-value-wrap-{index}"))
                        .grow(1.0)
                        .min_w(0.0)
                        .shrink()
                        .child(value),
                )
                .child(remove)
        })
        .collect();
    let list = col()
        .key(format!("{plural}-list"))
        .w_full()
        .gap(0.0)
        .pb(6.0)
        .children(rendered);
    let viewport = col()
        .key(format!("{plural}-viewport"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list);
    let list_area = rune_kit::scroll_bar(
        p.k,
        &format!("{plural}-area"),
        &format!("{plural}-viewport"),
        viewport,
    )
    .w_full()
    .grow(1.0)
    .min_h(0.0);

    let panel = col()
        .key(format!("{plural}-panel"))
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .child(labels)
        .child(list_area);
    surface::apply(panel, p, SurfaceLevel::Card, p.m.radii.lg)
}

pub(crate) fn headers_panel(s: &PostmanState, p: Paint) -> El {
    kv_panel(
        p,
        &KvPanelConfig {
            singular: "header",
            plural: "headers",
            bulk_target: BulkTarget::Headers,
            get_rows: |s| &mut s.active_draft_mut().expect("draft").headers,
            add_row: |s| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.add_header();
                }
            },
            remove_row: |s, index| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.remove_header(index);
                }
            },
            add_key: "add-header",
            add_help: "Add header",
            remove_help: "Remove header",
        },
        &s.active_draft().expect("active request draft").headers,
    )
}

/// Params tab: URL query parameters, always appended to the request URL.
pub(crate) fn params_panel(s: &PostmanState, p: Paint) -> El {
    kv_panel(
        p,
        &KvPanelConfig {
            singular: "param",
            plural: "params",
            bulk_target: BulkTarget::QueryParams,
            get_rows: |s| &mut s.active_draft_mut().expect("draft").query_params,
            add_row: |s| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.add_query_param();
                }
            },
            remove_row: |s, index| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.remove_query_param(index);
                }
            },
            add_key: "add-param-row",
            add_help: "Add parameter",
            remove_help: "Remove parameter",
        },
        &s.active_draft().expect("active request draft").query_params,
    )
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
    let section_title = match draft.body_type {
        BodyType::UrlEncoded | BodyType::MultipartForm => "Key / Value",
        BodyType::Binary => "Binary Body",
        BodyType::Graphql => "GraphQL Request",
        _ => "Raw Request Body",
    };

    let mut toolbar: Vec<El> = Vec::new();
    let editor: El = if is_kv {
        toolbar.push(
            icon_btn(
                &icons::CODE_LINES,
                "Bulk edit form fields",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, _: &mut Tx| {
                s.open_bulk_edit(BulkTarget::BodyParams);
            })
            .build(p.k)
            .key("bulk-edit-body"),
        );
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
        let is_multipart = draft.body_type == BodyType::MultipartForm;
        let rows: Vec<El> = draft
            .params
            .iter()
            .enumerate()
            .map(|(index, param)| {
                let name = TextInput::new(&param.name)
                    .placeholder("Key")
                    .label("Key")
                    .width(Some(200.0))
                    .on_edit(move |s: &mut PostmanState| {
                        &mut s.active_draft_mut().expect("draft").params[index].name
                    })
                    .build(p.k)
                    .key(format!("body-kv-name-{index}"));

                let value_control: El = if is_multipart && param.is_file {
                    // File upload mode: show file path + browse button + switch back to text.
                    let display_name: String = param
                        .file_name
                        .as_deref()
                        .filter(|n| !n.is_empty())
                        .map(|s| s.to_owned())
                        .or_else(|| {
                            param
                                .file_path
                                .as_deref()
                                .and_then(|p| p.file_name())
                                .map(|n| n.to_string_lossy().into_owned())
                        })
                        .unwrap_or_else(|| "(no file selected)".to_owned());
                    let file_label = text(display_name)
                        .key(format!("body-kv-file-name-{index}"))
                        .font(p.meta())
                        .color(p.text())
                        .shrink()
                        .truncate();
                    let browse = icon_btn(
                        &icons::OPEN_FILE,
                        "Select file",
                        IconButtonVariant::GhostMuted,
                    )
                    .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
                        let options = FileDialogOptions {
                            title: "Select file to upload".to_owned(),
                            ..FileDialogOptions::default()
                        };
                        tx.open_file(options, move |s: &mut PostmanState, result, _tx| {
                            if let Ok(Some(path)) = result
                                && let Some(draft) = s.active_draft_mut()
                                && let Some(param) = draft.params.get_mut(index)
                            {
                                param.is_file = true;
                                param.file_path = Some(path.clone());
                                param.file_name = Some(
                                    path.file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .to_string(),
                                );
                            }
                        });
                    })
                    .build(p.k)
                    .key(format!("body-kv-browse-{index}"));
                    let toggle_text = icon_btn(
                        &icons::PENCIL_LINE,
                        "Switch to text mode",
                        IconButtonVariant::GhostMuted,
                    )
                    .on_press(move |s: &mut PostmanState, _: &mut Tx| {
                        if let Some(draft) = s.active_draft_mut()
                            && let Some(param) = draft.params.get_mut(index)
                        {
                            param.is_file = false;
                        }
                    })
                    .build(p.k)
                    .key(format!("body-kv-toggle-text-{index}"));
                    row()
                        .key(format!("body-kv-value-file-{index}"))
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(file_label)
                        .child(browse)
                        .child(toggle_text)
                } else {
                    let mut value = TextInput::new(&param.value)
                        .placeholder("Value")
                        .label("Value")
                        .width(None)
                        .on_edit(move |s: &mut PostmanState| {
                            &mut s.active_draft_mut().expect("draft").params[index].value
                        });

                    // For multipart, attach the file-mode toggle inside the field's trailing
                    // slot: a sibling after a `width(None)` (100%) TextInput gets pushed out.
                    if is_multipart {
                        let toggle_file = icon_btn(
                            &icons::FILE_DOCUMENT,
                            "Switch to file mode",
                            IconButtonVariant::GhostMuted,
                        )
                        .on_press(move |s: &mut PostmanState, _: &mut Tx| {
                            if let Some(draft) = s.active_draft_mut()
                                && let Some(param) = draft.params.get_mut(index)
                            {
                                param.is_file = true;
                                param.value = TextEdit::new("");
                            }
                        })
                        .build(p.k)
                        .key(format!("body-kv-toggle-file-{index}"));
                        value = value.trailing(toggle_file);
                    }

                    value.build(p.k).key(format!("body-kv-value-{index}"))
                };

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
                            .child(value_control),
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
    } else if draft.body_type == BodyType::Binary {
        let display = draft
            .binary_file_path
            .as_ref()
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_else(|| "(no file selected)".to_owned());
        let choose = Button::new("Select file")
            .size(anomaly_rune_ui::ButtonSize::Small)
            .key("binary-choose-file")
            .on_press(|_s: &mut PostmanState, tx: &mut Tx| {
                let options = FileDialogOptions {
                    title: "Select binary body file".to_owned(),
                    ..FileDialogOptions::default()
                };
                tx.open_file(options, |s: &mut PostmanState, result, _tx| {
                    if let Ok(Some(path)) = result
                        && let Some(draft) = s.active_draft_mut()
                    {
                        draft.binary_file_path = Some(path);
                    }
                });
            })
            .build(p);
        col()
            .key("binary-body-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(8.0)
            .px(12.0)
            .py(10.0)
            .child(
                text(display)
                    .key("binary-file-path")
                    .font(p.description())
                    .color(p.text())
                    .wrap_anywhere(),
            )
            .child(choose)
            .child(
                TextInput::new(&draft.binary_content_type)
                    .label("Content-Type")
                    .placeholder("Auto-detect from extension (default application/octet-stream)")
                    .width(None)
                    .on_edit(|s: &mut PostmanState| {
                        &mut s.active_draft_mut().expect("draft").binary_content_type
                    })
                    .build(p.k)
                    .key("binary-content-type"),
            )
    } else if draft.body_type == BodyType::Graphql {
        let query_editor = CodeEditor::new(&draft.body)
            .plain()
            .wrap(true)
            .internal_scroll(false)
            .padding(12.0, 6.0)
            .key("request-body")
            .label("GraphQL query")
            .on_edit(|s: &mut PostmanState| &mut s.active_draft_mut().expect("draft").body)
            .build(p.k);
        let variables_editor = CodeEditor::new(&draft.graphql_variables)
            .language("json")
            .height(84.0)
            .padding(10.0, 4.0)
            .scroll_bar(true)
            .label("GraphQL variables (JSON)")
            .on_edit(|s: &mut PostmanState| {
                &mut s.active_draft_mut().expect("draft").graphql_variables
            })
            .build(p.k)
            .key("graphql-variables");
        col()
            .key("graphql-body-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(4.0)
            .child(
                col()
                    .key("graphql-query-viewport")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(query_editor),
            )
            .child(variables_editor)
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

        let language = match draft.body_type {
            BodyType::Json => Some("json"),
            BodyType::Xml => Some("xml"),
            BodyType::Html => Some("html"),
            BodyType::JavaScript => Some("javascript"),
            BodyType::RawText => crate::ui::response::detect_body_language(body_text),
            _ => None,
        };
        let mut editor = CodeEditor::new(&draft.body)
            .plain()
            .wrap(true)
            .internal_scroll(false)
            .padding(12.0, 6.0)
            .key("request-body")
            .label("Request body")
            .on_edit(|s: &mut PostmanState| &mut s.active_draft_mut().expect("draft").body)
            .on_submit(|s: &mut PostmanState, tx: &mut Tx| s.send_active(tx));
        if let Some(lang) = language {
            editor = editor.language(lang);
        }
        col()
            .key("body-editor-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(editor.build(p.k))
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

    let raw_content_type_row = if matches!(
        draft.body_type,
        BodyType::Json
            | BodyType::Xml
            | BodyType::Html
            | BodyType::JavaScript
            | BodyType::RawText
            | BodyType::None
    ) {
        Some(
            row()
                .key("raw-content-type-row")
                .w_full()
                .h(34.0)
                .shrink()
                .px(p.m.row_px)
                .gap(8.0)
                .center_y()
                .child(
                    text("Content-Type")
                        .key("raw-content-type-label")
                        .font(p.meta())
                        .color(p.muted()),
                )
                .child(
                    TextInput::new(&draft.raw_content_type)
                        .label("Content-Type override")
                        .placeholder("Optional, e.g. application/yaml")
                        .width(None)
                        .on_edit(|s: &mut PostmanState| {
                            &mut s.active_draft_mut().expect("draft").raw_content_type
                        })
                        .build(p.k)
                        .key("raw-content-type"),
                ),
        )
    } else {
        None
    };
    let content = col()
        .key("body-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .gap(0.0)
        .child(type_row)
        .child(hairline(p, "body-type-divider"))
        .children(raw_content_type_row)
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

    let script = CodeEditor::new(&draft.script)
        .language("javascript")
        .height(92.0)
        .padding(10.0, 4.0)
        .scroll_bar(true)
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
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .px(12.0)
        .py(10.0)
        .child(
            text("Username")
                .key("auth-username-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(
            TextInput::new(&draft.auth.username)
                .label("Username")
                .placeholder("Username")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").auth.username
                })
                .build(p.k)
                .key("auth-username"),
        )
        .child(
            text("Password")
                .key("auth-password-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(
            TextInput::new(&draft.auth.password)
                .label("Password")
                .placeholder("Password")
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
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .px(12.0)
        .py(10.0)
        .child(
            text("Token")
                .key("auth-token-label")
                .font(p.meta())
                .color(p.muted()),
        )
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
    let bearer = {
        let token = draft.auth.token.text.trim();
        if token.matches('.').count() >= 2 {
            let message = match crate::state::auth::jwt_summary(token) {
                Some(summary) => summary,
                None => match crate::state::auth::decode_jwt(token) {
                    Ok(_) => "JWT decoded".to_owned(),
                    Err(error) => format!("Invalid JWT: {error}"),
                },
            };
            bearer.child(
                text(message)
                    .key("auth-jwt-summary")
                    .font(p.description())
                    .color(p.text())
                    .wrap(),
            )
        } else {
            bearer
        }
    };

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
        &draft.auth_key_location_picker,
        |s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active request draft")
                .auth_key_location_picker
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
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .px(12.0)
        .py(10.0)
        .child(
            text("Key")
                .key("auth-api-key-name-label")
                .font(p.meta())
                .color(p.muted()),
        )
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
            text("Value")
                .key("auth-api-key-value-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(
            TextInput::new(&draft.auth.api_key_value)
                .label("Value")
                .placeholder("API key value")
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
            .grow(1.0)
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
        AuthType::DigestAuth => basic,
        AuthType::OAuth2 => oauth_panel(s, draft, p, layer),
        AuthType::AwsSigV4 => aws_panel(draft, p),
    };
    let inherit_row = SettingsRow::new("auth-inherit-row", "Inherit authentication")
        .description("Use collection/folder auth when this request has no auth type.")
        .switch(draft.auth_inherit, |s: &mut PostmanState, on| {
            if let Some(draft) = s.active_draft_mut() {
                draft.auth_inherit = on;
            }
        })
        .build(p);

    let panel = col()
        .key("auth-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .gap(4.0)
        .px(12.0)
        .child(type_row)
        .child(inherit_row)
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
        .child(
            text(tab.label())
                .key(format!("{}-label", tab.key()))
                .font(font)
                .color(ink),
        )
        .child(
            el().key(format!("{}-underline", tab.key()))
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
        RequestTab::Headers => caption(p, "Key · Value"),
        RequestTab::Params => icon_btn(
            &icons::ARROW_LEFT,
            "Import query parameters from URL",
            IconButtonVariant::GhostMuted,
        )
        .on_press(|s: &mut PostmanState, _: &mut Tx| {
            if let Some(draft) = s.active_draft_mut() {
                draft.import_query_params_from_url();
            }
        })
        .build(p.k)
        .key("import-query-from-url"),
        RequestTab::Body => caption(p, "JSON · Form · Raw text"),
        RequestTab::Script => caption(p, "rune-psychoscript · 250 ms · 64 MiB"),
        RequestTab::Auth => caption(p, "Basic Auth · Bearer Token · API Key · Digest Auth"),
        RequestTab::Tests => caption(p, "Assertions · pm.assert API"),
        RequestTab::Variables => caption(p, "Response Variables"),
        RequestTab::Description => caption(p, "Request docs & tags"),
        RequestTab::Settings => caption(p, "Per-request overrides"),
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

/// Tests tab: write and run post-response test assertions using `pm.assert`.
pub(crate) fn tests_panel(s: &PostmanState, p: Paint) -> El {
    let draft = s.active_draft().expect("active request draft");

    let enabled = SettingsRow::new("tests-enabled-row", "Run tests after request")
        .switch(draft.tests_enabled, |s: &mut PostmanState, on| {
            if let Some(draft) = s.active_draft_mut() {
                draft.tests_enabled = on;
            }
        })
        .build(p);

    let tests = CodeEditor::new(&draft.tests)
        .language("javascript")
        .height(148.0)
        .padding(10.0, 4.0)
        .scroll_bar(true)
        .label("Test script")
        .placeholder("pm.assert(pm_response_status_code == \"200\", \"Status code is 200\");")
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

pub(crate) fn variables_panel(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let draft = s.active_draft().expect("active request draft");

    // Source picker options.
    let source_options: Vec<anomaly_rune_ui::PickerOption> = vec![
        anomaly_rune_ui::PickerOption::new("jsonpath", "JSON Path ($.a.b)"),
        anomaly_rune_ui::PickerOption::new("regex", "Regular Expression"),
        anomaly_rune_ui::PickerOption::new("header", "Response Header"),
    ];

    let rows: Vec<El> = (0..draft.response_variables.len())
        .map(|index| {
            let name_input = TextInput::new(&draft.response_variables[index].name)
                .placeholder("Variable name")
                .label("Name")
                .width(Some(180.0))
                .on_edit(move |s: &mut PostmanState| match s.active_draft_mut() {
                    Some(draft) => &mut draft.response_variables[index].name,
                    _ => unreachable!("active draft must exist"),
                })
                .build(p.k)
                .key(format!("var-name-{index}"));

            let source_label = match draft.response_variables[index].source {
                crate::state::ResponseVariableSource::JsonPath => "jsonpath",
                crate::state::ResponseVariableSource::Regex => "regex",
                crate::state::ResponseVariableSource::Header => "header",
            };
            let source_picker = Picker::new(
                format!("var-source-picker-{index}"),
                &source_options,
                Some(source_label),
                &draft.variable_pickers[index],
                move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("draft").variable_pickers[index]
                },
            )
            .style(PickerStyle::Field)
            .width(150.0)
            .on_choose(move |s: &mut PostmanState, id, _: &mut Tx| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.response_variables[index].source = match id {
                        "regex" => crate::state::ResponseVariableSource::Regex,
                        "header" => crate::state::ResponseVariableSource::Header,
                        _ => crate::state::ResponseVariableSource::JsonPath,
                    };
                }
            })
            .build(p, layer)
            .key(format!("var-source-{index}"));

            let expression_input = TextInput::new(&draft.response_variables[index].expression)
                .placeholder("Expression")
                .label("Expression")
                .width(None)
                .on_edit(move |s: &mut PostmanState| match s.active_draft_mut() {
                    Some(draft) => &mut draft.response_variables[index].expression,
                    _ => unreachable!("active draft must exist"),
                })
                .build(p.k)
                .key(format!("var-expression-{index}"));

            let remove = icon_btn(
                &icons::TRASH,
                "Remove variable",
                IconButtonVariant::GhostDanger,
            )
            .on_press(move |s: &mut PostmanState, _: &mut Tx| {
                if let Some(draft) = s.active_draft_mut() {
                    draft.response_variables.remove(index);
                    draft.variable_pickers.remove(index);
                }
            })
            .build(p.k)
            .key(format!("var-remove-{index}"));

            row()
                .key(format!("var-row-{index}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(name_input)
                .child(source_picker)
                .child(
                    col()
                        .key(format!("var-expression-wrap-{index}"))
                        .grow(1.0)
                        .min_w(0.0)
                        .shrink()
                        .child(expression_input),
                )
                .child(remove)
        })
        .collect();

    let add = icon_btn(&icons::PLUS, "Add variable", IconButtonVariant::GhostMuted)
        .on_press(move |s: &mut PostmanState, _: &mut Tx| {
            if let Some(draft) = s.active_draft_mut() {
                draft
                    .response_variables
                    .push(crate::state::ResponseVariable::new(
                        String::new(),
                        crate::state::ResponseVariableSource::JsonPath,
                        String::new(),
                    ));
                draft.variable_pickers.push(PickerState::new());
            }
        })
        .build(p.k)
        .key("add-variable");

    let list = col()
        .key("variables-list")
        .w_full()
        .gap(4.0)
        .pb(6.0)
        .children(rows);
    let viewport = col()
        .key("variables-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list);
    let area = rune_kit::scroll_bar(p.k, "variables-area", "variables-viewport", viewport)
        .w_full()
        .grow(1.0)
        .min_h(0.0);

    let content = col()
        .key("variables-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .gap(8.0)
        .px(12.0)
        .pt(8.0)
        .child(
            row()
                .key("variables-toolbar")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text("Extract values from responses for reuse in subsequent requests")
                        .key("variables-hint")
                        .font(p.description())
                        .color(p.muted()),
                )
                .child(el().key("variables-spacer").grow(1.0))
                .child(add),
        )
        .child(area);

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
        RequestTab::Variables => variables_panel(s, p, layer),
        RequestTab::Description => description_panel(s, p),
        RequestTab::Settings => request_settings_panel(s, p, layer),
    }
}

/// Description tab: request documentation and tags (searchable from the sidebar).
pub(crate) fn description_panel(s: &PostmanState, p: Paint) -> El {
    let draft = s.active_draft().expect("active request draft");
    let description = TextArea::new(&draft.description)
        .rows(5)
        .width(None)
        .label("Description")
        .placeholder("What does this request do? Markdown is kept as plain text.")
        .on_edit(|s: &mut PostmanState| {
            &mut s.active_draft_mut().expect("active draft").description
        })
        .build(p.k)
        .key("request-description");

    let tag_rows: Vec<El> = draft
        .tags
        .iter()
        .enumerate()
        .map(|(index, tag)| {
            let input = TextInput::new(tag)
                .placeholder("Tag name")
                .width(None)
                .on_edit(move |s: &mut PostmanState| {
                    &mut s.active_draft_mut().expect("active draft").tags[index]
                })
                .build(p.k)
                .key(format!("tag-input-{index}"));
            let remove = icon_btn(
                &icons::CLOSE_SMALL,
                "Remove tag",
                IconButtonVariant::GhostDanger,
            )
            .on_press(move |s: &mut PostmanState| {
                if let Some(draft) = s.active_draft_mut()
                    && index < draft.tags.len()
                {
                    draft.tags.remove(index);
                }
            })
            .build(p.k)
            .key(format!("tag-remove-{index}"));
            row()
                .key(format!("tag-row-{index}"))
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    col()
                        .key("tag-input-wrap")
                        .grow(1.0)
                        .min_w(0.0)
                        .child(input),
                )
                .child(remove)
        })
        .collect();
    let tags_list: El = if tag_rows.is_empty() {
        text("No tags yet")
            .key("tags-empty")
            .font(p.description())
            .color(p.muted())
    } else {
        col().key("tags-list").w_full().gap(4.0).children(tag_rows)
    };
    let add_tag = Button::new("Add tag")
        .size(anomaly_rune_ui::ButtonSize::Small)
        .key("add-tag")
        .on_press(|s: &mut PostmanState| {
            if let Some(draft) = s.active_draft_mut() {
                draft.tags.push(TextEdit::new(""));
            }
        })
        .build(p);
    let tags_col = col()
        .key("tags-column")
        .w(260.0)
        .shrink()
        .h_full()
        .gap(6.0)
        .child(
            text("Tags")
                .key("tags-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(
            col()
                .key("tags-viewport")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(tags_list),
        )
        .child(add_tag);

    let content = row()
        .key("description-panel")
        .w_full()
        .h(REQUEST_PANEL_H)
        .min_h(0.0)
        .gap(12.0)
        .px(12.0)
        .py(8.0)
        .child(
            col()
                .key("description-column")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .gap(6.0)
                .child(
                    text("Description")
                        .key("description-label")
                        .font(p.meta())
                        .color(p.muted()),
                )
                .child(description),
        )
        .child(tags_col);

    surface::apply(content, p, SurfaceLevel::Card, p.m.radii.lg)
}
