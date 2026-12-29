//! Network settings: proxy routing, SSL verification, timeouts and large-response policy.

use anomaly_rune_ui::{PickerOption, PickerState};
use rune::TextEdit;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyMode {
    /// `ALL_PROXY` / `HTTPS_PROXY` / `HTTP_PROXY` / `NO_PROXY` environment variables.
    #[default]
    FromEnv,
    /// Connect directly to every host.
    None,
    /// Explicit `http://` proxy URL with an optional `NO_PROXY` list.
    Custom,
}

impl ProxyMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::FromEnv => "System (env)",
            Self::None => "Direct (no proxy)",
            Self::Custom => "Custom proxy",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::FromEnv => "from-env",
            Self::None => "none",
            Self::Custom => "custom",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "none" => Self::None,
            "custom" => Self::Custom,
            _ => Self::FromEnv,
        }
    }

    pub fn options() -> Vec<PickerOption> {
        [Self::FromEnv, Self::None, Self::Custom]
            .iter()
            .map(|mode| PickerOption::new(mode.id(), mode.label()))
            .collect()
    }
}

fn default_connect_timeout() -> u64 {
    10
}
fn default_request_timeout() -> u64 {
    60
}
fn default_follow_redirects() -> bool {
    true
}
fn default_memory_limit() -> u64 {
    2
}
fn default_max_response() -> u64 {
    512
}

/// Persisted network settings. New fields use serde defaults so older state files still load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    pub proxy_mode: ProxyMode,
    pub proxy_url: String,
    pub no_proxy: String,
    pub ignore_ssl_errors: bool,
    /// Dark mode override: None = follow system, Some(true) = dark, Some(false) = light.
    #[serde(default)]
    pub dark_mode: Option<bool>,
    /// Whether the client automatically follows HTTP redirects (301/302/303/307/308).
    #[serde(default = "default_follow_redirects")]
    pub follow_redirects: bool,
    #[serde(default = "default_connect_timeout")]
    pub connect_timeout_secs: u64,
    #[serde(default = "default_request_timeout")]
    pub request_timeout_secs: u64,
    /// Buffer up to this many MiB in memory before streaming the response to a temporary file.
    #[serde(default = "default_memory_limit")]
    pub memory_limit_mb: u64,
    /// Hard cap on response size in MiB.
    #[serde(default = "default_max_response")]
    pub max_response_mb: u64,
    /// Path to a PEM client certificate for mutual TLS (mTLS).
    #[serde(default)]
    pub client_cert_path: String,
    /// Path to the PEM private key matching the client certificate.
    #[serde(default)]
    pub client_key_path: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            proxy_mode: ProxyMode::FromEnv,
            proxy_url: String::new(),
            no_proxy: String::new(),
            ignore_ssl_errors: false,
            dark_mode: None,
            follow_redirects: true,
            connect_timeout_secs: default_connect_timeout(),
            request_timeout_secs: default_request_timeout(),
            memory_limit_mb: default_memory_limit(),
            max_response_mb: default_max_response(),
            client_cert_path: String::new(),
            client_key_path: String::new(),
        }
    }
}

impl AppSettings {
    pub fn request_timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.request_timeout_secs.max(1))
    }

    pub fn memory_limit_bytes(&self) -> usize {
        (self.memory_limit_mb.max(1) as usize) * 1024 * 1024
    }

    pub fn max_response_bytes(&self) -> u64 {
        self.max_response_mb.max(1) * 1024 * 1024
    }
}

/// Editable copy of [`AppSettings`] held by the settings dialog.
pub struct SettingsDraft {
    pub proxy_mode: ProxyMode,
    pub proxy_url: TextEdit,
    pub no_proxy: TextEdit,
    pub ignore_ssl_errors: bool,
    pub follow_redirects: bool,
    pub client_cert_path: TextEdit,
    pub client_key_path: TextEdit,
    pub dark_mode: TextEdit,
    pub connect_timeout: TextEdit,
    pub request_timeout: TextEdit,
    pub memory_limit: TextEdit,
    pub max_response: TextEdit,
    pub picker: PickerState,
    pub theme_picker: PickerState,
}

impl SettingsDraft {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            proxy_mode: settings.proxy_mode,
            proxy_url: TextEdit::new(settings.proxy_url.as_str()),
            no_proxy: TextEdit::new(settings.no_proxy.as_str()),
            ignore_ssl_errors: settings.ignore_ssl_errors,
            follow_redirects: settings.follow_redirects,
            client_cert_path: TextEdit::new(settings.client_cert_path.as_str()),
            client_key_path: TextEdit::new(settings.client_key_path.as_str()),
            dark_mode: TextEdit::new(
                settings
                    .dark_mode
                    .map(|b| if b { "dark" } else { "light" })
                    .unwrap_or("system"),
            ),
            connect_timeout: TextEdit::new(settings.connect_timeout_secs.to_string()),
            request_timeout: TextEdit::new(settings.request_timeout_secs.to_string()),
            memory_limit: TextEdit::new(settings.memory_limit_mb.to_string()),
            max_response: TextEdit::new(settings.max_response_mb.to_string()),
            picker: PickerState::new(),
            theme_picker: PickerState::new(),
        }
    }

    fn parse_limit(text: &str, fallback: u64, max: u64) -> u64 {
        text.trim().parse::<u64>().unwrap_or(fallback).clamp(1, max)
    }

    pub fn apply(&self) -> AppSettings {
        let defaults = AppSettings::default();
        AppSettings {
            proxy_mode: self.proxy_mode,
            proxy_url: self.proxy_url.text.trim().to_owned(),
            no_proxy: self.no_proxy.text.trim().to_owned(),
            ignore_ssl_errors: self.ignore_ssl_errors,
            follow_redirects: self.follow_redirects,
            dark_mode: match self.dark_mode.text.trim() {
                "dark" => Some(true),
                "light" => Some(false),
                _ => None,
            },
            client_cert_path: self.client_cert_path.text.trim().to_owned(),
            client_key_path: self.client_key_path.text.trim().to_owned(),
            connect_timeout_secs: Self::parse_limit(
                &self.connect_timeout.text,
                defaults.connect_timeout_secs,
                3600,
            ),
            request_timeout_secs: Self::parse_limit(
                &self.request_timeout.text,
                defaults.request_timeout_secs,
                3600,
            ),
            memory_limit_mb: Self::parse_limit(
                &self.memory_limit.text,
                defaults.memory_limit_mb,
                4096,
            ),
            max_response_mb: Self::parse_limit(
                &self.max_response.text,
                defaults.max_response_mb,
                4096,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_and_json_roundtrip() {
        let settings = AppSettings {
            proxy_mode: ProxyMode::Custom,
            proxy_url: "http://127.0.0.1:8080".into(),
            no_proxy: "127.0.0.1".into(),
            ignore_ssl_errors: true,
            dark_mode: Some(true),
            follow_redirects: true,
            connect_timeout_secs: 5,
            request_timeout_secs: 30,
            memory_limit_mb: 4,
            max_response_mb: 1024,
            client_cert_path: "".into(),
            client_key_path: "".into(),
        };
        let json = serde_json::to_string(&settings).expect("serialize settings");
        let parsed: AppSettings = serde_json::from_str(&json).expect("parse settings");
        assert_eq!(parsed, settings);

        let legacy =
            r#"{"proxy_mode":"None","proxy_url":"","no_proxy":"","ignore_ssl_errors":false}"#;
        let old: AppSettings = serde_json::from_str(legacy).expect("parse legacy settings");
        assert_eq!(old.connect_timeout_secs, 10);
        assert_eq!(old.request_timeout_secs, 60);
        assert_eq!(old.memory_limit_mb, 2);
        assert_eq!(old.max_response_mb, 512);
    }

    #[test]
    fn draft_parses_numeric_limits_safely() {
        let mut draft = SettingsDraft::from_settings(&AppSettings::default());
        draft.connect_timeout = TextEdit::new("not-a-number");
        draft.request_timeout = TextEdit::new("0");
        draft.memory_limit = TextEdit::new("999999");
        let applied = draft.apply();
        assert_eq!(applied.connect_timeout_secs, 10);
        assert_eq!(applied.request_timeout_secs, 1);
        assert_eq!(applied.memory_limit_mb, 4096);
    }
}
