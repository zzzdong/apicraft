//! Workspace, rename and environment editor modals.

use anomaly_rune_ui::{
    Button, ButtonSize, ButtonTone, Callout, ModalPanel, ModalSheet, ModalWidth, Paint, Picker,
    PickerOption, PickerState, PickerStyle, ScrimBounds, SettingsRow,
};
use rune::{Color, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{CodeView, IconButtonVariant, TextArea, TextInput};
use rune_theme_opencode::icons;

use crate::state::{
    AuthConfig, AuthType, Dialog, EnvVarRow, ImportSource, PostmanState, ProxyMode, SettingsDraft,
};
use crate::ui::{hairline, icon_btn};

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
    let follow_redirects_row =
        SettingsRow::new("settings-follow-redirects-row", "Follow redirects")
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
    let theme_options = [
        PickerOption::new("system", "System"),
        PickerOption::new("dark", "Dark"),
        PickerOption::new("light", "Light"),
    ];
    let theme_selection = match draft.dark_mode.text.trim() {
        "dark" => "dark",
        "light" => "light",
        _ => "system",
    };
    let theme_picker = Picker::new(
        "settings-theme-picker",
        &theme_options,
        Some(theme_selection),
        &draft.theme_picker,
        |s: &mut PostmanState| match &mut s.dialog {
            Some(Dialog::Settings(draft)) => &mut draft.theme_picker,
            _ => unreachable!("settings dialog is open"),
        },
    )
    .style(PickerStyle::Field)
    .label("Theme")
    .width(180.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(Dialog::Settings(draft)) = &mut s.dialog {
            draft.dark_mode = TextEdit::new(match id {
                "dark" => "dark",
                "light" => "light",
                _ => "system",
            });
        }
    })
    .build(p, layer);
    let dark_mode_row = SettingsRow::new("settings-dark-mode-row", "Theme")
        .description("Application color theme.")
        .control(theme_picker)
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

fn import_tab(
    key: &'static str,
    label: &'static str,
    source: ImportSource,
    active: ImportSource,
    p: Paint,
) -> El {
    let is_active = active == source;
    let item = col()
        .key(key)
        .px(10.0)
        .pt(4.0)
        .pb(6.0)
        .gap(0.0)
        .radius(p.m.radii.sm)
        .continuous_corners()
        .child(
            text(label)
                .key("label")
                .font(if is_active { p.strong() } else { p.row_title() })
                .color(if is_active { p.text() } else { p.muted() }),
        )
        .child(
            el().key("underline")
                .mt(4.0)
                .w_full()
                .h(2.0)
                .radius(1.0)
                .fill(if is_active {
                    p.k.c.text_accent
                } else {
                    Color::WHITE.alpha(0.0)
                })
                .a11y_hidden(),
        );
    p.k.interactive(item)
        .role("tab")
        .label(label)
        .checked(is_active)
        .focusable(true)
        .focus_ring(2.0, 2.0, p.k.c.border_focus)
        .on_press(move |s: &mut PostmanState| {
            if let Some(Dialog::Import {
                source: current,
                error,
                ..
            }) = &mut s.dialog
            {
                *current = source;
                *error = None;
            }
        })
}

/// A "Choose file…" button that loads the selected file into the active import text area.
fn import_file_button(
    key: &'static str,
    title: &'static str,
    filter_name: &'static str,
    extensions: &'static [&'static str],
    target: fn(&mut Dialog) -> &mut Box<TextEdit>,
    p: Paint,
) -> El {
    Button::new("Choose file…")
        .key(key)
        .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
            let options = FileDialogOptions {
                title: title.to_owned(),
                ..FileDialogOptions::default()
            }
            .filter(filter_name, extensions);
            tx.open_file(options, move |s: &mut PostmanState, result, tx| {
                let outcome = result
                    .map_err(|err| err.to_string())
                    .and_then(|chosen| chosen.ok_or_else(|| "No file selected".to_owned()))
                    .and_then(|path| {
                        std::fs::read_to_string(&path)
                            .map_err(|err| format!("Read '{}': {err}", path.display()))
                    });
                match outcome {
                    Ok(contents) => {
                        if let Some(dialog @ Dialog::Import { .. }) = &mut s.dialog {
                            **target(dialog) = TextEdit::new(contents);
                            if let Dialog::Import { error, .. } = dialog {
                                *error = None;
                            }
                        }
                    }
                    Err(err) => {
                        if let Some(Dialog::Import { error, .. }) = &mut s.dialog {
                            *error = Some(err);
                        }
                    }
                }
                tx.instant();
            });
        })
        .build(p)
}

fn import_panel(
    source: ImportSource,
    curl: &TextEdit,
    postman: &TextEdit,
    openapi: &TextEdit,
    error: Option<&str>,
    cancel: El,
    p: Paint,
) -> El {
    let tabs = row()
        .key("import-tabs")
        .gap(4.0)
        .items_center()
        .child(import_tab(
            "import-tab-curl",
            "Paste cURL",
            ImportSource::Curl,
            source,
            p,
        ))
        .child(import_tab(
            "import-tab-postman",
            "Postman",
            ImportSource::Postman,
            source,
            p,
        ))
        .child(import_tab(
            "import-tab-openapi",
            "OpenAPI",
            ImportSource::OpenApi,
            source,
            p,
        ));
    let mut body = col()
        .key("import-body")
        .w_full()
        .gap(10.0)
        .child(tabs)
        .child(hairline(p, "import-tabs-divider"));

    match source {
        ImportSource::Curl => {
            let input = TextArea::new(curl)
                .rows(5)
                .width(None)
                .label("Paste cURL command")
                .placeholder(
                    "curl -X POST 'http://127.0.0.1:8787/echo' -H 'Accept: text/plain' -d 'hello'",
                )
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::Import { curl, .. }) => curl,
                    _ => unreachable!("import dialog is open"),
                })
                .build(p.k)
                .key("import-curl-input");
            body = body
                .child(
                    text("Paste a cURL command to add it as a new request.")
                        .key("import-curl-hint")
                        .font(p.description())
                        .color(p.muted()),
                )
                .child(input);
        }
        ImportSource::Postman => {
            let choose = import_file_button(
                "import-postman-file",
                "Import Postman Collection",
                "Postman Collection",
                &["json"],
                |dialog| match dialog {
                    Dialog::Import { postman, .. } => postman,
                    _ => unreachable!("import dialog is open"),
                },
                p,
            );
            let header = row()
                .key("import-postman-header")
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    text("Postman Collection v2.1")
                        .key("import-postman-label")
                        .font(p.meta())
                        .color(p.muted()),
                )
                .child(choose);
            let input = TextArea::new(postman)
                .rows(6)
                .width(None)
                .label("Paste collection JSON")
                .placeholder("{ \"info\": { \"name\": \"My API\" }, \"item\": [...] }")
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::Import { postman, .. }) => postman,
                    _ => unreachable!("import dialog is open"),
                })
                .build(p.k)
                .key("import-postman-input");
            body = body.child(header).child(input);
        }
        ImportSource::OpenApi => {
            let choose = import_file_button(
                "import-openapi-file",
                "Import OpenAPI / Swagger",
                "OpenAPI / Swagger",
                &["json", "yaml", "yml"],
                |dialog| match dialog {
                    Dialog::Import { openapi, .. } => openapi,
                    _ => unreachable!("import dialog is open"),
                },
                p,
            );
            let header = row()
                .key("import-openapi-header")
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    text("OpenAPI 3.x / Swagger 2.0")
                        .key("import-openapi-label")
                        .font(p.meta())
                        .color(p.muted()),
                )
                .child(choose);
            let input = TextArea::new(openapi)
                .rows(6)
                .width(None)
                .label("Paste OpenAPI JSON or YAML")
                .placeholder("openapi: 3.0.0\ninfo:\n  title: My API\npaths: ...")
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::Import { openapi, .. }) => openapi,
                    _ => unreachable!("import dialog is open"),
                })
                .build(p.k)
                .key("import-openapi-input");
            body = body.child(header).child(input);
        }
    }

    if let Some(error) = error {
        body = body.child(
            Callout::danger("import-error", "Import failed")
                .description(error.to_owned())
                .build(p),
        );
    }

    let import = Button::new("Import")
        .tone(ButtonTone::Primary)
        .key("import-submit")
        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
            let (source, curl, postman, openapi) = match &s.dialog {
                Some(Dialog::Import {
                    source,
                    curl,
                    postman,
                    openapi,
                    ..
                }) => (
                    *source,
                    curl.text.clone(),
                    postman.text.clone(),
                    openapi.text.clone(),
                ),
                _ => return,
            };
            let outcome = match source {
                ImportSource::Curl => s.import_curl_request(&curl).map(|_| ()),
                ImportSource::Postman => {
                    crate::postman::import_postman_text(s, &postman).map(|_| ())
                }
                ImportSource::OpenApi => {
                    crate::openapi::import_openapi_text(s, &openapi).map(|_| ())
                }
            };
            match outcome {
                Ok(()) => s.dialog = None,
                Err(err) => {
                    if let Some(Dialog::Import { error, .. }) = &mut s.dialog {
                        *error = Some(err);
                    }
                }
            }
            tx.instant();
        })
        .build(p);

    ModalPanel::new("import-dialog", "Import", ModalWidth::Wide)
        .body(body)
        .button(cancel)
        .button(import)
        .build(p)
}

/// Request history dialog: list of previously sent requests with replay support.
fn history_panel(s: &PostmanState, p: Paint) -> El {
    let search = TextInput::new(&s.history_search)
        .placeholder("Filter history…")
        .label("Filter history")
        .width(None)
        .on_edit(|s: &mut PostmanState| &mut s.history_search)
        .build(p.k)
        .key("history-dialog-search");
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
        .child(search)
        .child(crate::ui::history_list(s, p, true, Some(360.0)));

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

fn codegen_panel(target: crate::codegen::CodeGenTarget, code: &str, p: Paint) -> El {
    let output = CodeView::new(code)
        .language(target.highlight_lang())
        .wrap(true)
        .internal_scroll(false)
        .padding(12.0, 6.0)
        .key("codegen-output")
        .label(format!("Generated code ({})", target.label()))
        .build(p.k);
    let viewport = col()
        .key("codegen-viewport")
        .w_full()
        .h(360.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(output);
    let output_area = rune_kit::scroll_bar(p.k, "codegen-area", "codegen-viewport", viewport)
        .w_full()
        .h(360.0);
    let body = col()
        .key("codegen-body")
        .w_full()
        .gap(8.0)
        .child(
            text("Choose a target with the picker in the top bar, then press the code button next to Send.")
                .key("codegen-hint")
                .font(p.description())
                .color(p.muted()),
        )
        .child(output_area);
    let code_owned = code.to_owned();
    let copy = Button::new("Copy code")
        .tone(ButtonTone::Primary)
        .key("codegen-copy")
        .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
            tx.copy(code_owned.clone());
        })
        .build(p);
    let close = Button::new("Close")
        .key("dialog-close")
        .on_press(|s: &mut PostmanState| s.dialog = None)
        .build(p);
    ModalPanel::new(
        "codegen-dialog",
        format!("Generated code ({})", target.label()),
        ModalWidth::Wide,
    )
    .body(body)
    .button(close)
    .button(copy)
    .build(p)
}

fn cookies_panel(s: &PostmanState, p: Paint) -> El {
    let jar = &s.cookie_jar;
    let content = if jar.cookies.is_empty() {
        col()
            .key("cookies-empty")
            .w_full()
            .px(12.0)
            .py(24.0)
            .items_center()
            .child(
                text("No cookies stored")
                    .key("cookies-empty-text")
                    .font(p.row_title())
                    .color(p.muted()),
            )
            .child(
                text("Cookies set by responses are stored automatically and sent on matching requests.")
                    .key("cookies-empty-desc")
                    .font(p.description())
                    .color(p.faint()),
            )
    } else {
        let rows: Vec<El> = jar
            .cookies
            .iter()
            .enumerate()
            .map(|(index, cookie)| {
                let identity = (
                    cookie.name.clone(),
                    cookie.domain.clone(),
                    cookie.path.clone(),
                );
                let mut flags: Vec<String> = Vec::new();
                if cookie.secure {
                    flags.push("Secure".to_owned());
                }
                if cookie.http_only {
                    flags.push("HttpOnly".to_owned());
                }
                if let Some(remaining) = cookie.remaining_secs() {
                    flags.push(format!("Expires in {remaining}s"));
                }
                let flags_text = flags.join(" · ");
                row()
                    .key(format!("cookie-row-{index}"))
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .px(8.0)
                    .py(5.0)
                    .child(
                        col()
                            .key(format!("cookie-details-{index}"))
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(format!("{} = {}", cookie.name, cookie.value))
                                    .key(format!("cookie-pair-{index}"))
                                    .font(p.mono())
                                    .color(p.text())
                                    .truncate(),
                            )
                            .child(
                                text(format!(
                                    "{}{} · {}{}",
                                    cookie.domain,
                                    cookie.path,
                                    if flags_text.is_empty() { "" } else { " · " },
                                    flags_text
                                ))
                                .key(format!("cookie-scope-{index}"))
                                .font(p.meta())
                                .color(p.muted())
                                .truncate(),
                            ),
                    )
                    .child(
                        icon_btn(
                            &icons::TRASH,
                            "Delete cookie",
                            IconButtonVariant::GhostDanger,
                        )
                        .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                            if let Some(pos) = s.cookie_jar.cookies.iter().position(|cookie| {
                                cookie.name == identity.0
                                    && cookie.domain == identity.1
                                    && cookie.path == identity.2
                            }) {
                                s.cookie_jar.cookies.remove(pos);
                            }
                            tx.instant();
                        })
                        .build(p.k)
                        .key(format!("cookie-delete-{index}")),
                    )
            })
            .collect();
        col().key("cookies-list").w_full().gap(0.0).children(rows)
    };
    let body = col()
        .key("cookies-body")
        .w_full()
        .gap(8.0)
        .child(
            text(format!("{} stored cookies", jar.cookies.len()))
                .key("cookies-count")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(content);
    let clear = Button::new("Clear all")
        .tone(ButtonTone::Danger)
        .key("cookies-clear")
        .disabled(jar.cookies.is_empty())
        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
            s.cookie_jar.cookies.clear();
            tx.instant();
        })
        .build(p);
    let close = Button::new("Close")
        .tone(ButtonTone::Primary)
        .key("dialog-close")
        .on_press(|s: &mut PostmanState| s.dialog = None)
        .build(p);
    ModalPanel::new("cookies-dialog", "Cookies", ModalWidth::Wide)
        .body(body)
        .button(clear)
        .button(close)
        .build(p)
}

fn runner_result_rows(results: &[crate::runner::RunResult], p: Paint) -> Vec<El> {
    results
        .iter()
        .enumerate()
        .map(|(index, result)| {
            let (mark, tone) = if result.passed() {
                ("✓", anomaly_rune_ui::Tone::Success)
            } else {
                ("✗", anomaly_rune_ui::Tone::Danger)
            };
            let status_text = match result.status {
                Some(status) => format!("{status}"),
                None => "ERR".to_owned(),
            };
            let tests_text = if result.tests.is_empty() {
                String::new()
            } else {
                let passed = result.tests.iter().filter(|t| t.passed).count();
                format!(" · {passed}/{} tests", result.tests.len())
            };
            let detail = result.error.clone().unwrap_or_else(|| {
                let failed_test = result.tests.iter().find(|t| !t.passed);
                match failed_test {
                    Some(test) => test
                        .error
                        .clone()
                        .map(|err| format!("{}: {err}", test.name))
                        .unwrap_or_else(|| test.name.clone()),
                    None => String::new(),
                }
            });
            col()
                .key(format!("runner-result-{index}"))
                .w_full()
                .gap(2.0)
                .px(8.0)
                .py(5.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text(mark)
                                .key(format!("runner-result-mark-{index}"))
                                .font(p.mono())
                                .color(p.tone(tone)),
                        )
                        .child(
                            text(result.method.clone())
                                .key(format!("runner-result-method-{index}"))
                                .font(p.meta())
                                .color(p.muted()),
                        )
                        .child(
                            text(result.name.clone())
                                .key(format!("runner-result-name-{index}"))
                                .font(p.row_title())
                                .color(p.text())
                                .grow(1.0)
                                .shrink()
                                .truncate(),
                        )
                        .child(
                            text(format!(
                                "{status_text} · {} ms{tests_text}",
                                result.duration_ms
                            ))
                            .key(format!("runner-result-meta-{index}"))
                            .font(p.meta())
                            .color(p.muted()),
                        ),
                )
                .children((!detail.is_empty()).then(|| {
                    text(detail)
                        .key(format!("runner-result-detail-{index}"))
                        .font(p.description())
                        .color(p.tone(tone))
                        .shrink()
                        .truncate()
                }))
        })
        .collect()
}

fn report_button(
    label: &str,
    key: &'static str,
    file_name: String,
    report: String,
    p: Paint,
) -> El {
    Button::new(label)
        .size(ButtonSize::Small)
        .key(key)
        .on_press(move |_s: &mut PostmanState, tx: &mut Tx| {
            let options = FileDialogOptions {
                title: format!("Save {file_name}"),
                file_name: Some(file_name.clone()),
                ..FileDialogOptions::default()
            };
            let content = report.clone();
            tx.save_file(
                options,
                move |_s: &mut PostmanState, result, _tx: &mut Tx| {
                    if let Ok(Some(path)) = result {
                        let _ = std::fs::write(&path, content.as_bytes());
                    }
                },
            );
        })
        .build(p)
}

fn runner_panel(title: &str, s: &PostmanState, p: Paint) -> El {
    let running = s.runner_running;
    if let Some(summary) = &s.runner_summary {
        let rows = runner_result_rows(&summary.results, p);
        let mut body = col().key("runner-body").w_full().gap(6.0);
        if let Some(error) = &summary.error {
            body = body.child(
                text(error.clone())
                    .key("runner-error")
                    .font(p.description())
                    .color(p.tone(anomaly_rune_ui::Tone::Danger)),
            );
        }
        body = body.child(
            text(format!(
                "{} requests · {} passed · {} failed · {} ms · {} iterations{}",
                summary.results.len(),
                summary.passed(),
                summary.failed(),
                summary.duration_ms,
                summary.iterations,
                if summary.cancelled {
                    " · cancelled"
                } else {
                    ""
                }
            ))
            .key("runner-summary")
            .font(p.meta())
            .color(if summary.cancelled {
                p.tone(anomaly_rune_ui::Tone::Warning)
            } else {
                p.muted()
            }),
        );
        body = body.child(
            row()
                .key("runner-report-actions")
                .w_full()
                .gap(6.0)
                .child(report_button(
                    "Export JUnit",
                    "runner-report-junit",
                    "report.junit.xml".to_owned(),
                    crate::runner::report_junit(summary),
                    p,
                ))
                .child(report_button(
                    "Export JSON",
                    "runner-report-json",
                    "report.json".to_owned(),
                    crate::runner::report_json(summary),
                    p,
                ))
                .child(report_button(
                    "Export HTML",
                    "runner-report-html",
                    "report.html".to_owned(),
                    crate::runner::report_html(summary),
                    p,
                )),
        );
        body = body.child(col().key("runner-results").w_full().gap(0.0).children(rows));
        return ModalPanel::new("runner-dialog", title, ModalWidth::Wide)
            .body(body)
            .button(
                Button::new("Close")
                    .tone(ButtonTone::Primary)
                    .key("dialog-close")
                    .on_press(|s: &mut PostmanState| s.dialog = None)
                    .build(p),
            )
            .build(p);
    }
    let progress = s
        .runner_progress
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let progress_text = if running {
        format!(
            "Running collection… {}/{} completed",
            progress.completed, progress.total
        )
    } else {
        "Run has not started yet".to_owned()
    };
    let mut body = col()
        .key("runner-running")
        .w_full()
        .gap(8.0)
        .px(12.0)
        .py(16.0)
        .child(
            text(progress_text)
                .key("runner-running-title")
                .font(p.row_title())
                .color(p.text()),
        )
        .child(
            text(progress.current.clone().unwrap_or_else(|| {
                "Requests run with inherited variables, scripts and auth.".to_owned()
            }))
            .key("runner-running-desc")
            .font(p.description())
            .color(p.muted()),
        );
    if !progress.results.is_empty() {
        let rows = runner_result_rows(&progress.results, p);
        body = body.child(
            col()
                .key("runner-live-results")
                .w_full()
                .gap(0.0)
                .children(rows),
        );
    }
    let mut panel = ModalPanel::new("runner-dialog", title, ModalWidth::Wide)
        .body(body)
        .button(
            Button::new("Close")
                .key("dialog-close")
                .on_press(|s: &mut PostmanState| s.dialog = None)
                .build(p),
        );
    if running {
        panel = panel.button(
            Button::new("Cancel run")
                .tone(ButtonTone::Danger)
                .key("runner-cancel")
                .on_press(|s: &mut PostmanState, tx: &mut Tx| s.cancel_runner(tx))
                .build(p),
        );
    }
    panel.build(p)
}

fn dialog_var_rows(
    vars: &[EnvVarRow],
    p: Paint,
    prefix: &'static str,
    get_vars: fn(&mut PostmanState) -> &mut Vec<EnvVarRow>,
) -> Vec<El> {
    vars.iter()
        .enumerate()
        .map(|(index, var)| {
            let name_input = TextInput::new(&var.name)
                .placeholder("Variable")
                .label("Variable name")
                .width(Some(180.0))
                .on_edit(move |s: &mut PostmanState| &mut get_vars(s)[index].name)
                .build(p.k)
                .key(format!("{prefix}-key-{index}"));
            let mut value_input = TextInput::new(&var.value)
                .placeholder("Value")
                .label("Variable value");
            if var.is_secret {
                value_input = value_input.secure();
            }
            let value_input = value_input
                .width(None)
                .on_edit(move |s: &mut PostmanState| &mut get_vars(s)[index].value)
                .build(p.k)
                .key(format!("{prefix}-value-{index}"));
            let secret = Button::new(if var.is_secret { "Secret" } else { "Plain" })
                .size(ButtonSize::Small)
                .key(format!("{prefix}-secret-{index}"))
                .on_press(move |s: &mut PostmanState| {
                    if let Some(row) = get_vars(s).get_mut(index) {
                        row.is_secret = !row.is_secret;
                    }
                })
                .build(p);
            let remove = icon_btn(
                &icons::TRASH,
                "Remove variable",
                IconButtonVariant::GhostDanger,
            )
            .on_press(move |s: &mut PostmanState| {
                let vars = get_vars(s);
                if index < vars.len() {
                    vars.remove(index);
                }
                if vars.is_empty() {
                    vars.push(EnvVarRow::new("", ""));
                }
            })
            .build(p.k)
            .key(format!("{prefix}-remove-{index}"));
            row()
                .key(format!("{prefix}-row-{index}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(name_input)
                .child(
                    col()
                        .key("value-wrap")
                        .grow(1.0)
                        .min_w(0.0)
                        .shrink()
                        .child(value_input),
                )
                .child(secret)
                .child(remove)
        })
        .collect()
}

fn add_variable_button(
    p: Paint,
    key: &'static str,
    get_vars: fn(&mut PostmanState) -> &mut Vec<EnvVarRow>,
) -> El {
    Button::new("Add variable")
        .size(ButtonSize::Small)
        .key(key)
        .on_press(move |s: &mut PostmanState| {
            get_vars(s).push(EnvVarRow::new("", ""));
        })
        .build(p)
}

fn variables_modal(
    title: &str,
    vars: &[EnvVarRow],
    get_vars: fn(&mut PostmanState) -> &mut Vec<EnvVarRow>,
    cancel: El,
    save: El,
    p: Paint,
) -> El {
    let rows = dialog_var_rows(vars, p, "variables-var", get_vars);
    let body = col()
        .key("variables-dialog-body")
        .w_full()
        .gap(8.0)
        .child(
            text("Variable lookup order: Globals < Collection < Folder < Environment < Local.")
                .key("variables-precedence-hint")
                .font(p.description())
                .color(p.muted()),
        )
        .child(
            col()
                .key("variables-dialog-rows")
                .w_full()
                .gap(6.0)
                .children(rows),
        )
        .child(add_variable_button(p, "variables-add-var", get_vars));
    ModalPanel::new("variables-dialog", title.to_owned(), ModalWidth::Wide)
        .body(body)
        .button(cancel)
        .button(save)
        .build(p)
}

struct SettingsDialogFns {
    vars: fn(&mut PostmanState) -> &mut Vec<EnvVarRow>,
    pre: fn(&mut PostmanState) -> &mut TextEdit,
    post: fn(&mut PostmanState) -> &mut TextEdit,
    auth: fn(&mut PostmanState) -> &mut AuthConfig,
    auth_picker: fn(&mut PostmanState) -> &mut PickerState,
    api_key_picker: fn(&mut PostmanState) -> &mut PickerState,
}

fn auth_dialog_input(
    label: &str,
    value: &TextEdit,
    key: &'static str,
    secure: bool,
    get_field: fn(&mut AuthConfig) -> &mut TextEdit,
    get_auth: fn(&mut PostmanState) -> &mut AuthConfig,
    p: Paint,
) -> El {
    let mut input = TextInput::new(value).label(label).placeholder(label);
    if secure {
        input = input.secure();
    }
    input
        .width(None)
        .on_edit(move |s: &mut PostmanState| get_field(get_auth(s)))
        .build(p.k)
        .key(key)
}

#[allow(clippy::too_many_arguments)]
fn settings_dialog_modal(
    title: &str,
    key: &'static str,
    vars: &[EnvVarRow],
    pre_script: &TextEdit,
    test_script: &TextEdit,
    auth: &AuthConfig,
    auth_picker: &PickerState,
    api_key_picker: &PickerState,
    fns: &SettingsDialogFns,
    cancel: El,
    save: El,
    p: Paint,
    layer: &mut Vec<El>,
) -> El {
    let auth_picker_ui = Picker::new(
        "settings-auth-type-picker",
        &[
            PickerOption::new(AuthType::None.id(), AuthType::None.label()),
            PickerOption::new(AuthType::BasicAuth.id(), AuthType::BasicAuth.label()),
            PickerOption::new(AuthType::BearerToken.id(), AuthType::BearerToken.label()),
            PickerOption::new(AuthType::ApiKey.id(), AuthType::ApiKey.label()),
            PickerOption::new(AuthType::DigestAuth.id(), AuthType::DigestAuth.label()),
        ],
        Some(auth.auth_type.id()),
        auth_picker,
        fns.auth_picker,
    )
    .style(PickerStyle::Field)
    .label("Authentication")
    .width(200.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        let auth_type = AuthType::from_id(id);
        match &mut s.dialog {
            Some(Dialog::FolderSettings { auth, .. })
            | Some(Dialog::CollectionSettings { auth, .. }) => auth.auth_type = auth_type,
            _ => {}
        }
    })
    .build(p, layer)
    .key("settings-auth-type");
    let get_auth = fns.auth;
    let auth_fields: Vec<El> = match auth.auth_type {
        AuthType::BasicAuth | AuthType::DigestAuth => vec![
            auth_dialog_input(
                "Username",
                &auth.username,
                "settings-auth-username",
                false,
                |auth| &mut auth.username,
                get_auth,
                p,
            ),
            auth_dialog_input(
                "Password",
                &auth.password,
                "settings-auth-password",
                true,
                |auth| &mut auth.password,
                get_auth,
                p,
            ),
        ],
        AuthType::BearerToken => vec![auth_dialog_input(
            "Token",
            &auth.token,
            "settings-auth-token",
            true,
            |auth| &mut auth.token,
            get_auth,
            p,
        )],
        AuthType::ApiKey => {
            let location_picker = Picker::new(
                "settings-auth-api-key-location",
                &[
                    PickerOption::new("header", "Header"),
                    PickerOption::new("query", "Query Param"),
                ],
                Some(match auth.api_key_location {
                    crate::state::ApiKeyLocation::Header => "header",
                    crate::state::ApiKeyLocation::Query => "query",
                }),
                api_key_picker,
                fns.api_key_picker,
            )
            .style(PickerStyle::Field)
            .label("Add to")
            .width(180.0)
            .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
                let location = if id == "query" {
                    crate::state::ApiKeyLocation::Query
                } else {
                    crate::state::ApiKeyLocation::Header
                };
                match &mut s.dialog {
                    Some(Dialog::FolderSettings { auth, .. })
                    | Some(Dialog::CollectionSettings { auth, .. }) => {
                        auth.api_key_location = location;
                    }
                    _ => {}
                }
            })
            .build(p, layer)
            .key("settings-auth-api-key-location");
            vec![
                auth_dialog_input(
                    "Key",
                    &auth.api_key,
                    "settings-auth-api-key",
                    false,
                    |auth| &mut auth.api_key,
                    get_auth,
                    p,
                ),
                auth_dialog_input(
                    "Value",
                    &auth.api_key_value,
                    "settings-auth-api-key-value",
                    true,
                    |auth| &mut auth.api_key_value,
                    get_auth,
                    p,
                ),
                location_picker,
            ]
        }
        _ => vec![
            text("No authentication configured for this level.")
                .key("settings-auth-none")
                .font(p.description())
                .color(p.muted()),
        ],
    };
    let pre_ui = TextArea::new(pre_script)
        .rows(4)
        .width(None)
        .label("Pre-request script")
        .placeholder("Runs before every request in this scope")
        .on_edit(fns.pre)
        .build(p.k)
        .key("settings-pre-script");
    let test_ui = TextArea::new(test_script)
        .rows(4)
        .width(None)
        .label("Tests")
        .placeholder("Runs after every request in this scope")
        .on_edit(fns.post)
        .build(p.k)
        .key("settings-test-script");
    let rows = dialog_var_rows(vars, p, "settings-var", fns.vars);
    let body = col()
        .key("scope-settings-body")
        .w_full()
        .gap(8.0)
        .child(
            text("Authentication")
                .key("settings-auth-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(auth_picker_ui)
        .children(auth_fields)
        .child(pre_ui)
        .child(test_ui)
        .child(
            text("Variables")
                .key("settings-vars-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(col().key("settings-vars").w_full().gap(6.0).children(rows))
        .child(add_variable_button(p, "settings-add-var", fns.vars));
    ModalPanel::new(key, title.to_owned(), ModalWidth::Wide)
        .body(body)
        .button(cancel)
        .button(save)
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
        Dialog::SaveAsRequest { name, .. } => {
            let input = dialog_name_input(
                name,
                |s| match &mut s.dialog {
                    Some(Dialog::SaveAsRequest { name, .. }) => name,
                    _ => unreachable!("save-as dialog is open"),
                },
                "dialog-name",
                p,
            );
            ModalPanel::new("save-as-dialog", "Save request as", ModalWidth::Medium)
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
            let var_rows = dialog_var_rows(vars, p, "dialog-var", |s| match &mut s.dialog {
                Some(Dialog::Environment { vars, .. }) => vars,
                _ => unreachable!("environment dialog is open"),
            });
            let add_var = add_variable_button(p, "dialog-add-var", |s| match &mut s.dialog {
                Some(Dialog::Environment { vars, .. }) => vars,
                _ => unreachable!("environment dialog is open"),
            });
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
        Dialog::Variables { title, vars, .. } => variables_modal(
            title,
            vars,
            |s| match &mut s.dialog {
                Some(Dialog::Variables { vars, .. }) => vars,
                _ => unreachable!("variables dialog is open"),
            },
            cancel,
            save,
            p,
        ),
        Dialog::FolderSettings {
            vars,
            pre_script,
            test_script,
            auth,
            auth_picker,
            api_key_picker,
            ..
        } => {
            let fns = SettingsDialogFns {
                vars: |s| match &mut s.dialog {
                    Some(Dialog::FolderSettings { vars, .. }) => vars,
                    _ => unreachable!("folder settings dialog is open"),
                },
                pre: |s| match &mut s.dialog {
                    Some(Dialog::FolderSettings { pre_script, .. }) => pre_script.as_mut(),
                    _ => unreachable!("folder settings dialog is open"),
                },
                post: |s| match &mut s.dialog {
                    Some(Dialog::FolderSettings { test_script, .. }) => test_script.as_mut(),
                    _ => unreachable!("folder settings dialog is open"),
                },
                auth: |s| match &mut s.dialog {
                    Some(Dialog::FolderSettings { auth, .. }) => auth,
                    _ => unreachable!("folder settings dialog is open"),
                },
                auth_picker: |s| match &mut s.dialog {
                    Some(Dialog::FolderSettings { auth_picker, .. }) => auth_picker,
                    _ => unreachable!("folder settings dialog is open"),
                },
                api_key_picker: |s| match &mut s.dialog {
                    Some(Dialog::FolderSettings { api_key_picker, .. }) => api_key_picker,
                    _ => unreachable!("folder settings dialog is open"),
                },
            };
            settings_dialog_modal(
                "Folder settings",
                "folder-settings-dialog",
                vars,
                pre_script,
                test_script,
                auth,
                auth_picker,
                api_key_picker,
                &fns,
                cancel,
                save,
                p,
                layer,
            )
        }
        Dialog::CollectionSettings {
            vars,
            pre_script,
            test_script,
            auth,
            auth_picker,
            api_key_picker,
        } => {
            let fns = SettingsDialogFns {
                vars: |s| match &mut s.dialog {
                    Some(Dialog::CollectionSettings { vars, .. }) => vars,
                    _ => unreachable!("collection settings dialog is open"),
                },
                pre: |s| match &mut s.dialog {
                    Some(Dialog::CollectionSettings { pre_script, .. }) => pre_script.as_mut(),
                    _ => unreachable!("collection settings dialog is open"),
                },
                post: |s| match &mut s.dialog {
                    Some(Dialog::CollectionSettings { test_script, .. }) => test_script.as_mut(),
                    _ => unreachable!("collection settings dialog is open"),
                },
                auth: |s| match &mut s.dialog {
                    Some(Dialog::CollectionSettings { auth, .. }) => auth,
                    _ => unreachable!("collection settings dialog is open"),
                },
                auth_picker: |s| match &mut s.dialog {
                    Some(Dialog::CollectionSettings { auth_picker, .. }) => auth_picker,
                    _ => unreachable!("collection settings dialog is open"),
                },
                api_key_picker: |s| match &mut s.dialog {
                    Some(Dialog::CollectionSettings { api_key_picker, .. }) => api_key_picker,
                    _ => unreachable!("collection settings dialog is open"),
                },
            };
            settings_dialog_modal(
                "Collection settings",
                "collection-settings-dialog",
                vars,
                pre_script,
                test_script,
                auth,
                auth_picker,
                api_key_picker,
                &fns,
                cancel,
                save,
                p,
                layer,
            )
        }
        Dialog::BulkEdit { title, text, .. } => {
            let editor = TextArea::new(text)
                .rows(16)
                .width(None)
                .label("One entry per line")
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::BulkEdit { text, .. }) => text.as_mut(),
                    _ => unreachable!("bulk edit dialog is open"),
                })
                .build(p.k)
                .key("bulk-edit-text");
            ModalPanel::new("bulk-edit-dialog", title.clone(), ModalWidth::Wide)
                .body(editor)
                .button(cancel)
                .button(save)
                .build(p)
        }
        Dialog::RunnerSetup {
            title,
            iterations,
            data_file,
            delay_ms,
            retries,
            fail_fast,
            ..
        } => {
            let iterations = TextInput::new(iterations)
                .label("Iterations")
                .placeholder("1")
                .width(Some(160.0))
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::RunnerSetup { iterations, .. }) => iterations,
                    _ => unreachable!("runner setup dialog is open"),
                })
                .build(p.k)
                .key("runner-setup-iterations");
            let browse = icon_btn(
                &icons::OPEN_FILE,
                "Choose data file",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|_s: &mut PostmanState, tx: &mut Tx| {
                let options = FileDialogOptions {
                    title: "Choose CSV or JSON data file".to_owned(),
                    ..FileDialogOptions::default()
                }
                .filter("CSV / JSON", &["csv", "json"]);
                tx.open_file(options, |s: &mut PostmanState, result, _tx| {
                    if let Ok(Some(path)) = result
                        && let Some(Dialog::RunnerSetup { data_file, .. }) = &mut s.dialog
                    {
                        *data_file = TextEdit::new(path.to_string_lossy().to_string());
                    }
                });
            })
            .build(p.k)
            .key("runner-setup-browse");
            let data_file = TextInput::new(data_file)
                .label("Data file (CSV or JSON)")
                .placeholder("Optional path to CSV or JSON rows")
                .width(None)
                .trailing(browse)
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::RunnerSetup { data_file, .. }) => data_file,
                    _ => unreachable!("runner setup dialog is open"),
                })
                .build(p.k)
                .key("runner-setup-data-file");
            let delay_ms = TextInput::new(delay_ms)
                .label("Delay between requests (ms)")
                .placeholder("0")
                .width(Some(180.0))
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::RunnerSetup { delay_ms, .. }) => delay_ms,
                    _ => unreachable!("runner setup dialog is open"),
                })
                .build(p.k)
                .key("runner-setup-delay");
            let retries = TextInput::new(retries)
                .label("Retries per request")
                .placeholder("0")
                .width(Some(180.0))
                .on_edit(|s: &mut PostmanState| match &mut s.dialog {
                    Some(Dialog::RunnerSetup { retries, .. }) => retries,
                    _ => unreachable!("runner setup dialog is open"),
                })
                .build(p.k)
                .key("runner-setup-retries");
            let fail_fast_row =
                SettingsRow::new("runner-setup-fail-fast-row", "Stop on first failure")
                    .description("Fail-fast cancels remaining requests after a failing request.")
                    .switch(*fail_fast, |s: &mut PostmanState, on| {
                        if let Some(Dialog::RunnerSetup { fail_fast, .. }) = &mut s.dialog {
                            *fail_fast = on;
                        }
                    })
                    .build(p);
            let body = col()
                .key("runner-setup-body")
                .w_full()
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .child(iterations)
                        .child(delay_ms)
                        .child(retries),
                )
                .child(data_file)
                .child(fail_fast_row);
            ModalPanel::new("runner-setup-dialog", title.clone(), ModalWidth::Medium)
                .body(body)
                .button(cancel)
                .button(save)
                .build(p)
        }
        Dialog::Settings(draft) => settings_panel(draft, cancel, p, layer),
        Dialog::Import {
            source,
            curl,
            postman,
            openapi,
            error,
        } => import_panel(*source, curl, postman, openapi, error.as_deref(), cancel, p),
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
        Dialog::CodeGen { target, code } => codegen_panel(*target, code, p),
        Dialog::Cookies => cookies_panel(s, p),
        Dialog::Runner { title } => runner_panel(title, s, p),
    };

    ModalSheet::new("dialog-sheet", panel)
        .bounds(ScrimBounds::Window)
        .on_close(|s: &mut PostmanState| s.dialog = None)
        .mount(p, layer);
}
