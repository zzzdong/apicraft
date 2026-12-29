//! Workspace, rename and environment editor modals.

use anomaly_rune_ui::{
    Button, ButtonSize, ButtonTone, Callout, ModalPanel, ModalSheet, ModalWidth, Paint, Picker,
    PickerOption, PickerStyle, ScrimBounds, SettingsRow,
};
use rune::{Color, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{CodeView, IconButtonVariant, TextArea, TextInput};
use rune_theme_opencode::icons;

use crate::state::{Dialog, EnvVarRow, ImportSource, PostmanState, ProxyMode, SettingsDraft};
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

fn runner_panel(
    title: &str,
    summary: Option<&crate::runner::RunSummary>,
    running: bool,
    p: Paint,
) -> El {
    let Some(summary) = summary else {
        let body = col()
            .key("runner-running")
            .w_full()
            .gap(8.0)
            .px(12.0)
            .py(16.0)
            .child(
                text(if running {
                    "Running collection…"
                } else {
                    "Run has not started yet"
                })
                .key("runner-running-title")
                .font(p.row_title())
                .color(p.text()),
            )
            .child(
                text("Requests run in order with the active environment and extracted variables.")
                    .key("runner-running-desc")
                    .font(p.description())
                    .color(p.muted()),
            );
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
        return panel.build(p);
    };
    let rows: Vec<El> = summary
        .results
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
            row()
                .key(format!("runner-result-{index}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .px(8.0)
                .py(5.0)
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
        .collect();
    let body = col()
        .key("runner-body")
        .w_full()
        .gap(6.0)
        .child(
            text(format!(
                "{} requests · {} passed · {} failed · {} ms{}",
                summary.results.len(),
                summary.passed(),
                summary.failed(),
                summary.duration_ms,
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
        )
        .child(col().key("runner-results").w_full().gap(0.0).children(rows));
    ModalPanel::new("runner-dialog", title, ModalWidth::Wide)
        .body(body)
        .button(
            Button::new("Close")
                .tone(ButtonTone::Primary)
                .key("dialog-close")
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
        Dialog::Runner { title } => {
            runner_panel(title, s.runner_summary.as_ref(), s.runner_running, p)
        }
    };

    ModalSheet::new("dialog-sheet", panel)
        .bounds(ScrimBounds::Window)
        .on_close(|s: &mut PostmanState| s.dialog = None)
        .mount(p, layer);
}
