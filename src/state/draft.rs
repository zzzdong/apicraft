//! One editable request and its independent execution state.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anomaly_rune_ui::PickerState;
use md5::compute;
use rune::{Latest, TextEdit, Tx, Waker};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::state::http::{
    HttpOutcome, ScriptRequestInfo, ScriptResponseInfo, execute_http, run_post_response_script_with,
};
use crate::state::variables::{RequestInheritance, set_pair};
use crate::state::{
    AppSettings, AuthSpec, CompiledRequest, KvPair, MethodChoice, OAuthGrant, ProxyMode,
    RequestSettings, RequestSpec, ResponseVariableSpec, VariableMutation, VariableScope,
    VariableScopes,
};
use ::http::Uri;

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
    Description,
    Settings,
}

impl RequestTab {
    pub const ALL: [Self; 9] = [
        Self::Headers,
        Self::Body,
        Self::Script,
        Self::Params,
        Self::Auth,
        Self::Tests,
        Self::Variables,
        Self::Description,
        Self::Settings,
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
            Self::Description => "tab-description",
            Self::Settings => "tab-settings",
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
            Self::Description => "Description",
            Self::Settings => "Settings",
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
    /// Raw `application/xml` body.
    Xml,
    /// Raw `text/html` body.
    Html,
    /// Raw `application/javascript` body.
    JavaScript,
    /// Plain text, `text/plain; charset=utf-8`.
    RawText,
    /// GraphQL request: body is the query and variables are JSON text.
    Graphql,
    /// Raw binary contents of a local file.
    Binary,
}

impl BodyType {
    pub const ALL: [Self; 10] = [
        Self::None,
        Self::UrlEncoded,
        Self::MultipartForm,
        Self::Json,
        Self::Xml,
        Self::Html,
        Self::JavaScript,
        Self::RawText,
        Self::Graphql,
        Self::Binary,
    ];

    #[allow(dead_code)]
    pub const fn key(self) -> &'static str {
        match self {
            Self::None => "body-type-none",
            Self::UrlEncoded => "body-type-urlencoded",
            Self::MultipartForm => "body-type-form-data",
            Self::Json => "body-type-json",
            Self::Xml => "body-type-xml",
            Self::Html => "body-type-html",
            Self::JavaScript => "body-type-javascript",
            Self::RawText => "body-type-text",
            Self::Graphql => "body-type-graphql",
            Self::Binary => "body-type-binary",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::UrlEncoded => "application/x-www-form-urlencoded",
            Self::MultipartForm => "multipart/form-data",
            Self::Json => "application/json",
            Self::Xml => "application/xml",
            Self::Html => "text/html",
            Self::JavaScript => "application/javascript",
            Self::RawText => "text/plain",
            Self::Graphql => "GraphQL",
            Self::Binary => "Binary file",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::UrlEncoded => "urlencoded",
            Self::MultipartForm => "form-data",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Html => "html",
            Self::JavaScript => "javascript",
            Self::RawText => "text",
            Self::Graphql => "graphql",
            Self::Binary => "binary",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "urlencoded" => Self::UrlEncoded,
            "form-data" => Self::MultipartForm,
            "json" => Self::Json,
            "xml" => Self::Xml,
            "html" => Self::Html,
            "javascript" => Self::JavaScript,
            "text" => Self::RawText,
            "graphql" => Self::Graphql,
            "binary" => Self::Binary,
            _ => Self::None,
        }
    }

    /// Whether this body type carries a request body.
    pub const fn sends_body(self) -> bool {
        matches!(
            self,
            Self::UrlEncoded
                | Self::MultipartForm
                | Self::Json
                | Self::Xml
                | Self::Html
                | Self::JavaScript
                | Self::RawText
                | Self::Graphql
                | Self::Binary
        )
    }

    /// Default content-type for this body type (multipart boundary appended later).
    pub const fn content_type(self) -> Option<&'static str> {
        match self {
            Self::UrlEncoded => Some("application/x-www-form-urlencoded"),
            Self::MultipartForm => Some("multipart/form-data"),
            Self::Json => Some("application/json"),
            Self::Xml => Some("application/xml"),
            Self::Html => Some("text/html; charset=utf-8"),
            Self::JavaScript => Some("application/javascript"),
            Self::RawText => Some("text/plain; charset=utf-8"),
            Self::Graphql => Some("application/json"),
            Self::Binary => None,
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
    /// Marks variable rows whose values are masked in UI (secrets).
    pub is_secret: bool,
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
            is_secret: false,
        }
    }

    pub fn to_pair(&self) -> KvPair {
        KvPair::from(self)
    }
}

pub type HeaderRow = KvRow;
pub type EnvVarRow = KvRow;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseView {
    pub status: u16,
    pub reason: String,
    /// Full body for in-memory responses, or the first 64 KiB preview when streamed to a file.
    pub body: String,
    pub bytes_received: u64,
    /// Set when the body exceeded the in-memory threshold and was streamed to a temp file.
    pub body_file: Option<PathBuf>,
    /// Raw body bytes for binary/image previews (full when in memory, 64 KiB preview when streamed).
    #[serde(default)]
    pub raw_body: Vec<u8>,
    /// Response headers as received from the server.
    pub headers: Vec<(String, String)>,
    /// Request duration in milliseconds.
    pub duration_ms: u64,
    /// Test assertion results (if test script is enabled).
    pub test_results: Vec<TestResult>,
    /// Final URL after redirects, used to scope cookies to the responding origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_url: Option<String>,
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
    /// Unix seconds timestamp when the request was sent.
    pub timestamp: String,
    pub response_body: String,
    pub response_headers: Vec<(String, String)>,
    /// Request definition captured at send time so replay restores the request, not the response.
    #[serde(default)]
    pub request: Option<HistoryRequest>,
}

/// Editable request fields captured at send time for history replay.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HistoryRequest {
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default, deserialize_with = "deserialize_kv_pairs")]
    pub headers: Vec<KvPair>,
    #[serde(default, deserialize_with = "deserialize_kv_pairs")]
    pub query_params: Vec<KvPair>,
    #[serde(default)]
    pub body_type: BodyType,
    #[serde(default)]
    pub body: String,
    #[serde(default, deserialize_with = "deserialize_kv_pairs")]
    pub params: Vec<KvPair>,
    #[serde(default)]
    pub auth: Option<AuthSpec>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub tests_enabled: Option<bool>,
    #[serde(default)]
    pub tests: Option<String>,
    #[serde(default)]
    pub response_variables: Option<Vec<ResponseVariableSpec>>,
}

/// Accepts both legacy `(name, value)` pair arrays and full `KvPair` objects in saved history.
fn deserialize_kv_pairs<'de, D>(deserializer: D) -> Result<Vec<KvPair>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let values = Vec::<serde_json::Value>::deserialize(deserializer)?;
    values
        .into_iter()
        .map(|value| {
            if let Some((name, val)) = value.as_array().and_then(|items| {
                if items.len() >= 2 {
                    Some((items[0].as_str()?, items[1].as_str()?))
                } else {
                    None
                }
            }) {
                Ok(KvPair::new(name, val))
            } else {
                serde_json::from_value(value).map_err(serde::de::Error::custom)
            }
        })
        .collect()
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
            request: None,
        }
    }
}

/// A saved response example associated with a request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedExample {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: u16,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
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
    pub fn new(
        name: impl Into<String>,
        source: ResponseVariableSource,
        expression: impl Into<String>,
    ) -> Self {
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
    OAuth2,
    AwsSigV4,
}

impl AuthType {
    pub const ALL: [Self; 7] = [
        Self::None,
        Self::BasicAuth,
        Self::BearerToken,
        Self::ApiKey,
        Self::DigestAuth,
        Self::OAuth2,
        Self::AwsSigV4,
    ];

    pub const fn label(&self) -> &'static str {
        match self {
            Self::None => "None",
            Self::BasicAuth => "Basic Auth",
            Self::BearerToken => "Bearer Token",
            Self::ApiKey => "API Key",
            Self::DigestAuth => "Digest Auth",
            Self::OAuth2 => "OAuth 2.0",
            Self::AwsSigV4 => "AWS Signature v4",
        }
    }

    pub const fn id(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::BasicAuth => "basic-auth",
            Self::BearerToken => "bearer-token",
            Self::ApiKey => "api-key",
            Self::DigestAuth => "digest-auth",
            Self::OAuth2 => "oauth2",
            Self::AwsSigV4 => "aws-sigv4",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "basic-auth" => Self::BasicAuth,
            "bearer-token" => Self::BearerToken,
            "api-key" => Self::ApiKey,
            "digest-auth" => Self::DigestAuth,
            "oauth2" => Self::OAuth2,
            "aws-sigv4" => Self::AwsSigV4,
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
    // AWS SigV4
    pub aws_access_key: TextEdit,
    pub aws_secret_key: TextEdit,
    pub aws_session_token: TextEdit,
    pub aws_region: TextEdit,
    pub aws_service: TextEdit,
    // OAuth 2.0
    pub oauth_grant: OAuthGrant,
    pub oauth_auth_url: TextEdit,
    pub oauth_token_url: TextEdit,
    pub oauth_client_id: TextEdit,
    pub oauth_client_secret: TextEdit,
    pub oauth_scope: TextEdit,
    pub oauth_redirect_uri: TextEdit,
    pub oauth_access_token: TextEdit,
    pub oauth_refresh_token: TextEdit,
    pub oauth_expires_at: u64,
    pub oauth_code_verifier: String,
    /// Transient input for pasting the authorization code before exchanging it.
    pub oauth_authorization_code: TextEdit,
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
            aws_access_key: TextEdit::new(""),
            aws_secret_key: TextEdit::new(""),
            aws_session_token: TextEdit::new(""),
            aws_region: TextEdit::new("us-east-1"),
            aws_service: TextEdit::new("execute-api"),
            oauth_grant: OAuthGrant::ClientCredentials,
            oauth_auth_url: TextEdit::new(""),
            oauth_token_url: TextEdit::new(""),
            oauth_client_id: TextEdit::new(""),
            oauth_client_secret: TextEdit::new(""),
            oauth_scope: TextEdit::new(""),
            oauth_redirect_uri: TextEdit::new(""),
            oauth_access_token: TextEdit::new(""),
            oauth_refresh_token: TextEdit::new(""),
            oauth_expires_at: 0,
            oauth_code_verifier: String::new(),
            oauth_authorization_code: TextEdit::new(""),
        }
    }
}

impl AuthConfig {
    pub fn from_spec(spec: &AuthSpec) -> Self {
        Self {
            auth_type: spec.auth_type,
            username: TextEdit::new(spec.username.as_str()),
            password: TextEdit::new(spec.password.as_str()),
            token: TextEdit::new(spec.token.as_str()),
            api_key: TextEdit::new(spec.api_key.as_str()),
            api_key_value: TextEdit::new(spec.api_key_value.as_str()),
            api_key_location: spec.api_key_location,
            aws_access_key: TextEdit::new(spec.aws_access_key.as_str()),
            aws_secret_key: TextEdit::new(spec.aws_secret_key.as_str()),
            aws_session_token: TextEdit::new(spec.aws_session_token.as_str()),
            aws_region: TextEdit::new(spec.aws_region.as_str()),
            aws_service: TextEdit::new(spec.aws_service.as_str()),
            oauth_grant: spec.oauth_grant,
            oauth_auth_url: TextEdit::new(spec.oauth_auth_url.as_str()),
            oauth_token_url: TextEdit::new(spec.oauth_token_url.as_str()),
            oauth_client_id: TextEdit::new(spec.oauth_client_id.as_str()),
            oauth_client_secret: TextEdit::new(spec.oauth_client_secret.as_str()),
            oauth_scope: TextEdit::new(spec.oauth_scope.as_str()),
            oauth_redirect_uri: TextEdit::new(spec.oauth_redirect_uri.as_str()),
            oauth_access_token: TextEdit::new(spec.oauth_access_token.as_str()),
            oauth_refresh_token: TextEdit::new(spec.oauth_refresh_token.as_str()),
            oauth_expires_at: spec.oauth_expires_at,
            oauth_code_verifier: spec.oauth_code_verifier.clone(),
            oauth_authorization_code: TextEdit::new(""),
        }
    }

    pub fn to_spec(&self) -> AuthSpec {
        AuthSpec {
            auth_type: self.auth_type,
            username: self.username.text.clone(),
            password: self.password.text.clone(),
            token: self.token.text.clone(),
            api_key: self.api_key.text.clone(),
            api_key_value: self.api_key_value.text.clone(),
            api_key_location: self.api_key_location,
            aws_access_key: self.aws_access_key.text.clone(),
            aws_secret_key: self.aws_secret_key.text.clone(),
            aws_session_token: self.aws_session_token.text.clone(),
            aws_region: self.aws_region.text.clone(),
            aws_service: self.aws_service.text.clone(),
            oauth_grant: self.oauth_grant,
            oauth_auth_url: self.oauth_auth_url.text.clone(),
            oauth_token_url: self.oauth_token_url.text.clone(),
            oauth_client_id: self.oauth_client_id.text.clone(),
            oauth_client_secret: self.oauth_client_secret.text.clone(),
            oauth_scope: self.oauth_scope.text.clone(),
            oauth_redirect_uri: self.oauth_redirect_uri.text.clone(),
            oauth_access_token: self.oauth_access_token.text.clone(),
            oauth_refresh_token: self.oauth_refresh_token.text.clone(),
            oauth_expires_at: self.oauth_expires_at,
            oauth_code_verifier: self.oauth_code_verifier.clone(),
        }
    }
}

/// Editable per-request settings overrides. Empty text fields mean "inherit app setting".
#[derive(Clone, Debug)]
pub struct RequestSettingsDraft {
    pub timeout: TextEdit,
    pub max_response: TextEdit,
    pub retries: TextEdit,
    pub proxy_url: TextEdit,
    pub no_proxy: TextEdit,
    pub follow_redirects: Option<bool>,
    pub ignore_ssl_errors: Option<bool>,
    pub proxy_mode: Option<ProxyMode>,
    pub follow_picker: PickerState,
    pub ssl_picker: PickerState,
    pub proxy_picker: PickerState,
}

impl Default for RequestSettingsDraft {
    fn default() -> Self {
        Self {
            timeout: TextEdit::new(""),
            max_response: TextEdit::new(""),
            retries: TextEdit::new("0"),
            proxy_url: TextEdit::new(""),
            no_proxy: TextEdit::new(""),
            follow_redirects: None,
            ignore_ssl_errors: None,
            proxy_mode: None,
            follow_picker: PickerState::new(),
            ssl_picker: PickerState::new(),
            proxy_picker: PickerState::new(),
        }
    }
}

impl RequestSettingsDraft {
    pub fn from_settings(settings: &RequestSettings) -> Self {
        Self {
            timeout: TextEdit::new(
                settings
                    .timeout_secs
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
            ),
            max_response: TextEdit::new(
                settings
                    .max_response_mb
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
            ),
            retries: TextEdit::new(settings.retries.to_string()),
            proxy_url: TextEdit::new(settings.proxy_url.clone().unwrap_or_default()),
            no_proxy: TextEdit::new(settings.no_proxy.clone().unwrap_or_default()),
            follow_redirects: settings.follow_redirects,
            ignore_ssl_errors: settings.ignore_ssl_errors,
            proxy_mode: settings.proxy_mode,
            follow_picker: PickerState::new(),
            ssl_picker: PickerState::new(),
            proxy_picker: PickerState::new(),
        }
    }

    fn parse_optional_u64(text: &str) -> Option<u64> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            trimmed.parse::<u64>().ok().filter(|value| *value > 0)
        }
    }

    pub fn to_settings(&self) -> RequestSettings {
        let optional_text = |text: &str| {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        };
        RequestSettings {
            timeout_secs: Self::parse_optional_u64(&self.timeout.text),
            follow_redirects: self.follow_redirects,
            ignore_ssl_errors: self.ignore_ssl_errors,
            proxy_mode: self.proxy_mode,
            proxy_url: optional_text(&self.proxy_url.text),
            no_proxy: optional_text(&self.no_proxy.text),
            max_response_mb: Self::parse_optional_u64(&self.max_response.text),
            retries: self.retries.text.trim().parse::<u32>().unwrap_or(0),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptEffects {
    pub headers: Vec<(String, String)>,
    pub query: Vec<(String, String)>,
    pub logs: Vec<String>,
    pub variable_writes: Vec<crate::state::VariableMutation>,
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
        for write in &self.variable_writes {
            match &write.value {
                Some(value) => lines.push(format!(
                    "set {}[{}] = {value}",
                    write.scope.label(),
                    write.name
                )),
                None => lines.push(format!("unset {}[{}]", write.scope.label(), write.name)),
            }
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
    /// True when no `Domain` attribute was set, restricting the cookie to the exact host.
    #[serde(default)]
    pub host_only: bool,
}

impl Cookie {
    /// Parses a `Set-Cookie` header value in the context of the responding URL.
    pub fn parse(header: &str, url: &str) -> Option<Self> {
        let (pair, attrs) = header.split_once(';').unwrap_or((header, ""));
        let (name, value) = pair.split_once('=')?;
        let name = name.trim().to_owned();
        if name.is_empty() {
            return None;
        }
        let uri: Uri = url.parse().ok()?;
        let secure_origin = uri.scheme() == Some(&::http::uri::Scheme::HTTPS);
        let host = uri.host()?.to_ascii_lowercase();
        let request_path = uri.path();
        let mut domain = host.clone();
        let mut host_only = true;
        let mut path = default_cookie_path(request_path);
        let mut max_age = None;
        let mut secure = false;
        let mut http_only = false;

        for attr in attrs.split(';') {
            let attr = attr.trim();
            if attr.is_empty() {
                continue;
            }
            let (key, val) = match attr.split_once('=') {
                Some((k, v)) => (k.trim(), Some(v.trim())),
                None => (attr, None),
            };
            match key.to_ascii_lowercase().as_str() {
                "domain" => {
                    if let Some(value) = val {
                        let candidate = value.strip_prefix('.').unwrap_or(value);
                        let candidate = candidate.to_ascii_lowercase();
                        if !candidate.is_empty()
                            && (host == candidate || host.ends_with(&format!(".{candidate}")))
                        {
                            domain = candidate;
                            host_only = false;
                        }
                    }
                }
                "path" => {
                    if let Some(value) = val
                        && value.starts_with('/')
                    {
                        path = value.to_owned();
                    }
                }
                "max-age" => {
                    if let Some(value) = val
                        && let Ok(seconds) = value.parse::<i64>()
                    {
                        max_age = Some(seconds.max(0) as u64);
                    }
                }
                "expires" => {
                    if let Some(value) = val
                        && max_age.is_none()
                        && let Some(expires) = parse_http_date(value)
                    {
                        let now = now_secs();
                        max_age = Some(expires.saturating_sub(now));
                    }
                }
                "secure" => secure = true,
                "httponly" => http_only = true,
                _ => {}
            }
        }

        // RFC 6265 §5.3 step 10: ignore Secure cookies received over an insecure origin.
        if secure && !secure_origin {
            return None;
        }

        Some(Self {
            name,
            value: value.trim().to_owned(),
            domain,
            path,
            max_age,
            created_at: now_secs(),
            http_only,
            secure,
            host_only,
        })
    }

    /// Whether the cookie is still valid (not expired).
    pub fn is_expired(&self) -> bool {
        if let Some(max_age) = self.max_age {
            now_secs() >= self.created_at.saturating_add(max_age)
        } else {
            false
        }
    }

    /// Seconds until this cookie expires, when it has an explicit lifetime.
    pub fn remaining_secs(&self) -> Option<u64> {
        self.max_age.map(|max_age| {
            self.created_at
                .saturating_add(max_age)
                .saturating_sub(now_secs())
        })
    }

    /// Whether the cookie matches the given domain (RFC 6265 §5.1.3).
    pub fn matches_domain(&self, domain: &str) -> bool {
        let d = domain.to_ascii_lowercase();
        let c = self.domain.to_ascii_lowercase();
        if self.host_only {
            d == c
        } else {
            d == c || d.ends_with(&format!(".{c}"))
        }
    }

    /// Whether the cookie matches the given path (RFC 6265 §5.1.4).
    pub fn matches_path(&self, path: &str) -> bool {
        self.path == "/"
            || path == self.path
            || (path.starts_with(&self.path)
                && (self.path.ends_with('/')
                    || path.as_bytes().get(self.path.len()) == Some(&b'/')))
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Default cookie path per RFC 6265 §5.1.4: the directory of the request path.
fn default_cookie_path(request_path: &str) -> String {
    match request_path.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(idx) => request_path[..idx].to_owned(),
    }
}

/// Parses IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`) into Unix seconds.
fn parse_http_date(value: &str) -> Option<u64> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    // day-name, day, month, year, hour:min:sec, GMT
    if parts.len() != 6 || !parts[5].eq_ignore_ascii_case("gmt") {
        return None;
    }
    let day: u64 = parts[1].parse().ok()?;
    let month = match parts[2].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let time: Vec<u64> = parts[4]
        .split(':')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    if time.len() != 3 {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    let secs = days * 86400 + (time[0] * 3600 + time[1] * 60 + time[2]) as i64;
    u64::try_from(secs).ok()
}

/// Howard Hinnant's civil-date-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i64, month: u64, day: u64) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - (month <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = if month <= 2 { month + 9 } else { month - 3 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe as i64 - 719468)
}

/// Cookie jar storing cookies per domain, shared across all requests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieJar {
    pub cookies: Vec<Cookie>,
}

impl CookieJar {
    /// Get all cookies that should be sent with a request to the given domain/path.
    pub fn get_cookies(&self, domain: &str, path: &str, secure: bool) -> Vec<&Cookie> {
        self.cookies
            .iter()
            .filter(|c| {
                !c.is_expired()
                    && c.matches_domain(domain)
                    && c.matches_path(path)
                    && (!c.secure || secure)
            })
            .collect()
    }

    /// Add or update a cookie from a Set-Cookie header.
    pub fn set_cookie(&mut self, cookie: Cookie) {
        // Remove matching identity entries and purge expired cookies while we are at it.
        self.cookies.retain(|c| {
            !c.is_expired()
                && !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
        });
        if !cookie.is_expired() {
            self.cookies.push(cookie);
        }
    }

    /// Build a Cookie header value for the given domain/path.
    pub fn cookie_header(&self, domain: &str, path: &str, secure: bool) -> Option<String> {
        let cookies = self.get_cookies(domain, path, secure);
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

pub fn rows_to_bulk_headers(rows: &[HeaderRow]) -> String {
    rows.iter()
        .filter(|row| !row.name.text.trim().is_empty())
        .map(|row| format!("{}: {}", row.name.text.trim(), row.value.text))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn rows_to_bulk_params(rows: &[HeaderRow]) -> String {
    rows.iter()
        .filter(|row| !row.name.text.trim().is_empty())
        .map(|row| format!("{}={}", row.name.text.trim(), row.value.text))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_bulk_headers(text: &str) -> Vec<HeaderRow> {
    let mut rows: Vec<HeaderRow> = text
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (name, value) = line.split_once(':')?;
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            Some(HeaderRow::new(name, value.trim()))
        })
        .collect();
    if rows.is_empty() {
        rows.push(HeaderRow::new("", ""));
    }
    rows
}

pub fn parse_bulk_params(text: &str) -> Vec<HeaderRow> {
    let mut rows: Vec<HeaderRow> = text
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            if let Some((name, value)) = line.split_once('=') {
                Some(HeaderRow::new(name.trim(), value))
            } else if let Some((name, value)) = line.split_once(':') {
                Some(HeaderRow::new(name.trim(), value.trim()))
            } else {
                Some(HeaderRow::new(line, ""))
            }
        })
        .collect();
    if rows.is_empty() {
        rows.push(HeaderRow::new("", ""));
    }
    rows
}

pub(crate) fn ui_rows(pairs: Vec<KvPair>) -> Vec<HeaderRow> {
    let mut rows: Vec<HeaderRow> = pairs.into_iter().map(HeaderRow::from).collect();
    if rows.is_empty() {
        rows.push(HeaderRow::new("", ""));
    }
    rows
}

/// Result of landing one completed request in [`RequestDraft::poll_latest`].
#[derive(Clone, Debug, Default)]
pub struct PollOutcome {
    pub changed: bool,
    pub history: Option<RequestHistoryEntry>,
    /// `(url, Set-Cookie value)` pairs observed while the request ran (including redirects).
    pub cookies: Vec<(String, String)>,
    /// Variable writes produced by post-response scripts.
    pub variable_mutations: Vec<VariableMutation>,
}

/// Upper bound on bytes read from a streamed body file for tests and variable extraction.
pub const MAX_PROCESSING_BODY_BYTES: usize = 16 * 1024 * 1024;

impl ResponseView {
    /// Raw response bytes for previews (hex/image), reading the streamed file when present.
    pub fn display_bytes(&self, limit: usize) -> Vec<u8> {
        if let Some(path) = &self.body_file
            && let Ok(file) = std::fs::File::open(path)
        {
            use std::io::Read as _;
            let mut buf = Vec::new();
            let mut limited = file.take(limit as u64);
            if limited.read_to_end(&mut buf).is_ok() {
                return buf;
            }
        }
        if !self.raw_body.is_empty() {
            self.raw_body.iter().copied().take(limit).collect()
        } else {
            self.body.as_bytes().iter().copied().take(limit).collect()
        }
    }

    /// Body visible to test scripts and response variable extraction.
    ///
    /// Streamed responses keep only a 64 KiB preview in `body`, so read the full body from
    /// `body_file` (bounded by [`MAX_PROCESSING_BODY_BYTES`]) when present.
    pub fn body_for_processing(&self) -> String {
        if let Some(path) = &self.body_file
            && let Ok(mut file) = std::fs::File::open(path)
        {
            use std::io::Read as _;
            let mut buf = Vec::new();
            if file
                .by_ref()
                .take(MAX_PROCESSING_BODY_BYTES as u64)
                .read_to_end(&mut buf)
                .is_ok()
            {
                return String::from_utf8_lossy(&buf).into_owned();
            }
        }
        self.body.clone()
    }
}

pub const DEFAULT_SCRIPT: &str =
    "setHeader(\"X-Client\", \"apicraft\");\nsetQuery(\"source\", \"rune\");";
pub const DEFAULT_TESTS: &str =
    "pm.assert(pm_response_status_code == \"200\", \"Status code is 200\");\n";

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
    /// Inherit folder/collection auth when this request's auth type is None.
    pub auth_inherit: bool,
    /// Picker state for the auth type selector.
    pub auth_picker: PickerState,
    /// Picker state for the API key location selector.
    pub auth_key_location_picker: PickerState,
    /// Picker state for the OAuth2 grant selector.
    pub oauth_grant_picker: PickerState,
    /// Last OAuth2 action status/error message shown in the Auth panel.
    pub auth_message: Option<String>,
    /// Picker state for the body type selector.
    pub body_picker: PickerState,
    pub body: TextEdit,
    /// Overrides the default Content-Type for raw body types.
    pub raw_content_type: TextEdit,
    pub binary_file_path: Option<PathBuf>,
    pub binary_content_type: TextEdit,
    pub graphql_variables: TextEdit,
    /// Per-request overrides of network settings.
    pub request_settings: RequestSettingsDraft,
    /// Human-readable request description.
    pub description: TextEdit,
    /// Request tags for organization and filtering.
    pub tags: Vec<TextEdit>,
    pub script_enabled: bool,
    pub script: TextEdit,
    pub script_output: TextEdit,
    /// Whether to run the post-response test script.
    pub tests_enabled: bool,
    /// Test script source (rune-psychoscript with `pm.assert(condition, name)` API).
    pub tests: TextEdit,
    /// Saved response examples associated with this request.
    pub saved_examples: Vec<SavedExample>,
    /// Rules to extract variables from the response for use in subsequent requests.
    pub response_variables: Vec<ResponseVariable>,
    /// Picker state for each response variable's source selector (parallel to response_variables).
    pub variable_pickers: Vec<PickerState>,
    /// Variables extracted from previous responses, keyed by name.
    pub extracted_variables: Vec<(String, String)>,
    pub response: Option<ResponseView>,
    /// Previous response kept for the Compare tab.
    pub previous_response: Option<ResponseView>,
    pub response_body: TextEdit,
    pub error: Option<String>,
    pub in_flight: bool,
    pub latest: Latest<Result<HttpOutcome, String>>,
    pub cancel: CancellationToken,
    /// Request snapshot captured when the in-flight request was sent, used for history entries.
    pub pending_request: Option<HistoryRequest>,
    /// Variable scopes captured after pre-request scripts, reused by post-response scripts.
    pub pending_scopes: Option<VariableScopes>,
    /// Inherited (collection/folder) post-response scripts for the in-flight request.
    pub pending_test_scripts: Vec<(String, String)>,
    /// Request metadata exposed to post-response scripts.
    pub pending_script_request: ScriptRequestInfo,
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
            auth_inherit: true,
            auth_picker: PickerState::new(),
            auth_key_location_picker: PickerState::new(),
            oauth_grant_picker: PickerState::new(),
            auth_message: None,
            body_picker: PickerState::new(),
            body: TextEdit::new(""),
            raw_content_type: TextEdit::new(""),
            binary_file_path: None,
            binary_content_type: TextEdit::new(""),
            graphql_variables: TextEdit::new("{}"),
            request_settings: RequestSettingsDraft::default(),
            description: TextEdit::new(""),
            tags: Vec::new(),
            script_enabled: false,
            script: TextEdit::new(DEFAULT_SCRIPT),
            script_output: TextEdit::new(""),
            tests_enabled: false,
            tests: TextEdit::new(DEFAULT_TESTS),
            saved_examples: Vec::new(),
            response_variables: Vec::new(),
            variable_pickers: Vec::new(),
            extracted_variables: Vec::new(),
            response: None,
            previous_response: None,
            response_body: TextEdit::new(""),
            error: None,
            in_flight: false,
            latest,
            cancel: CancellationToken::new(),
            pending_request: None,
            pending_scopes: None,
            pending_test_scripts: Vec::new(),
            pending_script_request: ScriptRequestInfo::default(),
        }
    }

    /// Converts the editable request into the UI-independent canonical model.
    pub fn to_spec(&self) -> RequestSpec {
        RequestSpec {
            name: self.name.clone(),
            method: self.method,
            url: self.url.text.clone(),
            active_tab: self.active_tab,
            headers: self.headers.iter().map(KvRow::to_pair).collect(),
            query_params: self.query_params.iter().map(KvRow::to_pair).collect(),
            params: self.params.iter().map(KvRow::to_pair).collect(),
            body_type: self.body_type,
            body: self.body.text.clone(),
            raw_content_type: self.raw_content_type.text.clone(),
            binary_file_path: self.binary_file_path.clone(),
            binary_content_type: self.binary_content_type.text.clone(),
            graphql_variables: self.graphql_variables.text.clone(),
            description: self.description.text.clone(),
            tags: self
                .tags
                .iter()
                .map(|tag| tag.text.trim().to_owned())
                .filter(|tag| !tag.is_empty())
                .collect(),
            auth: self.auth.to_spec(),
            auth_inherit: self.auth_inherit,
            request_settings: self.request_settings.to_settings(),
            script_enabled: self.script_enabled,
            script: self.script.text.clone(),
            tests_enabled: self.tests_enabled,
            tests: self.tests.text.clone(),
            examples: self.saved_examples.clone(),
            response_variables: self
                .response_variables
                .iter()
                .map(|v| ResponseVariableSpec {
                    name: v.name.text.clone(),
                    source: v.source,
                    expression: v.expression.text.clone(),
                })
                .collect(),
        }
    }

    /// Loads a canonical spec into the editable widgets and resets transient execution state.
    pub fn apply_spec(&mut self, spec: RequestSpec, waker: Option<Waker>) {
        self.name = spec.name;
        self.method = spec.method;
        self.url = TextEdit::new(spec.url);
        self.active_tab = spec.active_tab;
        self.headers = ui_rows(spec.headers);
        self.query_params = ui_rows(spec.query_params);
        self.params = ui_rows(spec.params);
        self.body_type = spec.body_type;
        self.body = TextEdit::new(spec.body);
        self.raw_content_type = TextEdit::new(spec.raw_content_type);
        self.binary_file_path = spec.binary_file_path;
        self.binary_content_type = TextEdit::new(spec.binary_content_type);
        self.graphql_variables = TextEdit::new(spec.graphql_variables);
        self.description = TextEdit::new(spec.description);
        self.tags = spec.tags.into_iter().map(TextEdit::new).collect();
        self.auth = AuthConfig::from_spec(&spec.auth);
        self.auth_inherit = spec.auth_inherit;
        self.auth_message = None;
        self.request_settings = RequestSettingsDraft::from_settings(&spec.request_settings);
        self.script_enabled = spec.script_enabled;
        self.script = TextEdit::new(spec.script);
        self.tests_enabled = spec.tests_enabled;
        self.tests = TextEdit::new(spec.tests);
        self.saved_examples = spec.examples;
        self.response_variables = spec
            .response_variables
            .into_iter()
            .map(|v| ResponseVariable::new(v.name, v.source, v.expression))
            .collect();
        self.variable_pickers = (0..self.response_variables.len())
            .map(|_| PickerState::new())
            .collect();
        self.extracted_variables.clear();
        self.clear_response();
        self.error = None;
        self.in_flight = false;
        self.pending_request = None;
        self.pending_scopes = None;
        self.pending_test_scripts.clear();
        self.pending_script_request = ScriptRequestInfo::default();
        self.cancel.cancel();
        self.cancel = CancellationToken::new();
        self.latest = match waker {
            Some(waker) => Latest::new(waker),
            None => Latest::default(),
        };
    }

    fn remove_response_file(response: &Option<ResponseView>) {
        if let Some(path) = response
            .as_ref()
            .and_then(|response| response.body_file.as_ref())
        {
            std::fs::remove_file(path).ok();
        }
    }

    /// Removes the current response while keeping the previous one for comparison.
    pub(crate) fn clear_current_response(&mut self) {
        Self::remove_response_file(&self.response);
        self.response = None;
        self.response_body = TextEdit::new("");
    }

    /// Clears displayed responses (current and previous) and removes streamed temporary files.
    pub(crate) fn clear_response(&mut self) {
        Self::remove_response_file(&self.response);
        Self::remove_response_file(&self.previous_response);
        self.response = None;
        self.previous_response = None;
        self.response_body = TextEdit::new("");
    }

    /// Moves the current response into the previous slot before sending a new request.
    fn archive_current_response(&mut self) {
        Self::remove_response_file(&self.previous_response);
        self.previous_response = self.response.take();
        self.response_body = TextEdit::new("");
    }

    /// Creates an independent copy with fresh runtime state and the given waker.
    pub fn cloned_with_waker(&self, waker: Option<Waker>) -> Self {
        let mut copy = Self::new(self.name.clone(), waker.clone());
        copy.apply_spec(self.to_spec(), waker);
        copy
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

    /// Moves inline query parameters from the URL into the Params table, returning how many
    /// parameters were imported. Existing named rows are kept; blank rows are reused.
    pub fn import_query_params_from_url(&mut self) -> usize {
        let (base, pairs) = crate::state::http::take_query_params_from_url(&self.url.text);
        if pairs.is_empty() {
            return 0;
        }
        self.url = TextEdit::new(base);
        let mut existing: Vec<HeaderRow> = self
            .query_params
            .drain(..)
            .filter(|row| !row.name.text.trim().is_empty() || !row.value.text.is_empty())
            .collect();
        let mut added = 0;
        for (name, value) in pairs {
            if existing
                .iter()
                .any(|row| row.name.text.trim() == name && row.value.text == value)
            {
                continue;
            }
            existing.push(HeaderRow::new(name, value));
            added += 1;
        }
        if existing.is_empty() {
            existing.push(HeaderRow::new("", ""));
        }
        self.query_params = existing;
        added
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

    /// Starts a request using inherited scripts/auth, layered variable scopes and per-request
    /// network settings. Returns persistent variable mutations so the session can apply them.
    pub fn send(
        &mut self,
        mut scopes: VariableScopes,
        inheritance: &RequestInheritance,
        cookie_jar: Option<CookieJar>,
        settings: AppSettings,
        tx: &mut Tx,
    ) -> Vec<VariableMutation> {
        self.cancel.cancel();
        self.cancel = CancellationToken::new();
        let cancel = self.cancel.clone();

        let mut spec = self.to_spec();
        let settings = spec.request_settings.apply(&settings);
        let retries = spec.request_settings.retries;

        let mut inherited_auth = inheritance.auth.clone();
        if spec.auth.auth_type == AuthType::OAuth2 {
            if let Err(err) = crate::state::auth::ensure_oauth_token(&mut spec.auth, &settings) {
                self.error = Some(err);
                self.clear_current_response();
                self.in_flight = false;
                tx.instant();
                return Vec::new();
            }
            self.auth.oauth_access_token = TextEdit::new(spec.auth.oauth_access_token.as_str());
            self.auth.oauth_refresh_token = TextEdit::new(spec.auth.oauth_refresh_token.as_str());
            self.auth.oauth_expires_at = spec.auth.oauth_expires_at;
        } else if spec.auth_inherit
            && spec.auth.auth_type == AuthType::None
            && let Some(auth) = inherited_auth.as_mut()
            && auth.auth_type == AuthType::OAuth2
            && let Err(err) = crate::state::auth::ensure_oauth_token(auth, &settings)
        {
            self.error = Some(err);
            self.clear_current_response();
            self.in_flight = false;
            tx.instant();
            return Vec::new();
        }

        let history_snapshot = history_request_from_spec(&spec);
        let auth_ref = inherited_auth.as_ref();
        let compiled_result =
            spec.compile_with_context(&mut scopes, &inheritance.pre_scripts, auth_ref, None);
        let (compiled, effects, mutations) = match compiled_result {
            Ok(result) => result,
            Err(err) => {
                let message = err.message().to_owned();
                self.script_output = match err {
                    crate::state::spec::CompileError::Script(_) => {
                        TextEdit::new(format!("error: {message}"))
                    }
                    crate::state::spec::CompileError::Request(_) => TextEdit::new(""),
                };
                self.clear_current_response();
                self.error = Some(match err {
                    crate::state::spec::CompileError::Script(_) => {
                        format!("Pre-request script failed: {message}")
                    }
                    crate::state::spec::CompileError::Request(_) => message,
                });
                self.in_flight = false;
                tx.instant();
                return Vec::new();
            }
        };
        self.script_output = TextEdit::new(
            effects
                .as_ref()
                .map(crate::state::ScriptEffects::summary)
                .unwrap_or_default(),
        );
        for mutation in &mutations {
            if mutation.scope == VariableScope::Local {
                if let Some(value) = &mutation.value {
                    set_pair(&mut self.extracted_variables, &mutation.name, value.clone());
                } else {
                    self.extracted_variables
                        .retain(|(name, _)| name != &mutation.name);
                }
            }
        }

        let effective_auth = spec.effective_auth(auth_ref);
        let auth_type = effective_auth.auth_type;
        let username =
            crate::state::http::substitute_variables(&effective_auth.username, &scopes.merged());
        let password =
            crate::state::http::substitute_variables(&effective_auth.password, &scopes.merged());

        self.in_flight = true;
        self.error = None;
        self.archive_current_response();
        self.pending_request = Some(history_snapshot);
        self.pending_scopes = Some(scopes);
        self.pending_test_scripts = inheritance.test_scripts.clone();
        self.pending_script_request = ScriptRequestInfo {
            method: spec.method.label().to_owned(),
            url: compiled.url.clone(),
            headers: compiled.headers.clone(),
            body: String::from_utf8_lossy(&compiled.body).into_owned(),
        };

        self.latest.request((), move |()| {
            let attempts = retries.saturating_add(1);
            let mut result: Result<HttpOutcome, String> = Err("Request failed".to_owned());
            for attempt in 0..attempts {
                result = execute_http(
                    compiled.clone(),
                    settings.clone(),
                    cancel.clone(),
                    cookie_jar.clone(),
                );
                let retry_plan = match &result {
                    Ok(outcome)
                        if outcome.response.status == 401
                            && auth_type == AuthType::DigestAuth
                            && !username.is_empty()
                            && !password.is_empty() =>
                    {
                        build_digest_retry(&compiled, outcome, &username, &password).map(|retry| {
                            (
                                retry,
                                outcome.set_cookies.clone(),
                                outcome.response.body_file.clone(),
                            )
                        })
                    }
                    _ => None,
                };
                if let Some((retry, first_cookies, first_file)) = retry_plan {
                    if let Some(path) = first_file {
                        std::fs::remove_file(path).ok();
                    }
                    let retry_jar = cookie_jar.clone().map(|mut jar| {
                        crate::state::http::apply_set_cookies(&mut jar, &first_cookies);
                        jar
                    });
                    result = execute_http(retry, settings.clone(), cancel.clone(), retry_jar).map(
                        |mut outcome| {
                            let mut cookies = first_cookies;
                            cookies.extend(outcome.set_cookies);
                            outcome.set_cookies = cookies;
                            outcome
                        },
                    );
                }
                if result.is_ok() || cancel.is_cancelled() || attempt + 1 >= attempts {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            result
        });
        tx.instant();
        mutations
    }

    /// Land a completed request, returning the history entry, cookies and variable writes.
    pub fn poll_latest(&mut self, next_history_id: u64, tx: &mut Tx) -> PollOutcome {
        let Some(result) = self.latest.take() else {
            return PollOutcome::default();
        };
        tx.instant();
        self.in_flight = false;
        let request_snapshot = self
            .pending_request
            .take()
            .unwrap_or_else(|| history_request_from_spec(&self.to_spec()));
        match result {
            Ok(outcome) => {
                let HttpOutcome {
                    mut response,
                    set_cookies,
                    ..
                } = outcome;
                self.error = None;

                // Run post-response tests: inherited folder/collection scripts, then the request.
                let mut test_scripts = std::mem::take(&mut self.pending_test_scripts);
                if self.tests_enabled && !self.tests.text.trim().is_empty() {
                    test_scripts.push(("Request tests".to_owned(), self.tests.text.clone()));
                }
                let mut scopes = self.pending_scopes.take().unwrap_or_default();
                let request_info = self.pending_script_request.clone();
                let response_info = ScriptResponseInfo {
                    status: response.status,
                    reason: response.reason.clone(),
                    body: response.body_for_processing(),
                    headers: response.headers.clone(),
                    duration_ms: response.duration_ms,
                };
                let mut test_results = Vec::new();
                let mut post_mutations = Vec::new();
                let mut logs = Vec::new();
                for (label, source) in test_scripts {
                    let (results, updated, writes, script_logs) = run_post_response_script_with(
                        &source,
                        &scopes,
                        &request_info,
                        &response_info,
                    );
                    scopes = updated;
                    for mut result in results {
                        if result.name == "test script error"
                            || result.name == "test script run error"
                        {
                            result.name = format!("{label}: {}", result.name);
                        }
                        test_results.push(result);
                    }
                    post_mutations.extend(writes);
                    logs.extend(script_logs);
                }
                if !logs.is_empty() {
                    let mut summary = self.script_output.text.clone();
                    if !summary.is_empty() {
                        summary.push('\n');
                    }
                    summary.push_str(&logs.join("\n"));
                    self.script_output = TextEdit::new(summary);
                }
                for mutation in &post_mutations {
                    if mutation.scope == VariableScope::Local {
                        if let Some(value) = &mutation.value {
                            set_pair(&mut self.extracted_variables, &mutation.name, value.clone());
                        } else {
                            self.extracted_variables
                                .retain(|(name, _)| name != &mutation.name);
                        }
                    }
                }
                response.test_results = test_results;

                self.response_body = TextEdit::new(response.body.clone());
                self.response = Some(response.clone());

                // Extract response variables for subsequent requests (e.g. auth tokens).
                for var in &self.response_variables {
                    if let Some(value) = extract_response_variable(&response, var) {
                        self.extracted_variables
                            .retain(|(name, _)| *name != var.name.text);
                        self.extracted_variables
                            .push((var.name.text.clone(), value));
                    }
                }

                let mut entry = RequestHistoryEntry::new(
                    next_history_id,
                    request_snapshot.method.clone(),
                    request_snapshot.url.clone(),
                    response.status,
                    response.reason.clone(),
                    response.duration_ms,
                    response.body.clone(),
                    response.headers.clone(),
                );
                entry.request = Some(request_snapshot);
                PollOutcome {
                    changed: true,
                    history: Some(entry),
                    cookies: set_cookies,
                    variable_mutations: post_mutations,
                }
            }
            Err(message) => {
                self.pending_scopes = None;
                self.pending_test_scripts.clear();
                self.clear_current_response();
                self.error = Some(message.clone());
                let mut entry = RequestHistoryEntry::new(
                    next_history_id,
                    request_snapshot.method.clone(),
                    request_snapshot.url.clone(),
                    0,
                    message,
                    0,
                    String::new(),
                    Vec::new(),
                );
                entry.request = Some(request_snapshot);
                PollOutcome {
                    changed: true,
                    history: Some(entry),
                    cookies: Vec::new(),
                    variable_mutations: Vec::new(),
                }
            }
        }
    }
}

fn history_request_from_spec(spec: &RequestSpec) -> HistoryRequest {
    HistoryRequest {
        method: spec.method.label().to_owned(),
        url: spec.url.clone(),
        headers: spec
            .headers
            .iter()
            .filter(|p| p.is_named())
            .cloned()
            .collect(),
        query_params: spec
            .query_params
            .iter()
            .filter(|p| p.is_named())
            .cloned()
            .collect(),
        body_type: spec.body_type,
        body: spec.body.clone(),
        params: spec
            .params
            .iter()
            .filter(|p| p.is_named())
            .cloned()
            .collect(),
        auth: Some(spec.auth.clone()),
        description: Some(spec.description.clone()),
        tags: Some(spec.tags.clone()),
        tests_enabled: Some(spec.tests_enabled),
        tests: Some(spec.tests.clone()),
        response_variables: Some(spec.response_variables.clone()),
    }
}

/// Builds the one-shot digest retry targeting the final URL/method of the redirect chain.
pub(crate) fn build_digest_retry(
    compiled: &CompiledRequest,
    outcome: &HttpOutcome,
    username: &str,
    password: &str,
) -> Option<CompiledRequest> {
    let final_url = outcome
        .response
        .final_url
        .as_deref()
        .unwrap_or(&compiled.url);
    let digest_header = build_digest_authorization(
        &outcome.response.headers,
        &outcome.final_method,
        final_url,
        username,
        password,
    )?;
    let mut retry = compiled.clone();
    retry.url = final_url.to_owned();
    retry.method = outcome.final_method.clone();
    if retry.method == http::Method::GET || retry.method == http::Method::HEAD {
        retry.body.clear();
        retry.headers.retain(|(name, _)| {
            !name.eq_ignore_ascii_case("content-type")
                && !name.eq_ignore_ascii_case("content-length")
                && !name.eq_ignore_ascii_case("transfer-encoding")
        });
    }
    crate::state::http::set_header(
        &mut retry.headers,
        "Authorization".to_owned(),
        digest_header,
    );
    Some(retry)
}

/// Computes an HTTP Digest (RFC 7616) `Authorization` header value from a `401` challenge.
///
/// Supports `qop=auth` (and falls back to a simple MD5 response when `qop` is absent).
/// Only the `MD5` algorithm is implemented; that is the algorithm most servers advertise.
pub(crate) fn build_digest_authorization(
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
    let (scheme, rest) = challenge.split_once(char::is_whitespace)?;
    if !scheme.eq_ignore_ascii_case("Digest") {
        return None;
    }

    let mut realm = String::new();
    let mut nonce = String::new();
    let mut qop = String::new();
    let mut opaque = String::new();
    let mut algorithm = "MD5".to_owned();
    for part in split_challenge_params(rest) {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=') {
            let key = key.trim();
            let value = value.trim().trim_matches('"');
            match key.to_ascii_lowercase().as_str() {
                "realm" => realm = value.to_owned(),
                "nonce" => nonce = value.to_owned(),
                "qop" => {
                    qop = value
                        .split(',')
                        .map(str::trim)
                        .find(|token| token.eq_ignore_ascii_case("auth"))
                        .unwrap_or("")
                        .to_owned();
                }
                "opaque" => opaque = value.to_owned(),
                "algorithm" => algorithm = value.to_ascii_uppercase(),
                _ => {}
            }
        }
    }
    if nonce.is_empty() {
        return None;
    }
    let use_sha256 = algorithm.contains("SHA-256");
    let hash = |input: String| -> String {
        if use_sha256 {
            crate::state::auth::sha256_hex(input.as_bytes())
        } else {
            md5_hex(input)
        }
    };

    let uri: Uri = url.parse().ok()?;
    let digest_uri = uri
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_else(|| uri.path().to_owned());

    let ha1 = hash(format!("{username}:{realm}:{password}"));
    let ha2 = hash(format!("{}:{}", method.as_str(), digest_uri));

    let mut parts: Vec<String> = vec![
        format!("username=\"{}\"", escape_quotes(username)),
        format!("realm=\"{}\"", escape_quotes(&realm)),
        format!("nonce=\"{}\"", escape_quotes(&nonce)),
        format!("uri=\"{}\"", escape_quotes(&digest_uri)),
    ];
    if use_sha256 {
        parts.push("algorithm=SHA-256".to_owned());
    }

    let response_hash = if !qop.is_empty() {
        let nc = "00000001";
        let cnonce = format!(
            "{:x}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        parts.push(format!("qop=\"{qop}\""));
        parts.push(format!("nc={nc}"));
        parts.push(format!("cnonce=\"{cnonce}\""));
        hash(format!("{ha1}:{nonce}:{nc}:{cnonce}:{qop}:{ha2}"))
    } else {
        // RFC 2617 §3.2.2.1: without qop, response = H(HA1:nonce:HA2).
        hash(format!("{ha1}:{nonce}:{ha2}"))
    };

    parts.push(format!("response=\"{response_hash}\""));
    if !opaque.is_empty() {
        parts.push(format!("opaque=\"{}\"", escape_quotes(&opaque)));
    }

    Some(format!("Digest {}", parts.join(", ")))
}

/// Splits comma-separated challenge parameters without breaking on commas inside quotes.
fn split_challenge_params(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                parts.push(input[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(input[start..].trim());
    parts
}

fn escape_quotes(value: &str) -> String {
    value
        .replace(['\r', '\n'], "")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn md5_hex(input: String) -> String {
    let digest = compute(input.as_bytes());
    format!("{:x}", digest)
}

/// Extracts a variable value from a response according to a `ResponseVariable` rule.
pub fn extract_response_variable(
    response: &ResponseView,
    var: &ResponseVariable,
) -> Option<String> {
    ResponseVariableSpec {
        name: var.name.text.clone(),
        source: var.source,
        expression: var.expression.text.clone(),
    }
    .extract(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_authorization_keeps_commas_inside_quoted_realm() {
        let headers = vec![(
            "WWW-Authenticate".to_owned(),
            "Digest realm=\"acme, inc.\", nonce=\"abc123\", qop=\"auth,auth-int\", opaque=\"op\""
                .to_owned(),
        )];
        let auth = build_digest_authorization(
            &headers,
            &http::Method::GET,
            "https://api.test/items",
            "alice",
            "secret",
        )
        .expect("digest header");
        assert!(auth.contains("realm=\"acme, inc.\""), "{auth}");
        assert!(auth.contains("qop=\"auth\""), "{auth}");
        assert!(auth.contains("opaque=\"op\""), "{auth}");
    }

    #[test]
    fn body_for_processing_reads_streamed_response_file() {
        let path =
            std::env::temp_dir().join(format!("apicraft-processing-{}.bin", std::process::id()));
        let full = format!("{}token=SECRET_TOKEN", "x".repeat(100_000));
        std::fs::write(&path, &full).unwrap();
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "xxxx".to_owned(),
            raw_body: Vec::new(),
            bytes_received: full.len() as u64,
            body_file: Some(path.clone()),
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
            final_url: None,
        };
        assert_eq!(response.body_for_processing(), full);
        let var = ResponseVariable::new("token", ResponseVariableSource::Regex, r"token=(\w+)");
        assert_eq!(
            extract_response_variable(&response, &var),
            Some("SECRET_TOKEN".to_owned())
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn extract_response_variable_from_header() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: String::new(),
            raw_body: Vec::new(),
            bytes_received: 0,
            body_file: None,
            headers: vec![("x-auth-token".to_owned(), "abc123".to_owned())],
            duration_ms: 0,
            test_results: vec![],
            final_url: None,
        };
        let var = ResponseVariable::new(
            "token".to_owned(),
            ResponseVariableSource::Header,
            "x-auth-token".to_owned(),
        );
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
            raw_body: Vec::new(),
            bytes_received: 15,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
            final_url: None,
        };
        let var = ResponseVariable::new(
            "token".to_owned(),
            ResponseVariableSource::Regex,
            r"token=(\w+)".to_owned(),
        );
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
            body: r#"{"access_token":"abc123","user":{"id":42,"name":"john"},"items":[{"sku":"A-1"},{"sku":"B-2"}]}"#.to_owned(),
            raw_body: Vec::new(),
            bytes_received: 87,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
            final_url: None,
        };
        let var = ResponseVariable::new(
            "token".to_owned(),
            ResponseVariableSource::JsonPath,
            "$.access_token".to_owned(),
        );
        assert_eq!(
            extract_response_variable(&response, &var),
            Some("abc123".to_owned())
        );

        let var2 = ResponseVariable::new(
            "user_name".to_owned(),
            ResponseVariableSource::JsonPath,
            "$.user.name".to_owned(),
        );
        assert_eq!(
            extract_response_variable(&response, &var2),
            Some("john".to_owned())
        );

        let numeric = ResponseVariable::new(
            "user_id".to_owned(),
            ResponseVariableSource::JsonPath,
            "$.user.id".to_owned(),
        );
        assert_eq!(
            extract_response_variable(&response, &numeric),
            Some("42".to_owned())
        );

        let array_item = ResponseVariable::new(
            "second_sku".to_owned(),
            ResponseVariableSource::JsonPath,
            "$.items[1].sku".to_owned(),
        );
        assert_eq!(
            extract_response_variable(&response, &array_item),
            Some("B-2".to_owned())
        );
    }

    #[test]
    fn history_request_snapshot_includes_auth_tests_and_docs() {
        let mut draft = RequestDraft::new("history", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("https://api.test/x");
        draft.auth.auth_type = AuthType::BasicAuth;
        draft.auth.username = TextEdit::new("alice");
        draft.description = TextEdit::new("Docs");
        draft.tags = vec![TextEdit::new("billing")];
        draft.tests_enabled = true;
        draft.tests = TextEdit::new("pm.assert(true, \"ok\");");
        draft.response_variables.push(ResponseVariable::new(
            "id",
            ResponseVariableSource::JsonPath,
            "$.id",
        ));
        let snapshot = history_request_from_spec(&draft.to_spec());
        assert_eq!(
            snapshot.auth.as_ref().map(|auth| auth.auth_type),
            Some(AuthType::BasicAuth)
        );
        assert_eq!(
            snapshot.auth.as_ref().map(|auth| auth.username.as_str()),
            Some("alice")
        );
        assert_eq!(snapshot.description.as_deref(), Some("Docs"));
        assert_eq!(snapshot.tags, Some(vec!["billing".to_owned()]));
        assert_eq!(snapshot.tests_enabled, Some(true));
        assert_eq!(snapshot.response_variables.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn extract_response_variable_missing_returns_none() {
        let response = ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "{}".to_owned(),
            raw_body: Vec::new(),
            bytes_received: 2,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
            final_url: None,
        };
        let var = ResponseVariable::new(
            "token".to_owned(),
            ResponseVariableSource::Header,
            "x-missing".to_owned(),
        );
        assert_eq!(extract_response_variable(&response, &var), None);

        let var2 = ResponseVariable::new(
            "token".to_owned(),
            ResponseVariableSource::Regex,
            r"token=(\w+)".to_owned(),
        );
        assert_eq!(extract_response_variable(&response, &var2), None);
    }
}
