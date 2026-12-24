//! One editable request and its independent execution state.

use std::path::PathBuf;
use std::time::SystemTime;

use anomaly_rune_ui::PickerState;
use rune::{Latest, TextEdit, Tx, Waker};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::state::http::{
    append_query, collect_headers, execute_http, run_post_response_script, run_pre_request_script,
    set_header, substitute_variables,
};
use crate::state::{AppSettings, MethodChoice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestTab {
    #[default]
    Headers,
    Body,
    Script,
    Params,
    Auth,
    Tests,
}

impl RequestTab {
    pub const ALL: [Self; 6] = [
        Self::Headers,
        Self::Body,
        Self::Script,
        Self::Params,
        Self::Auth,
        Self::Tests,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Headers => "tab-headers",
            Self::Body => "tab-body",
            Self::Script => "tab-script",
            Self::Params => "tab-params",
            Self::Auth => "tab-auth",
            Self::Tests => "tab-tests",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Headers => "Headers",
            Self::Body => "Body",
            Self::Script => "Pre-request Script",
            Self::Params => "Params",
            Self::Auth => "Auth",
            Self::Tests => "Tests",
        }
    }
}

/// Body encoding type for the request, mirroring Postman's body tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyType {
    /// No request body (e.g. GET / HEAD).
    #[default]
    None,
    /// `application/x-www-form-urlencoded` key/value pairs.
    UrlEncoded,
    /// `multipart/form-data` with fields and optional files.
    MultipartForm,
    /// `application/json` raw text.
    Json,
    /// Plain text, `text/plain; charset=utf-8`.
    RawText,
}

impl BodyType {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::UrlEncoded,
        Self::MultipartForm,
        Self::Json,
        Self::RawText,
    ];

    #[allow(dead_code)]
    pub const fn key(self) -> &'static str {
        match self {
            Self::None => "body-type-none",
            Self::UrlEncoded => "body-type-urlencoded",
            Self::MultipartForm => "body-type-form-data",
            Self::Json => "body-type-json",
            Self::RawText => "body-type-text",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::UrlEncoded => "application/x-www-form-urlencoded",
            Self::MultipartForm => "multipart/form-data",
            Self::Json => "application/json",
            Self::RawText => "text/plain",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::UrlEncoded => "urlencoded",
            Self::MultipartForm => "form-data",
            Self::Json => "json",
            Self::RawText => "text",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "urlencoded" => Self::UrlEncoded,
            "form-data" => Self::MultipartForm,
            "json" => Self::Json,
            "text" => Self::RawText,
            _ => Self::None,
        }
    }

    /// Whether this body type carries a request body.
    pub const fn sends_body(self) -> bool {
        matches!(
            self,
            Self::UrlEncoded | Self::MultipartForm | Self::Json | Self::RawText
        )
    }

    /// Default content-type for this body type (multipart boundary appended later).
    pub const fn content_type(self) -> Option<&'static str> {
        match self {
            Self::UrlEncoded => Some("application/x-www-form-urlencoded"),
            Self::MultipartForm => Some("multipart/form-data"),
            Self::Json => Some("application/json"),
            Self::RawText => Some("text/plain; charset=utf-8"),
            Self::None => None,
        }
    }
}

/// One editable key/value row, used for headers and environment variables.
pub struct KvRow {
    pub name: TextEdit,
    pub value: TextEdit,
}

impl KvRow {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: TextEdit::new(name),
            value: TextEdit::new(value),
        }
    }
}

pub type HeaderRow = KvRow;
pub type EnvVarRow = KvRow;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseView {
    pub status: u16,
    pub reason: String,
    /// First 64 KiB of the response body for UI display.
    pub body: String,
    pub bytes_received: u64,
    /// Set when the body exceeded the in-memory threshold and was streamed to a temp file.
    pub body_file: Option<PathBuf>,
    /// Response headers as received from the server.
    pub headers: Vec<(String, String)>,
    /// Request duration in milliseconds.
    pub duration_ms: u64,
    /// Test assertion results (if test script is enabled).
    pub test_results: Vec<TestResult>,
}

/// A single entry in the request history, mirroring Postman's History tab.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestHistoryEntry {
    pub id: u64,
    pub method: String,
    pub url: String,
    pub status_code: u16,
    pub status_reason: String,
    pub duration_ms: u64,
    /// ISO 8601 timestamp when the request was sent.
    pub timestamp: String,
    pub response_body: String,
    pub response_headers: Vec<(String, String)>,
}

impl RequestHistoryEntry {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        method: String,
        url: String,
        status_code: u16,
        status_reason: String,
        duration_ms: u64,
        response_body: String,
        response_headers: Vec<(String, String)>,
    ) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs().to_string())
            .unwrap_or_default();
        Self {
            id,
            method,
            url,
            status_code,
            status_reason,
            duration_ms,
            timestamp,
            response_body,
            response_headers,
        }
    }
}

/// Result of a single test assertion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    pub error: Option<String>,
}

/// Request authentication configuration, mirroring Postman's Auth tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthType {
    #[default]
    None,
    BasicAuth,
    BearerToken,
    ApiKey,
}

impl AuthType {
    pub const ALL: [Self; 4] = [Self::None, Self::BasicAuth, Self::BearerToken, Self::ApiKey];

    pub const fn label(&self) -> &'static str {
        match self {
            Self::None => "None",
            Self::BasicAuth => "Basic Auth",
            Self::BearerToken => "Bearer Token",
            Self::ApiKey => "API Key",
        }
    }

    pub const fn id(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::BasicAuth => "basic-auth",
            Self::BearerToken => "bearer-token",
            Self::ApiKey => "api-key",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "basic-auth" => Self::BasicAuth,
            "bearer-token" => Self::BearerToken,
            "api-key" => Self::ApiKey,
            _ => Self::None,
        }
    }
}

/// Where to send an API Key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiKeyLocation {
    #[default]
    Header,
    Query,
}

impl ApiKeyLocation {
    #[expect(dead_code)]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Header => "Header",
            Self::Query => "Query Param",
        }
    }
}

/// Full authentication configuration for a request.
/// Uses `TextEdit` for fields so they can be bound directly to UI inputs.
#[derive(Clone, Debug)]
pub struct AuthConfig {
    pub auth_type: AuthType,
    /// Basic Auth username.
    pub username: TextEdit,
    /// Basic Auth password.
    pub password: TextEdit,
    /// Bearer token value.
    pub token: TextEdit,
    /// API Key name (header name or query param name).
    pub api_key: TextEdit,
    /// API Key value.
    pub api_key_value: TextEdit,
    /// Whether to send the API Key in a header or query parameter.
    pub api_key_location: ApiKeyLocation,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            auth_type: AuthType::None,
            username: TextEdit::new(""),
            password: TextEdit::new(""),
            token: TextEdit::new(""),
            api_key: TextEdit::new(""),
            api_key_value: TextEdit::new(""),
            api_key_location: ApiKeyLocation::Header,
        }
    }
}

impl AuthConfig {
    /// Apply authentication to the given headers and query pairs.
    pub fn apply_to(&self, headers: &mut Vec<(String, String)>, query: &mut Vec<(String, String)>) {
        match self.auth_type {
            AuthType::None => {}
            AuthType::BasicAuth => {
                if !self.username.text.is_empty() || !self.password.text.is_empty() {
                    let credentials = format!("{}:{}", self.username.text, self.password.text);
                    let encoded = crate::util::base64_encode(credentials.as_bytes());
                    headers.push(("Authorization".to_owned(), format!("Basic {encoded}")));
                }
            }
            AuthType::BearerToken => {
                if !self.token.text.is_empty() {
                    headers.push((
                        "Authorization".to_owned(),
                        format!("Bearer {}", self.token.text),
                    ));
                }
            }
            AuthType::ApiKey => {
                if !self.api_key.text.is_empty() && !self.api_key_value.text.is_empty() {
                    match self.api_key_location {
                        ApiKeyLocation::Header => {
                            headers
                                .push((self.api_key.text.clone(), self.api_key_value.text.clone()));
                        }
                        ApiKeyLocation::Query => {
                            query
                                .push((self.api_key.text.clone(), self.api_key_value.text.clone()));
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptEffects {
    pub headers: Vec<(String, String)>,
    pub query: Vec<(String, String)>,
    pub logs: Vec<String>,
}

impl ScriptEffects {
    /// Human-readable summary of what the script did, shown under the script field.
    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        for (name, value) in &self.headers {
            lines.push(format!("setHeader {name}: {value}"));
        }
        for (name, value) in &self.query {
            lines.push(format!("setQuery {name}={value}"));
        }
        lines.extend(self.logs.iter().cloned());
        lines.join("\n")
    }
}

/// An HTTP cookie, stored per domain/path in the cookie jar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    /// Max-Age in seconds (optional).
    pub max_age: Option<u64>,
    /// Set-Cookie timestamp (Unix seconds).
    pub created_at: u64,
    pub http_only: bool,
    pub secure: bool,
}

impl Cookie {
    pub fn new(name: String, value: String, domain: String, path: String) -> Self {
        Self {
            name,
            value,
            domain,
            path,
            max_age: None,
            created_at: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            http_only: false,
            secure: false,
        }
    }

    /// Whether the cookie is still valid (not expired).
    pub fn is_expired(&self) -> bool {
        if let Some(max_age) = self.max_age {
            let now = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            now >= self.created_at.saturating_add(max_age)
        } else {
            false
        }
    }

    /// Whether the cookie matches the given domain (simple suffix match).
    pub fn matches_domain(&self, domain: &str) -> bool {
        let d = domain.to_ascii_lowercase();
        let c = self.domain.to_ascii_lowercase();
        d == c || d.ends_with(&format!(".{c}"))
    }

    /// Whether the cookie matches the given path.
    pub fn matches_path(&self, path: &str) -> bool {
        self.path == "/" || path.starts_with(&self.path)
    }
}

/// Cookie jar storing cookies per domain, shared across all requests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieJar {
    pub cookies: Vec<Cookie>,
}

impl CookieJar {
    /// Get all cookies that should be sent with a request to the given domain/path.
    pub fn get_cookies(&self, domain: &str, path: &str) -> Vec<&Cookie> {
        self.cookies
            .iter()
            .filter(|c| !c.is_expired() && c.matches_domain(domain) && c.matches_path(path))
            .collect()
    }

    /// Add or update a cookie from a Set-Cookie header.
    pub fn set_cookie(&mut self, cookie: Cookie) {
        // Remove existing cookie with same name/domain/path.
        self.cookies.retain(|c| {
            !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
        });
        self.cookies.push(cookie);
    }

    /// Remove all expired cookies.
    #[expect(dead_code)]
    pub fn remove_expired(&mut self) {
        self.cookies.retain(|c| !c.is_expired());
    }

    /// Build a Cookie header value for the given domain/path.
    pub fn cookie_header(&self, domain: &str, path: &str) -> Option<String> {
        let cookies = self.get_cookies(domain, path);
        if cookies.is_empty() {
            return None;
        }
        Some(
            cookies
                .iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
}

/// One editable request, held either in the sidebar tree or referenced by an open tab.
pub struct RequestDraft {
    pub name: String,
    pub method: MethodChoice,
    pub method_picker: PickerState,
    pub url: TextEdit,
    pub active_tab: RequestTab,
    pub headers: Vec<HeaderRow>,
    /// URL query parameters (Params tab), always appended to the request URL.
    pub params: Vec<HeaderRow>,
    /// Body encoding type.
    pub body_type: BodyType,
    /// Request authentication configuration.
    pub auth: AuthConfig,
    /// Picker state for the auth type selector.
    pub auth_picker: PickerState,
    /// Picker state for the body type selector.
    pub body_picker: PickerState,
    pub body: TextEdit,
    /// Human-readable request description.
    pub description: TextEdit,
    /// Request tags for organization and filtering.
    pub tags: Vec<String>,
    pub script_enabled: bool,
    pub script: TextEdit,
    pub script_output: TextEdit,
    /// Whether to run the post-response test script.
    pub tests_enabled: bool,
    /// Test script source (rune-psychoscript with `pm.test(name, fn)` API).
    pub tests: TextEdit,
    pub response: Option<ResponseView>,
    pub response_body: TextEdit,
    pub error: Option<String>,
    pub in_flight: bool,
    pub latest: Latest<Result<ResponseView, String>>,
    pub cancel: CancellationToken,
}

impl RequestDraft {
    pub fn new(name: impl Into<String>, waker: Option<Waker>) -> Self {
        let latest = match waker {
            Some(waker) => Latest::new(waker),
            None => Latest::default(),
        };
        Self {
            name: name.into(),
            method: MethodChoice::Get,
            method_picker: PickerState::new(),
            url: TextEdit::new(""),
            active_tab: RequestTab::Headers,
            headers: vec![HeaderRow::new("", "")],
            params: vec![HeaderRow::new("", "")],
            body_type: BodyType::None,
            auth: AuthConfig::default(),
            auth_picker: PickerState::new(),
            body_picker: PickerState::new(),
            body: TextEdit::new(""),
            description: TextEdit::new(""),
            tags: Vec::new(),
            script_enabled: false,
            script: TextEdit::new(
                "setHeader(\"X-Client\", \"apicraft\");\nsetQuery(\"source\", \"rune\");",
            ),
            script_output: TextEdit::new(""),
            tests_enabled: false,
            tests: TextEdit::new(
                "pm.test(\"Status code is 200\", function () {\n  pm.response.to.have.status(200);\n});\n",
            ),
            response: None,
            response_body: TextEdit::new(""),
            error: None,
            in_flight: false,
            latest,
            cancel: CancellationToken::new(),
        }
    }

    pub fn add_header(&mut self) {
        self.headers.push(HeaderRow::new("", ""));
    }

    pub fn remove_header(&mut self, index: usize) {
        if index < self.headers.len() {
            self.headers.remove(index);
        }
        if self.headers.is_empty() {
            self.headers.push(HeaderRow::new("", ""));
        }
    }

    pub fn set_headers(&mut self, pairs: &[(&str, &str)]) {
        self.headers = pairs
            .iter()
            .map(|(name, value)| HeaderRow::new(*name, *value))
            .collect();
        if self.headers.is_empty() {
            self.headers.push(HeaderRow::new("", ""));
        }
    }

    pub fn add_param(&mut self) {
        self.params.push(HeaderRow::new("", ""));
    }

    pub fn remove_param(&mut self, index: usize) {
        if index < self.params.len() {
            self.params.remove(index);
        }
        if self.params.is_empty() {
            self.params.push(HeaderRow::new("", ""));
        }
    }

    /// Start a request: run the optional pre-request script, apply environment variables, and
    /// dispatch from a `Latest` closure so the UI thread never blocks on network I/O.
    pub fn send(&mut self, env_vars: &[(String, String)], settings: AppSettings, tx: &mut Tx) {
        // Cancel any in-flight request before starting a new one.
        self.cancel.cancel();
        self.cancel = CancellationToken::new();
        let cancel = self.cancel.clone();

        let url = self.url.text.trim();
        if url.is_empty() {
            self.response = None;
            self.response_body = TextEdit::new("");
            self.script_output = TextEdit::new("");
            self.error = Some("Enter a URL before sending the request.".to_owned());
            self.in_flight = false;
            tx.instant();
            return;
        }
        let method = self.method.http();

        let mut headers = collect_headers(&self.headers);
        let mut query = Vec::<(String, String)>::new();
        self.script_output = TextEdit::new("");

        if self.script_enabled && !self.script.text.trim().is_empty() {
            match run_pre_request_script(&self.script.text, env_vars) {
                Ok(effects) => {
                    self.script_output = TextEdit::new(effects.summary());
                    for (name, value) in &effects.headers {
                        set_header(&mut headers, name.clone(), value.clone());
                    }
                    query.extend(effects.query.iter().cloned());
                }
                Err(message) => {
                    self.script_output = TextEdit::new(format!("error: {message}"));
                    self.response = None;
                    self.response_body = TextEdit::new("");
                    self.error = Some(format!("Pre-request script failed: {message}"));
                    self.in_flight = false;
                    tx.instant();
                    return;
                }
            }
        }

        // Append URL query parameters from the Params tab.
        for param in &self.params {
            let name = param.name.text.trim();
            if name.is_empty() {
                continue;
            }
            let value = param.value.text.trim();
            query.push((name.to_owned(), value.to_owned()));
        }

        for (_, value) in &mut headers {
            *value = substitute_variables(value, env_vars);
        }
        for (_, value) in &mut query {
            *value = substitute_variables(value, env_vars);
        }
        let url = substitute_variables(url, env_vars);

        // Apply authentication (supports variable substitution in auth fields).
        let mut auth = self.auth.clone();
        auth.username = TextEdit::new(substitute_variables(&auth.username.text, env_vars));
        auth.password = TextEdit::new(substitute_variables(&auth.password.text, env_vars));
        auth.token = TextEdit::new(substitute_variables(&auth.token.text, env_vars));
        auth.api_key = TextEdit::new(substitute_variables(&auth.api_key.text, env_vars));
        auth.api_key_value =
            TextEdit::new(substitute_variables(&auth.api_key_value.text, env_vars));
        auth.apply_to(&mut headers, &mut query);

        let url = append_query(&url, &query);

        // Determine whether a body is sent, honouring both the HTTP method and the body type.
        let body_sends = match self.body_type {
            BodyType::None => self.method.sends_body(),
            _ => self.body_type.sends_body(),
        };
        let mut body = if body_sends {
            substitute_variables(&self.body.text, env_vars)
        } else {
            String::new()
        };

        // Encode body according to the selected body type.
        if body_sends {
            match self.body_type {
                BodyType::UrlEncoded => {
                    let encoded: Vec<String> = self
                        .params
                        .iter()
                        .filter(|p| !p.name.text.trim().is_empty())
                        .map(|p| {
                            format!(
                                "{}={}",
                                crate::state::http::encode_query_component(&p.name.text),
                                crate::state::http::encode_query_component(&p.value.text)
                            )
                        })
                        .collect();
                    body = encoded.join("&");
                }
                BodyType::MultipartForm => {
                    let boundary = format!(
                        "----APICraftFormBoundary{:x}",
                        SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_nanos())
                            .unwrap_or(0)
                    );
                    let mut parts = Vec::new();
                    for param in &self.params {
                        let name = param.name.text.trim();
                        if name.is_empty() {
                            continue;
                        }
                        parts.push(format!(
                            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{}\r\n",
                            param.value.text
                        ));
                    }
                    if !parts.is_empty() {
                        parts.push(format!("--{boundary}--\r\n"));
                        body = parts.join("");
                    }
                }
                BodyType::Json | BodyType::RawText | BodyType::None => {}
            }
        }

        // Set default content-type when not explicitly provided by the user.
        if body_sends {
            let has_content_type = headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
            if !has_content_type {
                if let Some(ct) = self.body_type.content_type() {
                    let ct = if self.body_type == BodyType::MultipartForm {
                        // Recompute boundary to match the body above.
                        let boundary = format!(
                            "----APICraftFormBoundary{:x}",
                            SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_nanos())
                                .unwrap_or(0)
                        );
                        format!("{ct}; boundary={boundary}")
                    } else {
                        ct.to_owned()
                    };
                    headers.push(("Content-Type".to_owned(), ct));
                } else if self.method.sends_body() {
                    headers.push((
                        "Content-Type".to_owned(),
                        "text/plain; charset=utf-8".to_owned(),
                    ));
                }
            }
        }

        self.in_flight = true;
        self.error = None;
        self.response = None;
        self.response_body = TextEdit::new("");

        self.latest.request((), move |()| {
            execute_http(method, url, headers, body, settings, cancel)
        });
        tx.instant();
    }

    /// Land a completed request. Returns true when state changed, plus an optional history entry.
    pub fn poll_latest(
        &mut self,
        next_history_id: u64,
        tx: &mut Tx,
    ) -> (bool, Option<RequestHistoryEntry>) {
        let Some(result) = self.latest.take() else {
            return (false, None);
        };
        self.in_flight = false;
        let mut history_entry = None;
        match result {
            Ok(response) => {
                if let Some(old) = &self.response
                    && let Some(path) = &old.body_file
                    && old.body_file != response.body_file
                {
                    std::fs::remove_file(path).ok();
                }
                self.response_body = TextEdit::new(response.body.clone());
                self.response = Some(response.clone());
                self.error = None;

                // Run post-response tests if enabled.
                if self.tests_enabled && !self.tests.text.trim().is_empty() {
                    let test_results = run_post_response_script(
                        &self.tests.text,
                        response.status,
                        &response.reason,
                        &response.body,
                        &response.headers,
                    );
                    if let Some(resp) = self.response.as_mut() {
                        resp.test_results = test_results;
                    }
                }

                history_entry = Some(RequestHistoryEntry::new(
                    next_history_id,
                    self.method.label().to_owned(),
                    self.url.text.clone(),
                    response.status,
                    response.reason.clone(),
                    response.duration_ms,
                    response.body.clone(),
                    response.headers.clone(),
                ));
            }
            Err(message) => {
                self.response = None;
                self.response_body = TextEdit::new("");
                self.error = Some(message.clone());
                history_entry = Some(RequestHistoryEntry::new(
                    next_history_id,
                    self.method.label().to_owned(),
                    self.url.text.clone(),
                    0,
                    message,
                    0,
                    String::new(),
                    Vec::new(),
                ));
            }
        }
        tx.instant();
        (true, history_entry)
    }
}
