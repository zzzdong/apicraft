//! Workspace, rename and environment editor modals.

use anomaly_rune_ui::{
    Button, ButtonSize, ButtonTone, Callout, ModalPanel, ModalSheet, ModalWidth, Paint, Picker,
    PickerStyle, ScrimBounds, SettingsRow,
};
use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{IconButtonVariant, TextArea, TextInput};
use rune_theme_opencode::icons;

use crate::state::{Dialog, EnvVarRow, MethodChoice, PostmanState, ProxyMode, SettingsDraft};
use crate::ui::{icon_btn, method_color, status_tone};

pub(crate) fn dialog_name_input(
    edit: &TextEdit,
    access: fn(&mut PostmanState) -> &mut TextEdit,
    key: &str,
    p: Paint,
) -> El {
    TextInput::new(edit)
        .large()
        .label("Name")
        .width(None)
        .on_edit(move |s: &mut PostmanState| access(s))
        .on_submit(|s: &mut PostmanState, tx: &mut Tx| {
            s.commit_dialog();
            tx.instant();
        })
        .build(p.k)
        .key(key)
}

fn settings_panel(draft: &SettingsDraft, cancel: El, p: Paint, layer: &mut Vec<El>) -> El {
    let options = ProxyMode::options();
    let picker = Picker::new(
        "settings-proxy-picker",
        &options,
        Some(draft.proxy_mode.id()),
        &draft.picker,
        |s: &mut PostmanState| match &mut s.dialog {
            Some(Dialog::Settings(draft)) => &mut draft.picker,
            _ => unreachable!("settings dialog is open"),
        },
    )
    .style(PickerStyle::Field)
    .label("Proxy mode")
    .width(180.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(Dialog::Settings(draft)) = &mut s.dialog {
            draft.proxy_mode = ProxyMode::from_id(id);
        }
    })
    .build(p, layer);

    let mode_row = SettingsRow::new("settings-proxy-row", "Proxy")
        .description("Route HTTP requests through the environment, direct, or a custom proxy.")
        .control(picker)
        .build(p);
    let proxy_url = TextInput::new(&draft.proxy_url)
        .large()
        .label("Proxy URL")
        .placeholder("http://127.0.0.1:8080")
        .width(None)
        .on_edit(|s: &mut PostmanState| match &mut s.dialog {
            Some(Dialog::Settings(draft)) => &mut draft.proxy_url,
            _ => unreachable!("settings dialog is open"),
        })
        .build(p.k)
        .key("settings-proxy-url");
    let no_proxy = TextInput::new(&draft.no_proxy)
        .large()
        .label("NO_PROXY")
        .placeholder("localhost, 127.0.0.1, .internal")
        .width(None)
        .on_edit(|s: &mut PostmanState| match &mut s.dialog {
            Some(Dialog::Settings(draft)) => &mut draft.no_proxy,
            _ => unreachable!("settings dialog is open"),
        })
        .build(p.k)
        .key("settings-no-proxy");
    let number_input = |edit: &TextEdit,
                        label: &'static str,
                        key: &'static str,
                        access: fn(&mut SettingsDraft) -> &mut TextEdit,
                        p: Paint| {
        TextInput::new(edit)
            .label(label)
            .width(None)
            .on_edit(move |s: &mut PostmanState| match &mut s.dialog {
                Some(Dialog::Settings(draft)) => access(draft),
                _ => unreachable!("settings dialog is open"),
            })
            .build(p.k)
            .key(key)
    };
    let connect_timeout = number_input(
        &draft.connect_timeout,
        "Connect timeout (s)",
        "settings-connect-timeout",
        |d| &mut d.connect_timeout,
        p,
    );
    let request_timeout = number_input(
        &draft.request_timeout,
        "Total timeout (s)",
        "settings-request-timeout",
        |d| &mut d.request_timeout,
        p,
    );
    let memory_limit = number_input(
        &draft.memory_limit,
        "In-memory body (MiB)",
        "settings-memory-limit",
        |d| &mut d.memory_limit,
        p,
    );
    let max_response = number_input(
        &draft.max_response,
        "Max response (MiB)",
        "settings-max-response",
        |d| &mut d.max_response,
        p,
    );
    let ignore_row = SettingsRow::new("settings-ssl-row", "Ignore SSL certificate errors")
        .description("Skip certificate chain and hostname validation for HTTPS requests.")
        .switch(draft.ignore_ssl_errors, |s: &mut PostmanState, on| {
            if let Some(Dialog::Settings(draft)) = &mut s.dialog {
                draft.ignore_ssl_errors = on;
            }
        })
        .build(p);
    let follow_redirects_row = SettingsRow::new("settings-follow-redirects-row", "Follow redirects")
        .description("Automatically follow HTTP redirects (301, 302, 303, 307, 308).")
        .switch(draft.follow_redirects, |s: &mut PostmanState, on| {
            if let Some(Dialog::Settings(draft)) = &mut s.dialog {
                draft.follow_redirects = on;
            }
        })
        .build(p);
    let client_cert_row = SettingsRow::new("settings-client-cert-row", "Client certificate")
        .description("PEM client certificate file for mutual TLS (mTLS).")
        .control(
            TextInput::new(&draft.client_cert_path)
                .label("Client certificate (.pem)")
                .placeholder("Path to client certificate PEM file")
                .width(None)
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::Settings(draft)) => &mut draft.client_cert_path,
                    _ => unreachable!("settings dialog is open"),
                })
                .build(p.k),
        )
        .build(p);
    let client_key_row = SettingsRow::new("settings-client-key-row", "Client private key")
        .description("PEM private key file matching the client certificate.")
        .control(
            TextInput::new(&draft.client_key_path)
                .label("Private key (.pem)")
                .placeholder("Path to client private key PEM file")
                .width(None)
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::Settings(draft)) => &mut draft.client_key_path,
                    _ => unreachable!("settings dialog is open"),
                })
                .build(p.k),
        )
        .build(p);
    let dark_mode_row = SettingsRow::new("settings-dark-mode-row", "Theme")
        .description("Application color theme.")
        .switch(
            matches!(draft.dark_mode.text.trim(), "dark" | "Dark"),
            |s: &mut PostmanState, on| {
                if let Some(Dialog::Settings(draft)) = &mut s.dialog {
                    draft.dark_mode = TextEdit::new(if on { "dark" } else { "light" });
                }
            },
        )
        .build(p);
    let body = col()
        .key("settings-body")
        .w_full()
        .gap(8.0)
        .child(mode_row)
        .child(
            text("Proxy URL")
                .key("settings-proxy-url-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(proxy_url)
        .child(
            text("NO_PROXY")
                .key("settings-no-proxy-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(no_proxy)
        .child(ignore_row)
        .child(follow_redirects_row)
        .child(client_cert_row)
        .child(client_key_row)
        .child(dark_mode_row)
        .child(
            text("Timeouts & large responses")
                .key("settings-limits-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(
            row()
                .key("settings-timeouts-row")
                .w_full()
                .gap(8.0)
                .child(
                    col()
                        .key("settings-connect-wrap")
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text("Connect timeout (s)")
                                .key("settings-connect-timeout-label")
                                .font(p.meta())
                                .color(p.muted()),
                        )
                        .child(connect_timeout),
                )
                .child(
                    col()
                        .key("settings-total-wrap")
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text("Total timeout (s)")
                                .key("settings-request-timeout-label")
                                .font(p.meta())
                                .color(p.muted()),
                        )
                        .child(request_timeout),
                ),
        )
        .child(
            row()
                .key("settings-limits-row")
                .w_full()
                .gap(8.0)
                .child(
                    col()
                        .key("settings-memory-wrap")
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text("In-memory body (MiB)")
                                .key("settings-memory-limit-label")
                                .font(p.meta())
                                .color(p.muted()),
                        )
                        .child(memory_limit),
                )
                .child(
                    col()
                        .key("settings-max-wrap")
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text("Max response (MiB)")
                                .key("settings-max-response-label")
                                .font(p.meta())
                                .color(p.muted()),
                        )
                        .child(max_response),
                ),
        );
    let save = Button::new("Save")
        .tone(ButtonTone::Primary)
        .key("dialog-save")
        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
            if let Some(Dialog::Settings(draft)) = &s.dialog {
                s.settings = draft.apply();
            }
            s.dialog = None;
            tx.instant();
        })
        .build(p);
    ModalPanel::new("settings-dialog", "Settings", ModalWidth::Wide)
        .body(body)
        .button(cancel)
        .button(save)
        .build(p)
}

fn curl_panel(input: &TextEdit, error: Option<&str>, generated: &str, cancel: El, p: Paint) -> El {
    let input_area = TextArea::new(input)
        .rows(5)
        .width(None)
        .label("Paste cURL command")
        .placeholder("curl -X POST 'http://127.0.0.1:8787/echo' -H 'Accept: text/plain' -d 'hello'")
        .on_edit(|s: &mut PostmanState| match &mut s.dialog {
            Some(Dialog::Curl { input, .. }) => input,
            _ => unreachable!("cURL dialog is open"),
        })
        .build(p.k)
        .key("curl-input");
    let generated_area = TextArea::new(&TextEdit::new(generated))
        .rows(4)
        .width(None)
        .read_only(true)
        .label("Generated from active request")
        .build(p.k)
        .key("curl-output");
    let mut body = col()
        .key("curl-body")
        .w_full()
        .gap(8.0)
        .child(
            text("Paste cURL command")
                .key("curl-input-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(input_area);
    if let Some(error) = error {
        body = body.child(
            Callout::danger("curl-error", "Import failed")
                .description(error.to_owned())
                .build(p),
        );
    }
    body = body
        .child(
            text("Generated from active request")
                .key("curl-output-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(generated_area);

    let import = Button::new("Import")
        .tone(ButtonTone::Primary)
        .key("curl-import")
        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
            let command = match &s.dialog {
                Some(Dialog::Curl { input, .. }) => input.text.clone(),
                _ => return,
            };
            match s.apply_curl_command(&command) {
                Ok(()) => {
                    s.dialog = None;
                    tx.instant();
                }
                Err(err) => {
                    if let Some(Dialog::Curl { error, .. }) = &mut s.dialog {
                        *error = Some(err);
                    }
                    tx.instant();
                }
            }
        })
        .build(p);
    let copy = Button::new("Copy generated")
        .key("curl-copy")
        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
            let command = s.generated_curl();
            tx.copy(command);
        })
        .build(p);
    ModalPanel::new("curl-dialog", "Import / Export cURL", ModalWidth::Wide)
        .body(body)
        .button(cancel)
        .button(copy)
        .button(import)
        .build(p)
}

/// Request history dialog: list of previously sent requests with replay support.
fn history_panel(s: &PostmanState, p: Paint) -> El {
    let entries: Vec<El> = s
        .history
        .iter()
        .rev() // newest first
        .enumerate()
        .map(|(index, entry)| {
            let tone = status_tone(entry.status_code);
            let id = entry.id;
            let url = entry.url.clone();
            let method = entry.method.clone();
            let status = format!("{} {}", entry.status_code, entry.status_reason);
            row()
                .key(format!("history-row-{index}"))
                .w_full()
                .px(12.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .fill(Color::WHITE.alpha(0.0))
                .radius(p.m.radii.sm)
                .continuous_corners()
                .child(
                    text(method.clone())
                        .key("history-method")
                        .font(p.meta())
                        .color(method_color(
                            p,
                            MethodChoice::from_label(&method).unwrap_or_default(),
                        )),
                )
                .child(
                    text(url.clone())
                        .key("history-url")
                        .font(p.row_title())
                        .color(p.text())
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(
                    text(status.clone())
                        .key("history-status")
                        .font(p.meta())
                        .color(p.tone(tone)),
                )
                .child(
                    text("Replay")
                        .key("history-replay-label")
                        .font(p.meta())
                        .color(p.tone(tone)),
                )
                .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                    s.replay_history_entry(id);
                    s.dialog = None;
                    tx.instant();
                })
        })
        .collect();

    let content: El = if entries.is_empty() {
        col()
            .key("history-empty")
            .w_full()
            .items_center()
            .justify_center()
            .gap(8.0)
            .px(24.0)
            .py(32.0)
            .child(
                text("No request history yet")
                    .key("history-empty-text")
                    .font(p.row_title())
                    .color(p.muted()),
            )
            .child(
                text("Send requests to see them here.")
                    .key("history-empty-desc")
                    .font(p.description())
                    .color(p.faint()),
            )
    } else {
        let list = col()
            .key("history-list")
            .w_full()
            .gap(2.0)
            .pb(6.0)
            .children(entries);
        let viewport = col()
            .key("history-viewport")
            .w_full()
            .h(360.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list);
        rune_kit::scroll_bar(p.k, "history-area", "history-viewport", viewport).w_full()
    };

    let body = col()
        .key("history-body")
        .w_full()
        .gap(10.0)
        .px(12.0)
        .py(12.0)
        .child(
            text("Request History")
                .key("history-title")
                .font(p.row_title())
                .color(p.text()),
        )
        .child(content);

    ModalPanel::new("history-dialog", "Request History", ModalWidth::Wide)
        .body(body)
        .button(
            Button::new("Close")
                .tone(ButtonTone::Primary)
                .key("history-dialog-close")
                .on_press(|s: &mut PostmanState| s.dialog = None)
                .build(p),
        )
        .build(p)
}

pub(crate) fn dialog_overlay(s: &PostmanState, p: Paint, layer: &mut Vec<El>) {
    let Some(dialog) = &s.dialog else {
        return;
    };
    let cancel = Button::new("Cancel")
        .key("dialog-cancel")
        .on_press(|s: &mut PostmanState| s.dialog = None)
        .build(p);
    let save = Button::new("Save")
        .tone(ButtonTone::Primary)
        .key("dialog-save")
        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
            s.commit_dialog();
            tx.instant();
        })
        .build(p);

    let panel = match dialog {
        Dialog::WorkspaceName { editing_id, name } => {
            let input = dialog_name_input(
                name,
                |s| match &mut s.dialog {
                    Some(Dialog::WorkspaceName { name, .. }) => name,
                    _ => unreachable!("workspace dialog is open"),
                },
                "dialog-name",
                p,
            );
            ModalPanel::new(
                "workspace-dialog",
                if editing_id.is_some() {
                    "Rename workspace"
                } else {
                    "New workspace"
                },
                ModalWidth::Medium,
            )
            .body(input)
            .button(cancel)
            .button(save)
            .build(p)
        }
        Dialog::RenameNode { name, .. } => {
            let input = dialog_name_input(
                name,
                |s| match &mut s.dialog {
                    Some(Dialog::RenameNode { name, .. }) => name,
                    _ => unreachable!("rename dialog is open"),
                },
                "dialog-name",
                p,
            );
            ModalPanel::new("rename-dialog", "Rename item", ModalWidth::Medium)
                .body(input)
                .button(cancel)
                .button(save)
                .build(p)
        }
        Dialog::Environment {
            editing_id,
            name,
            vars,
        } => {
            let name_input = TextInput::new(name)
                .large()
                .label("Environment name")
                .placeholder("Environment name")
                .width(None)
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::Environment { name, .. }) => name,
                    _ => unreachable!("environment dialog is open"),
                })
                .build(p.k)
                .key("dialog-name");
            let var_rows: Vec<El> = vars
                .iter()
                .enumerate()
                .map(|(index, var)| {
                    let key_input = TextInput::new(&var.name)
                        .placeholder("Variable")
                        .label("Variable name")
                        .width(Some(180.0))
                        .on_edit(move |s: &mut PostmanState| match &mut s.dialog {
                            Some(Dialog::Environment { vars, .. }) => &mut vars[index].name,
                            _ => unreachable!("environment dialog is open"),
                        })
                        .build(p.k)
                        .key(format!("dialog-var-key-{index}"));
                    let value_input = TextInput::new(&var.value)
                        .placeholder("Value")
                        .label("Variable value")
                        .width(None)
                        .on_edit(move |s: &mut PostmanState| match &mut s.dialog {
                            Some(Dialog::Environment { vars, .. }) => &mut vars[index].value,
                            _ => unreachable!("environment dialog is open"),
                        })
                        .build(p.k)
                        .key(format!("dialog-var-value-{index}"));
                    let remove = icon_btn(
                        &icons::TRASH,
                        "Remove variable",
                        IconButtonVariant::GhostDanger,
                    )
                    .on_press(move |s: &mut PostmanState| {
                        if let Some(Dialog::Environment { vars, .. }) = &mut s.dialog {
                            if index < vars.len() {
                                vars.remove(index);
                            }
                            if vars.is_empty() {
                                vars.push(EnvVarRow::new("", ""));
                            }
                        }
                    })
                    .build(p.k)
                    .key(format!("dialog-var-remove-{index}"));
                    row()
                        .key(format!("dialog-var-row-{index}"))
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(key_input)
                        .child(
                            col()
                                .key("value-wrap")
                                .grow(1.0)
                                .min_w(0.0)
                                .shrink()
                                .child(value_input),
                        )
                        .child(remove)
                })
                .collect();
            let add_var = Button::new("Add variable")
                .size(ButtonSize::Small)
                .key("dialog-add-var")
                .on_press(|s: &mut PostmanState| {
                    if let Some(Dialog::Environment { vars, .. }) = &mut s.dialog {
                        vars.push(EnvVarRow::new("", ""));
                    }
                })
                .build(p);
            let body = col()
                .key("env-dialog-body")
                .w_full()
                .gap(10.0)
                .child(name_input)
                .child(
                    text("Variables")
                        .key("dialog-vars-label")
                        .font(p.meta())
                        .color(p.muted()),
                )
                .child(
                    col()
                        .key("dialog-vars")
                        .w_full()
                        .gap(6.0)
                        .children(var_rows),
                )
                .child(add_var);
            let mut panel = ModalPanel::new(
                "environment-dialog",
                if editing_id.is_some() {
                    "Edit environment"
                } else {
                    "New environment"
                },
                ModalWidth::Medium,
            )
            .body(body)
            .button(cancel)
            .button(save);
            if let Some(id) = editing_id {
                let delete_id = *id;
                panel = panel.button(
                    Button::new("Delete")
                        .tone(ButtonTone::Danger)
                        .key("dialog-delete-env")
                        .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                            s.delete_environment(delete_id);
                            s.dialog = None;
                            tx.instant();
                        })
                        .build(p),
                );
            }
            panel.build(p)
        }
        Dialog::Settings(draft) => settings_panel(draft, cancel, p, layer),
        Dialog::Curl { input, error } => {
            let generated = s.generated_curl();
            curl_panel(input, error.as_deref(), &generated, cancel, p)
        }
        Dialog::Message { title, body } => {
            ModalPanel::new("message-dialog", title.clone(), ModalWidth::Medium)
                .body(
                    text(body.clone())
                        .key("message-body")
                        .font(p.row_title())
                        .color(p.text())
                        .wrap()
                        .wrap_anywhere(),
                )
                .button(
                    Button::new("Close")
                        .tone(ButtonTone::Primary)
                        .key("dialog-close")
                        .on_press(|s: &mut PostmanState| s.dialog = None)
                        .build(p),
                )
                .build(p)
        }
        Dialog::History => history_panel(s, p),
    };

    ModalSheet::new("dialog-sheet", panel)
        .bounds(ScrimBounds::Window)
        .on_close(|s: &mut PostmanState| s.dialog = None)
        .mount(p, layer);
}
