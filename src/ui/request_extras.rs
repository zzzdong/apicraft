//! Additional request editor panels: variable status, OAuth2/SigV4 auth forms and per-request
//! settings overrides.

use anomaly_rune_ui::{Paint, Picker, PickerOption, PickerStyle, SettingsRow, Tone};
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{IconButtonVariant, TextInput};
use rune_theme_opencode::icons;

use crate::state::{
    AuthConfig, AuthType, BulkTarget, OAuthGrant, PostmanState, ProxyMode, RequestDraft,
};
use crate::ui::icon_btn;

fn truncate_value(value: &str, max: usize) -> String {
    if value.chars().count() > max {
        let head: String = value.chars().take(max).collect();
        format!("{head}…")
    } else {
        value.to_owned()
    }
}

/// Shows referenced `{{variables}}` with resolved values (masking secrets) or unresolved warnings.
pub(super) fn variable_status_bar(s: &PostmanState, p: Paint) -> Option<El> {
    let draft = s.active_draft()?;
    let inheritance = s.request_inheritance(s.active_request_id);
    let scopes = s.build_variable_scopes(draft, &inheritance);
    let merged = scopes.merged();
    let mut referenced: Vec<String> = Vec::new();
    let mut consider = |text: &str| {
        for name in crate::state::variables::referenced_variables(text) {
            if !referenced.contains(&name) {
                referenced.push(name);
            }
        }
    };
    consider(&draft.url.text);
    for row in draft
        .headers
        .iter()
        .chain(draft.query_params.iter())
        .chain(draft.params.iter())
    {
        consider(&row.name.text);
        consider(&row.value.text);
    }
    consider(&draft.body.text);
    consider(&draft.graphql_variables.text);
    consider(&draft.raw_content_type.text);
    if referenced.is_empty() {
        return None;
    }
    let secret_names = s.secret_variable_names();
    let mut chips: Vec<El> = Vec::new();
    let mut unresolved: Vec<String> = Vec::new();
    for name in referenced {
        if let Some((_, value)) = merged.iter().find(|(key, _)| key == &name) {
            let masked = secret_names.iter().any(|secret| secret == &name);
            let display = if masked {
                "••••••".to_owned()
            } else {
                truncate_value(value, 40)
            };
            chips.push(
                text(format!("{name}={display}"))
                    .key(format!("variable-chip-{name}"))
                    .font(p.meta())
                    .color(p.tone(Tone::Success)),
            );
        } else {
            unresolved.push(name.clone());
            chips.push(
                text(format!("{{{{{name}}}}} unresolved"))
                    .key(format!("variable-chip-{name}"))
                    .font(p.meta())
                    .color(p.tone(Tone::Danger)),
            );
        }
    }
    let mut wrapper = col().key("variable-status").w_full().gap(2.0).child(
        row()
            .key("variable-status-row")
            .w_full()
            .gap(8.0)
            .children(chips),
    );
    if !unresolved.is_empty() {
        wrapper = wrapper.child(
            text(format!("Unresolved variables: {}", unresolved.join(", ")))
                .key("unresolved-variables")
                .font(p.description())
                .color(p.tone(Tone::Danger)),
        );
    }
    Some(wrapper)
}

/// Builds a picker that appends `{{name}}` to the active request URL.
pub(super) fn variable_picker(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let options: Vec<PickerOption> = s
        .active_draft()
        .map(|draft| {
            let inheritance = s.request_inheritance(s.active_request_id);
            let scopes = s.build_variable_scopes(draft, &inheritance);
            scopes
                .merged()
                .into_iter()
                .map(|(name, value)| {
                    PickerOption::new(
                        name.clone(),
                        format!("{name} = {}", truncate_value(&value, 24)),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    Picker::new(
        "request-variable-picker",
        &options,
        None,
        &s.variable_picker,
        |s: &mut PostmanState| &mut s.variable_picker,
    )
    .style(PickerStyle::Field)
    .label("Insert variable")
    .width(140.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            let mut url = draft.url.text.clone();
            url.push_str(&format!("{{{{{id}}}}}"));
            draft.url = TextEdit::new(url);
        }
    })
    .build(p, layer)
    .key("request-variable-picker")
}

fn draft_auth_input(
    label: &str,
    key: &'static str,
    value: &TextEdit,
    secure: bool,
    p: Paint,
    field: fn(&mut AuthConfig) -> &mut TextEdit,
) -> El {
    let mut input = TextInput::new(value).label(label).placeholder(label);
    if secure {
        input = input.secure();
    }
    input
        .width(None)
        .on_edit(move |s: &mut PostmanState| {
            field(&mut s.active_draft_mut().expect("active draft").auth)
        })
        .build(p.k)
        .key(key)
}

fn apply_token_result(draft: &mut RequestDraft, result: Result<(), String>, success_message: &str) {
    match result {
        Ok(()) => draft.auth_message = Some(success_message.to_owned()),
        Err(error) => draft.auth_message = Some(format!("OAuth2 error: {error}")),
    }
}

pub(super) fn oauth_panel(
    s: &PostmanState,
    draft: &RequestDraft,
    p: Paint,
    layer: &mut Vec<El>,
) -> El {
    let grant_options: Vec<PickerOption> = OAuthGrant::ALL
        .iter()
        .map(|grant| PickerOption::new(grant.id(), grant.label()))
        .collect();
    let grant_picker = Picker::new(
        "auth-oauth-grant-picker",
        &grant_options,
        Some(draft.auth.oauth_grant.id()),
        &draft.oauth_grant_picker,
        |s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .oauth_grant_picker
        },
    )
    .style(PickerStyle::Field)
    .label("Grant type")
    .width(220.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            draft.auth.oauth_grant = OAuthGrant::from_id(id);
        }
    })
    .build(p, layer)
    .key("auth-oauth-grant");

    let authorize = icon_btn(
        &icons::GLOBE,
        "Open authorization URL",
        IconButtonVariant::GhostMuted,
    )
    .on_press(|s: &mut PostmanState, tx: &mut Tx| {
        let mut open_url: Option<String> = None;
        if let Some(draft) = s.active_draft_mut() {
            let mut auth = draft.auth.to_spec();
            let (verifier, challenge) = crate::state::auth::oauth_prepare_pkce(&mut auth);
            draft.auth.oauth_code_verifier = verifier;
            let state = crate::state::auth::random_state();
            let url = crate::state::auth::oauth_authorization_url(&auth, &state, &challenge);
            draft.auth_message = Some(format!("Authorization URL: {url}"));
            open_url = Some(url);
        }
        if let Some(url) = open_url
            && let Err(error) = tx.open_url(&url)
            && let Some(draft) = s.active_draft_mut()
        {
            draft.auth_message = Some(format!(
                "Could not open browser: {error}\nAuthorization URL: {url}"
            ));
        }
        tx.instant();
    })
    .build(p.k)
    .key("oauth-authorize");
    let fetch_token = icon_btn(
        &icons::ARROW_RIGHT,
        "Fetch token with client credentials",
        IconButtonVariant::GhostMuted,
    )
    .on_press(|s: &mut PostmanState, tx: &mut Tx| {
        let settings = s.settings.clone();
        if let Some(draft) = s.active_draft_mut() {
            let mut auth = draft.auth.to_spec();
            let result = crate::state::auth::oauth_fetch_client_credentials(&mut auth, &settings);
            if result.is_ok() {
                draft.auth.oauth_access_token = TextEdit::new(auth.oauth_access_token);
                draft.auth.oauth_refresh_token = TextEdit::new(auth.oauth_refresh_token);
                draft.auth.oauth_expires_at = auth.oauth_expires_at;
            }
            apply_token_result(draft, result, "Access token acquired.");
        }
        tx.instant();
    })
    .build(p.k)
    .key("oauth-get-token");
    let refresh = icon_btn(
        &icons::ARROW_RIGHT,
        "Refresh access token",
        IconButtonVariant::GhostMuted,
    )
    .on_press(|s: &mut PostmanState, tx: &mut Tx| {
        let settings = s.settings.clone();
        if let Some(draft) = s.active_draft_mut() {
            let mut auth = draft.auth.to_spec();
            let result = crate::state::auth::oauth_fetch_refresh(&mut auth, &settings);
            if result.is_ok() {
                draft.auth.oauth_access_token = TextEdit::new(auth.oauth_access_token);
                draft.auth.oauth_refresh_token = TextEdit::new(auth.oauth_refresh_token);
                draft.auth.oauth_expires_at = auth.oauth_expires_at;
            }
            apply_token_result(draft, result, "Access token refreshed.");
        }
        tx.instant();
    })
    .build(p.k)
    .key("oauth-refresh");
    let exchange = icon_btn(
        &icons::ARROW_RIGHT,
        "Exchange authorization code for token",
        IconButtonVariant::GhostMuted,
    )
    .on_press(|s: &mut PostmanState, tx: &mut Tx| {
        let settings = s.settings.clone();
        if let Some(draft) = s.active_draft_mut() {
            let code = draft.auth.oauth_authorization_code.text.trim().to_owned();
            if code.is_empty() {
                draft.auth_message = Some("Paste the authorization code first.".to_owned());
            } else {
                let mut auth = draft.auth.to_spec();
                let result =
                    crate::state::auth::oauth_fetch_authorization_code(&mut auth, &code, &settings);
                if result.is_ok() {
                    draft.auth.oauth_access_token = TextEdit::new(auth.oauth_access_token);
                    draft.auth.oauth_refresh_token = TextEdit::new(auth.oauth_refresh_token);
                    draft.auth.oauth_expires_at = auth.oauth_expires_at;
                }
                apply_token_result(draft, result, "Authorization code exchanged.");
            }
        }
        tx.instant();
    })
    .build(p.k)
    .key("oauth-exchange-code");

    let expiry = if draft.auth.oauth_expires_at > 0 {
        let now = crate::state::auth::now_secs();
        if draft.auth.oauth_expires_at > now {
            format!(
                "Access token expires in {}s",
                draft.auth.oauth_expires_at - now
            )
        } else {
            "Access token expired".to_owned()
        }
    } else {
        "No token expiry recorded".to_owned()
    };

    let fields = col()
        .key("auth-oauth")
        .w_full()
        .gap(6.0)
        .px(12.0)
        .py(8.0)
        .child(grant_picker)
        .child(draft_auth_input(
            "Authorization URL",
            "oauth-auth-url",
            &draft.auth.oauth_auth_url,
            false,
            p,
            |auth| &mut auth.oauth_auth_url,
        ))
        .child(draft_auth_input(
            "Token URL",
            "oauth-token-url",
            &draft.auth.oauth_token_url,
            false,
            p,
            |auth| &mut auth.oauth_token_url,
        ))
        .child(draft_auth_input(
            "Client ID",
            "oauth-client-id",
            &draft.auth.oauth_client_id,
            false,
            p,
            |auth| &mut auth.oauth_client_id,
        ))
        .child(draft_auth_input(
            "Client secret",
            "oauth-client-secret",
            &draft.auth.oauth_client_secret,
            true,
            p,
            |auth| &mut auth.oauth_client_secret,
        ))
        .child(draft_auth_input(
            "Scope",
            "oauth-scope",
            &draft.auth.oauth_scope,
            false,
            p,
            |auth| &mut auth.oauth_scope,
        ))
        .child(draft_auth_input(
            "Redirect URI",
            "oauth-redirect-uri",
            &draft.auth.oauth_redirect_uri,
            false,
            p,
            |auth| &mut auth.oauth_redirect_uri,
        ))
        .child(
            row()
                .key("oauth-actions")
                .w_full()
                .gap(6.0)
                .child(authorize)
                .child(exchange)
                .child(fetch_token)
                .child(refresh),
        )
        .child(draft_auth_input(
            "Authorization code (paste after authorizing)",
            "oauth-authorization-code",
            &draft.auth.oauth_authorization_code,
            false,
            p,
            |auth| &mut auth.oauth_authorization_code,
        ))
        .child(draft_auth_input(
            "Access token",
            "oauth-access-token",
            &draft.auth.oauth_access_token,
            true,
            p,
            |auth| &mut auth.oauth_access_token,
        ))
        .child(draft_auth_input(
            "Refresh token",
            "oauth-refresh-token",
            &draft.auth.oauth_refresh_token,
            true,
            p,
            |auth| &mut auth.oauth_refresh_token,
        ))
        .child(
            text(expiry)
                .key("oauth-expiry")
                .font(p.description())
                .color(p.muted()),
        )
        .children(draft.auth_message.as_ref().map(|message| {
            text(message.clone())
                .key("auth-message")
                .font(p.description())
                .color(p.text())
                .wrap()
                .wrap_anywhere()
        }));
    let _ = s;
    col()
        .key("auth-oauth-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(fields)
}

pub(super) fn aws_panel(draft: &RequestDraft, p: Paint) -> El {
    let fields = col()
        .key("auth-aws")
        .w_full()
        .gap(6.0)
        .px(12.0)
        .py(8.0)
        .child(draft_auth_input(
            "Access key ID",
            "auth-aws-access-key",
            &draft.auth.aws_access_key,
            false,
            p,
            |auth| &mut auth.aws_access_key,
        ))
        .child(draft_auth_input(
            "Secret access key",
            "auth-aws-secret-key",
            &draft.auth.aws_secret_key,
            true,
            p,
            |auth| &mut auth.aws_secret_key,
        ))
        .child(draft_auth_input(
            "Session token (optional)",
            "auth-aws-session-token",
            &draft.auth.aws_session_token,
            true,
            p,
            |auth| &mut auth.aws_session_token,
        ))
        .child(draft_auth_input(
            "Region",
            "auth-aws-region",
            &draft.auth.aws_region,
            false,
            p,
            |auth| &mut auth.aws_region,
        ))
        .child(draft_auth_input(
            "Service",
            "auth-aws-service",
            &draft.auth.aws_service,
            false,
            p,
            |auth| &mut auth.aws_service,
        ))
        .child(
            text("Requests are signed with AWS Signature Version 4 on send.")
                .key("auth-aws-hint")
                .font(p.description())
                .color(p.muted()),
        );
    col()
        .key("auth-aws-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(fields)
}

#[allow(clippy::too_many_arguments)]
fn tri_option_picker(
    id: &'static str,
    key: &'static str,
    label: &str,
    value: Option<bool>,
    picker: &anomaly_rune_ui::PickerState,
    get_picker: fn(&mut PostmanState) -> &mut anomaly_rune_ui::PickerState,
    set_value: fn(&mut RequestDraft, Option<bool>),
    p: Paint,
    layer: &mut Vec<El>,
) -> El {
    let options = vec![
        PickerOption::new("inherit", "Inherit"),
        PickerOption::new("true", "Yes"),
        PickerOption::new("false", "No"),
    ];
    let current = match value {
        None => "inherit",
        Some(true) => "true",
        Some(false) => "false",
    };
    Picker::new(id, &options, Some(current), picker, get_picker)
        .style(PickerStyle::Field)
        .label(label)
        .width(150.0)
        .on_choose(move |s: &mut PostmanState, id, _: &mut Tx| {
            let parsed = match id {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
            if let Some(draft) = s.active_draft_mut() {
                set_value(draft, parsed);
            }
        })
        .build(p, layer)
        .key(key)
}

pub(super) fn request_settings_panel(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let draft = s.active_draft().expect("active draft");
    let settings = &draft.request_settings;
    let timeout = TextInput::new(&settings.timeout)
        .label("Request timeout (seconds)")
        .placeholder("Inherit global")
        .width(Some(180.0))
        .on_edit(|s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .timeout
        })
        .build(p.k)
        .key("request-setting-timeout");
    let max_response = TextInput::new(&settings.max_response)
        .label("Max response size (MiB)")
        .placeholder("Inherit global")
        .width(Some(180.0))
        .on_edit(|s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .max_response
        })
        .build(p.k)
        .key("request-setting-max-response");
    let retries = TextInput::new(&settings.retries)
        .label("Retries on network errors")
        .placeholder("0")
        .width(Some(180.0))
        .on_edit(|s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .retries
        })
        .build(p.k)
        .key("request-setting-retries");
    let follow = tri_option_picker(
        "request-setting-follow-picker",
        "request-setting-follow",
        "Follow redirects",
        settings.follow_redirects,
        &settings.follow_picker,
        |s| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .follow_picker
        },
        |draft, value| draft.request_settings.follow_redirects = value,
        p,
        layer,
    );
    let ssl = tri_option_picker(
        "request-setting-ssl-picker",
        "request-setting-ssl",
        "Ignore TLS errors",
        settings.ignore_ssl_errors,
        &settings.ssl_picker,
        |s| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .ssl_picker
        },
        |draft, value| draft.request_settings.ignore_ssl_errors = value,
        p,
        layer,
    );
    let proxy_options = vec![
        PickerOption::new("inherit", "Inherit global"),
        PickerOption::new("from-env", "System (env)"),
        PickerOption::new("none", "Direct (no proxy)"),
        PickerOption::new("custom", "Custom proxy"),
    ];
    let proxy_current = match settings.proxy_mode {
        None => "inherit",
        Some(ProxyMode::FromEnv) => "from-env",
        Some(ProxyMode::None) => "none",
        Some(ProxyMode::Custom) => "custom",
    };
    let proxy = Picker::new(
        "request-setting-proxy-picker",
        &proxy_options,
        Some(proxy_current),
        &settings.proxy_picker,
        |s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .proxy_picker
        },
    )
    .style(PickerStyle::Field)
    .label("Proxy mode")
    .width(200.0)
    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
        if let Some(draft) = s.active_draft_mut() {
            draft.request_settings.proxy_mode = match id {
                "from-env" => Some(ProxyMode::FromEnv),
                "none" => Some(ProxyMode::None),
                "custom" => Some(ProxyMode::Custom),
                _ => None,
            };
        }
    })
    .build(p, layer)
    .key("request-setting-proxy");
    let proxy_url = TextInput::new(&settings.proxy_url)
        .label("Custom proxy URL")
        .placeholder("http://127.0.0.1:8080")
        .width(None)
        .on_edit(|s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .proxy_url
        })
        .build(p.k)
        .key("request-setting-proxy-url");
    let no_proxy = TextInput::new(&settings.no_proxy)
        .label("NO_PROXY list")
        .placeholder("localhost,.internal")
        .width(None)
        .on_edit(|s: &mut PostmanState| {
            &mut s
                .active_draft_mut()
                .expect("active draft")
                .request_settings
                .no_proxy
        })
        .build(p.k)
        .key("request-setting-no-proxy");
    let content = col()
        .key("settings-panel")
        .w_full()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .child(
            text("Per-request overrides (leave fields blank or Inherit to use global settings).")
                .key("request-settings-hint")
                .font(p.description())
                .color(p.muted()),
        )
        .child(
            row()
                .key("request-settings-row-1")
                .w_full()
                .gap(10.0)
                .child(timeout)
                .child(max_response)
                .child(retries),
        )
        .child(
            row()
                .key("request-settings-row-2")
                .w_full()
                .gap(10.0)
                .child(follow)
                .child(ssl)
                .child(proxy),
        )
        .child(
            row()
                .key("request-settings-row-3")
                .w_full()
                .gap(10.0)
                .child(proxy_url)
                .child(no_proxy),
        );
    col()
        .key("request-settings-scroll")
        .w_full()
        .h(crate::ui::REQUEST_PANEL_H)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content)
}

#[allow(dead_code)]
fn _keep_imports(_: BulkTarget, _: AuthType, _: SettingsRow) {}
