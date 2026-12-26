//! One editable request and its independent execution state.

use std::path::PathBuf;
use std::time::SystemTime;

use anomaly_rune_ui::PickerState;
use md5::compute;
use regex::Regex;
use rune::{Latest, TextEdit, Tx, Waker};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use ::http::Uri;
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
    Variables,
}

impl RequestTab {
    pub const ALL: [Self; 7] = [
        Self::Headers,
        Self::Body,
        Self::Script,
        Self::Params,
        Self::Auth,
        Self::Tests,
        Self::Variables,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Headers => "tab-headers",
            Self::Body => "tab-body",
            Self::Script => "tab-script",
            Self::Params => "tab-params",
            Self::Auth => "tab-auth",
            Self::Tests => "tab-tests",
            Self::Variables => "tab-variables",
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
            Self::Variables => "Response Variables",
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

/// One editable key/value row, used for headers, environment variables, and body parameters.
#[derive(Clone, Debug)]
pub struct KvRow {
    pub name: TextEdit,
    pub value: TextEdit,
    /// Whether this parameter is a file upload (only relevant for multipart/form-data body params).
    pub is_file: bool,
    /// Path to the file on disk when `is_file` is true.
    pub file_path: Option<PathBuf>,
    /// Filename to send in the multipart part; defaults to the file's actual name.
    pub file_name: Option<String>,
    /// MIME type for the file part; auto-detected from extension when not set.
    pub file_content_type: Option<String>,
}

impl KvRow {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: TextEdit::new(name),
            value: TextEdit::new(value),
            is_file: false,
            file_path: None,
            file_name: None,
            file_content_type: None,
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

/// Source type for extracting a variable from a response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResponseVariableSource {
    #[default]
    /// JSON path expression (e.g. `$.access_token`).
    JsonPath,
    /// Regular expression with a capture group.
    Regex,
    /// Response header name (case-insensitive).
    Header,
}

/// A rule to extract a variable from a response for use in subsequent requests.
#[derive(Clone, Debug)]
pub struct ResponseVariable {
    pub name: TextEdit,
    pub source: ResponseVariableSource,
    pub expression: TextEdit,
}

impl ResponseVariable {
    pub fn new(name: impl Into<String>, source: ResponseVariableSource, expression: impl Into<String>) -> Self {
        Self {
            name: TextEdit::new(name),
            source,
            expression: TextEdit::new(expression),
        }
    }
}

/// Request authentication configuration, mirroring Postman's Auth tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthType {
    #[default]
    None,
    BasicAuth,
    BearerToken,
    ApiKey,
    DigestAuth,
}

impl AuthType {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::BasicAuth,
        Self::BearerToken,
        Self::ApiKey,
        Self::DigestAuth,
    ];

    pub const fn label(&self) -> &'static str {
        match self {
            Self::None => "None",
            Self::BasicAuth => "Basic Auth",
            Self::BearerToken => "Bearer Token",
            Self::ApiKey => "API Key",
            Self::DigestAuth => "Digest Auth",
        }
    }

    pub const fn id(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::BasicAuth => "basic-auth",
            Self::BearerToken => "bearer-token",
            Self::ApiKey => "api-key",
            Self::DigestAuth => "digest-auth",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "basic-auth" => Self::BasicAuth,
            "bearer-token" => Self::BearerToken,
            "api-key" => Self::ApiKey,
            "digest-auth" => Self::DigestAuth,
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
            AuthType::DigestAuth => {
                // Digest sends no header on the initial request; the Authorization header is
                // computed and added after a 401 challenge in `send`.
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
    pub query_params: Vec<HeaderRow>,
    /// Form body key/value pairs (Body KV tab for UrlEncoded / MultipartForm).
    pub params: Vec<HeaderRow>,
    /// Body encoding type.
    pub body_type: BodyType,
    /// Request authentication configuration.
    pub auth: AuthConfig,
    /// Picker state for the auth type selector.
    pub auth_picker: PickerState,
    /// Picker state for the API key location selector.
    pub auth_key_location_picker: PickerState,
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
    /// Test script source (rune-psychoscript with `pm.assert(condition, name)` API).
    pub tests: TextEdit,
    /// Rules to extract variables from the response for use in subsequent requests.
    pub response_variables: Vec<ResponseVariable>,
    /// Picker state for each response variable's source selector (parallel to response_variables).
    pub variable_pickers: Vec<PickerState>,
    /// Variables extracted from previous responses, keyed by name.
    pub extracted_variables: Vec<(String, String)>,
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
            query_params: vec![HeaderRow::new("", "")],
            params: vec![HeaderRow::new("", "")],
            body_type: BodyType::None,
            auth: AuthConfig::default(),
            auth_picker: PickerState::new(),
            auth_key_location_picker: PickerState::new(),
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
                "pm.assert(pm_response_status_code == \"200\", \"Status code is 200\");\n",
            ),
            response_variables: Vec::new(),
            variable_pickers: Vec::new(),
            extracted_variables: Vec::new(),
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

    pub fn add_query_param(&mut self) {
        self.query_params.push(HeaderRow::new("", ""));
    }

    pub fn remove_query_param(&mut self, index: usize) {
        if index < self.query_params.len() {
            self.query_params.remove(index);
        }
        if self.query_params.is_empty() {
            self.query_params.push(HeaderRow::new("", ""));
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
    pub fn send(
        &mut self,
        env_vars: &[(String, String)],
        cookie_header: Option<String>,
        settings: AppSettings,
        tx: &mut Tx,
    ) {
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

        // Combine environment variables with variables extracted from previous responses so
        // that {{token}} etc. from a prior request can be reused in this one.
        let mut all_vars: Vec<(String, String)> = env_vars.to_vec();
        all_vars.extend(self.extracted_variables.clone());

        let mut headers = collect_headers(&self.headers);
        if let Some(cookie_header) = cookie_header {
            if let Some((_, existing)) = headers
                .iter_mut()
                .find(|(name, _)| name.eq_ignore_ascii_case("cookie"))
            {
                if !existing.is_empty() {
                    existing.push_str("; ");
                }
                existing.push_str(&cookie_header);
            } else {
                headers.push(("Cookie".to_owned(), cookie_header));
            }
        }
        let mut query = Vec::<(String, String)>::new();
        self.script_output = TextEdit::new("");

        if self.script_enabled && !self.script.text.trim().is_empty() {
            match run_pre_request_script(&self.script.text, &all_vars) {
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
        for param in &self.query_params {
            let name = param.name.text.trim();
            if name.is_empty() {
                continue;
            }
            let value = param.value.text.trim();
            query.push((name.to_owned(), value.to_owned()));
        }

        for (_, value) in &mut headers {
            *value = substitute_variables(value, &all_vars);
        }
        for (_, value) in &mut query {
            *value = substitute_variables(value, &all_vars);
        }
        let url = substitute_variables(url, &all_vars);

        // Apply authentication (supports variable substitution in auth fields).
        let mut auth = self.auth.clone();
        auth.username =
            TextEdit::new(substitute_variables(&auth.username.text, &all_vars));
        auth.password =
            TextEdit::new(substitute_variables(&auth.password.text, &all_vars));
        auth.token =
            TextEdit::new(substitute_variables(&auth.token.text, &all_vars));
        auth.api_key =
            TextEdit::new(substitute_variables(&auth.api_key.text, &all_vars));
        auth.api_key_value = TextEdit::new(
            substitute_variables(&auth.api_key_value.text, &all_vars),
        );
        auth.apply_to(&mut headers, &mut query);

        let url = append_query(&url, &query);

        // Determine whether a body is sent, honouring both the HTTP method and the body type.
        let body_sends = match self.body_type {
            BodyType::None => self.method.sends_body(),
            _ => self.body_type.sends_body(),
        };
        let mut body = if body_sends {
            substitute_variables(&self.body.text, &all_vars)
        } else {
            String::new()
        };

        // Pre-compute the multipart boundary once so the body and the Content-Type header match.
        let multipart_boundary = if body_sends && matches!(self.body_type, BodyType::MultipartForm)
        {
            Some(format!(
                "----APICraftFormBoundary{:x}",
                SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ))
        } else {
            None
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
                            let name = substitute_variables(&p.name.text, &all_vars);
                            let value = substitute_variables(&p.value.text, &all_vars);
                            format!(
                                "{}={}",
                                crate::state::http::encode_query_component(&name),
                                crate::state::http::encode_query_component(&value)
                            )
                        })
                        .collect();
                    body = encoded.join("&");
                }
                BodyType::MultipartForm => {
                    let boundary = multipart_boundary.as_ref().expect("multipart boundary set");
                    let mut form_params = self.params.clone();
                    for param in &mut form_params {
                        param.name =
                            TextEdit::new(substitute_variables(&param.name.text, &all_vars));
                        param.value =
                            TextEdit::new(substitute_variables(&param.value.text, &all_vars));
                    }
                    body = encode_multipart_form(&form_params, boundary);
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
                        format!("{ct}; boundary={}", multipart_boundary.as_ref().expect("boundary set"))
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

        // Capture auth details before moving into the `Latest` closure (Digest needs them on a
        // possible 401 retry, but `apply_to` intentionally adds no header for the initial request).
        let auth_type = self.auth.auth_type;
        let username = self.auth.username.text.clone();
        let password = self.auth.password.text.clone();

        self.latest.request((), move |()| {
            let mut result = execute_http(
                method.clone(),
                url.clone(),
                headers.clone(),
                body.clone(),
                settings.clone(),
                cancel.clone(),
            );
            // HTTP Digest (RFC 7616): the initial request carries no Authorization header. If the
            // server challenges with 401 + WWW-Authenticate: Digest, compute the response and
            // resend exactly once with the Authorization header.
            if let Ok(ref response) = result
                && response.status == 401
                && auth_type == AuthType::DigestAuth
                && !username.is_empty()
                && !password.is_empty()
                && let Some(digest_header) = build_digest_authorization(
                    &response.headers,
                    &method,
                    &url,
                    &username,
                    &password,
                )
            {
                let mut headers_with_digest = headers.clone();
                headers_with_digest.push(("Authorization".to_owned(), digest_header));
                result = execute_http(
                    method,
                    url,
                    headers_with_digest,
                    body,
                    settings,
                    cancel,
                );
            }
            result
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

                // Extract response variables for subsequent requests (e.g. auth tokens).
                for var in &self.response_variables {
                    if let Some(value) = extract_response_variable(&response, var) {
                        self.extracted_variables
                            .retain(|(name, _)| *name != var.name.text);
                        self.extracted_variables
                            .push((var.name.text.clone(), value));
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

/// Computes an HTTP Digest (RFC 7616) `Authorization` header value from a `401` challenge.
///
/// Supports `qop=auth` (and falls back to a simple MD5 response when `qop` is absent).
/// Only the `MD5` algorithm is implemented; that is the algorithm most servers advertise.
fn build_digest_authorization(
    response_headers: &[(String, String)],
    method: &http::Method,
    url: &str,
    username: &str,
    password: &str,
) -> Option<String> {
    let challenge = response_headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("www-authenticate"))?
        .1
        .trim();
    let rest = challenge.strip_prefix("Digest ")?;

    let mut realm = String::new();
    let mut nonce = String::new();
    let mut qop = String::new();
    let mut opaque = String::new();
    for part in rest.split(',') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=') {
            let key = key.trim();
            let value = value.trim().trim_matches('"');
            match key {
                "realm" => realm = value.to_owned(),
                "nonce" => nonce = value.to_owned(),
                "qop" => qop = value.to_owned(),
                "opaque" => opaque = value.to_owned(),
                _ => {}
            }
        }
    }
    if nonce.is_empty() {
        return None;
    }

    let uri: Uri = url.parse().ok()?;
    let digest_uri = uri
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_else(|| uri.path().to_owned());

    let ha1 = md5_hex(format!("{username}:{realm}:{password}"));
    let ha2 = md5_hex(format!("{}:{}", method.as_str(), digest_uri));

    let nc = "00000001";
    let cnonce = format!(
        "{:x}",
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );

    let response_hash = if qop.eq_ignore_ascii_case("auth") {
        md5_hex(format!("{ha1}:{nonce}:{nc}:{cnonce}:{qop}:{ha2}"))
    } else {
        md5_hex(format!("{ha1}:{nonce}:{nc}:{cnonce}:::{ha2}"))
    };

    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("username=\"{username}\""));
    parts.push(format!("realm=\"{realm}\""));
    parts.push(format!("nonce=\"{nonce}\""));
    parts.push(format!("uri=\"{digest_uri}\""));
    if !qop.is_empty() {
        parts.push(format!("qop=\"{qop}\""));
    }
    parts.push(format!("nc={nc}"));
    parts.push(format!("cnonce=\"{cnonce}\""));
    parts.push(format!("response=\"{response_hash}\""));
    if !opaque.is_empty() {
        parts.push(format!("opaque=\"{opaque}\""));
    }

    Some(format!("Digest {}", parts.join(", ")))
}

fn md5_hex(input: String) -> String {
    let digest = compute(input.as_bytes());
    format!("{:x}", digest)
}

/// Encode multipart/form-data body from `KvRow` parameters.
///
/// File parameters (`is_file`) read their contents from `file_path` and include a `filename`
/// parameter in the `Content-Disposition` header. Text parameters are sent verbatim.
pub fn encode_multipart_form(params: &[KvRow], boundary: &str) -> String {
    let mut parts: Vec<u8> = Vec::new();
    let mut has_parts = false;
    for param in params {
        let name = param.name.text.trim();
        if name.is_empty() {
            continue;
        }
        has_parts = true;
        parts.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        parts.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{}\"",
                name
            )
            .as_bytes(),
        );
        if param.is_file {
            if let Some(path) = &param.file_path {
                let file_name: String = param
                    .file_name
                    .as_deref()
                    .map(|s| s.to_owned())
                    .unwrap_or_else(|| {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                parts.extend_from_slice(
                    format!("; filename=\"{}\"", file_name).as_bytes(),
                );
                if let Some(ct) = &param.file_content_type {
                    parts.extend_from_slice(
                        format!("\r\nContent-Type: {ct}").as_bytes(),
                    );
                }
                parts.extend_from_slice(b"\r\n\r\n");
                match std::fs::read(path) {
                    Ok(data) => {
                        parts.extend_from_slice(&data);
                        parts.extend_from_slice(b"\r\n");
                    }
                    Err(err) => {
                        parts.extend_from_slice(
                            format!(
                                "# ERROR reading file '{}': {}\r\n",
                                path.display(),
                                err
                            )
                            .as_bytes(),
                        );
                    }
                }
            } else {
                // File flag set but no path: send empty part.
                parts.extend_from_slice(b"\r\n\r\n\r\n");
            }
        } else {
            parts.extend_from_slice(b"\r\n\r\n");
            parts.extend_from_slice(param.value.text.as_bytes());
            parts.extend_from_slice(b"\r\n");
        }
    }
    if has_parts {
        parts.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    }
    String::from_utf8_lossy(&parts).into_owned()
}

/// Extract a variable value from a response according to a `ResponseVariable` rule.
///
/// Supported sources:
/// - `JsonPath`: simple `$.a.b` dot-path into a JSON body.
/// - `Regex`: first capture group of a regex applied to the body.
/// - `Header`: value of the named response header (case-insensitive).
pub fn extract_response_variable(
    response: &ResponseView,
    var: &ResponseVariable,
) -> Option<String> {
    match var.source {
        ResponseVariableSource::Header => response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&var.expression.text))
            .map(|(_, value)| value.clone()),
        ResponseVariableSource::Regex => {
            let re = regex::Regex::new(&var.expression.text).ok()?;
            re.captures(&response.body)
                .and_then(|caps| caps.get(1).map(|m| m.as_str().to_owned()))
        }
        ResponseVariableSource::JsonPath => {
            let path = var.expression.text.strip_prefix('$')?;
            let path = path.trim_start_matches('.');
            if path.is_empty() {
                return None;
            }
            let value: serde_json::Value = serde_json::from_str(&response.body).ok()?;
            let mut current = &value;
            for segment in path.split('.') {
                current = current.get(segment)?;
            }
            current.as_str().map(|s| s.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_response_variable_from_header() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: String::new(),
            bytes_received: 0,
            body_file: None,
            headers: vec![("x-auth-token".to_owned(), "abc123".to_owned())],
            duration_ms: 0,
            test_results: vec![],
        };
        let var = ResponseVariable::new("token".to_owned(), ResponseVariableSource::Header, "x-auth-token".to_owned());
        assert_eq!(
            extract_response_variable(&response, &var),
            Some("abc123".to_owned())
        );
    }

    #[test]
    fn extract_response_variable_from_regex() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "token=abc123xyz".to_owned(),
            bytes_received: 15,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
        };
        let var = ResponseVariable::new("token".to_owned(), ResponseVariableSource::Regex, r"token=(\w+)".to_owned());
        assert_eq!(
            extract_response_variable(&response, &var),
            Some("abc123xyz".to_owned())
        );
    }

    #[test]
    fn extract_response_variable_from_jsonpath() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: r#"{"access_token":"abc123","user":{"id":42,"name":"john"}}"#.to_owned(),
            bytes_received: 40,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
        };
        let var = ResponseVariable::new("token".to_owned(), ResponseVariableSource::JsonPath, "$.access_token".to_owned());
        assert_eq!(
            extract_response_variable(&response, &var),
            Some("abc123".to_owned())
        );

        let var2 = ResponseVariable::new("user_name".to_owned(), ResponseVariableSource::JsonPath, "$.user.name".to_owned());
        assert_eq!(
            extract_response_variable(&response, &var2),
            Some("john".to_owned())
        );
    }

    #[test]
    fn extract_response_variable_missing_returns_none() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "{}".to_owned(),
            bytes_received: 2,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
        };
        let var = ResponseVariable::new("token".to_owned(), ResponseVariableSource::Header, "x-missing".to_owned());
        assert_eq!(extract_response_variable(&response, &var), None);

        let var2 = ResponseVariable::new("token".to_owned(), ResponseVariableSource::Regex, r"token=(\w+)".to_owned());
        assert_eq!(extract_response_variable(&response, &var2), None);
    }

    #[test]
    fn encode_multipart_form_sends_text_and_file_parts() {
        use std::path::PathBuf;
        use std::fs::File;
        use std::io::Write as _;

        let dir = std::env::temp_dir().join(format!("apicraft-mp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("upload.txt");
        File::create(&file_path)
            .unwrap()
            .write_all(b"file contents here")
            .unwrap();

        let params = vec![
            KvRow {
                name: TextEdit::new("username"),
                value: TextEdit::new("alice"),
                is_file: false,
                file_path: None,
                file_name: None,
                file_content_type: None,
            },
            KvRow {
                name: TextEdit::new("avatar"),
                value: TextEdit::new(""),
                is_file: true,
                file_path: Some(file_path.clone()),
                file_name: Some("my-avatar.txt".to_owned()),
                file_content_type: Some("text/plain".to_owned()),
            },
        ];

        let boundary = "----APICraftFormBoundary0000";
        let body = encode_multipart_form(&params, boundary);

        assert!(body.contains("Content-Disposition: form-data; name=\"username\""));
        assert!(body.contains("\r\n\r\nalice\r\n"));
        assert!(body.contains("Content-Disposition: form-data; name=\"avatar\""));
        assert!(body.contains("filename=\"my-avatar.txt\""));
        assert!(body.contains("Content-Type: text/plain"));
        assert!(body.contains("file contents here"));
        assert!(body.ends_with(format!("--{boundary}--\r\n").as_str()));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn encode_multipart_form_skips_empty_names() {
        let params = vec![
            KvRow {
                name: TextEdit::new(""),
                value: TextEdit::new("ignored"),
                is_file: false,
                file_path: None,
                file_name: None,
                file_content_type: None,
            },
            KvRow {
                name: TextEdit::new("real"),
                value: TextEdit::new("value"),
                is_file: false,
                file_path: None,
                file_name: None,
                file_content_type: None,
            },
        ];

        let body = encode_multipart_form(&params, "boundary");
        assert!(!body.contains("ignored"));
        assert!(body.contains("name=\"real\""));
        assert!(body.contains("value"));
    }
}
