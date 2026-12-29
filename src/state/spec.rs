//! Canonical, UI-independent request model and compilation pipeline.
//!
//! [`RequestSpec`] is the single representation of an editable request used by persistence,
//! cloning, imports, cURL export and code generation. [`CompiledRequest`] is the concrete
//! HTTP request produced by [`RequestSpec::compile`] and consumed by the transport layer.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::Full;

use crate::state::{
    ApiKeyLocation, AuthType, BodyType, KvRow, MethodChoice, RequestTab, ResponseVariableSource,
    ResponseView,
    http::{
        append_query, encode_query_component, run_pre_request_script, set_header,
        substitute_variables,
    },
};

/// Plain-data key/value row (optionally a multipart file part).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KvPair {
    pub name: String,
    pub value: String,
    pub is_file: bool,
    pub file_path: Option<PathBuf>,
    pub file_name: Option<String>,
    pub file_content_type: Option<String>,
}

impl KvPair {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            ..Self::default()
        }
    }

    pub fn is_named(&self) -> bool {
        !self.name.trim().is_empty()
    }
}

impl From<(String, String)> for KvPair {
    fn from((name, value): (String, String)) -> Self {
        Self::new(name, value)
    }
}

/// Plain-data authentication configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuthSpec {
    pub auth_type: AuthType,
    pub username: String,
    pub password: String,
    pub token: String,
    pub api_key: String,
    pub api_key_value: String,
    pub api_key_location: ApiKeyLocation,
}

impl AuthSpec {
    /// Applies authentication to the compiled headers/query pairs.
    /// Digest auth is challenge-based and adds no header on the initial request.
    pub fn apply_to(&self, headers: &mut Vec<(String, String)>, query: &mut Vec<(String, String)>) {
        match self.auth_type {
            AuthType::None | AuthType::DigestAuth => {}
            AuthType::BasicAuth => {
                if !self.username.is_empty() || !self.password.is_empty() {
                    let encoded = crate::util::base64_encode(
                        format!("{}:{}", self.username, self.password).as_bytes(),
                    );
                    set_header(
                        headers,
                        "Authorization".to_owned(),
                        format!("Basic {encoded}"),
                    );
                }
            }
            AuthType::BearerToken => {
                if !self.token.is_empty() {
                    set_header(
                        headers,
                        "Authorization".to_owned(),
                        format!("Bearer {}", self.token),
                    );
                }
            }
            AuthType::ApiKey => {
                if !self.api_key.is_empty() && !self.api_key_value.is_empty() {
                    match self.api_key_location {
                        ApiKeyLocation::Header => {
                            set_header(headers, self.api_key.clone(), self.api_key_value.clone());
                        }
                        ApiKeyLocation::Query => {
                            query.push((self.api_key.clone(), self.api_key_value.clone()));
                        }
                    }
                }
            }
        }
    }
}

/// Plain-data response variable extraction rule.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResponseVariableSpec {
    pub name: String,
    pub source: ResponseVariableSource,
    pub expression: String,
}

/// One step of a simplified JSONPath expression (`$.a.b[0]` / `$['a']`).
enum JsonPathSegment {
    Key(String),
    Index(usize),
}

fn parse_json_path(path: &str) -> Option<Vec<JsonPathSegment>> {
    let mut rest = path.strip_prefix('$')?.trim();
    if rest.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            let key = &after[..end];
            if key.is_empty() {
                return None;
            }
            segments.push(JsonPathSegment::Key(key.to_owned()));
            rest = &after[end..];
        } else {
            let after = rest.strip_prefix('[')?;
            let end = after.find(']')?;
            let inner = after[..end].trim();
            if let Some(quoted) = inner
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .or_else(|| {
                    inner
                        .strip_prefix('\'')
                        .and_then(|value| value.strip_suffix('\''))
                })
            {
                segments.push(JsonPathSegment::Key(quoted.to_owned()));
            } else {
                let index: usize = inner.parse().ok()?;
                segments.push(JsonPathSegment::Index(index));
            }
            rest = &after[end + 1..];
        }
    }
    Some(segments)
}

fn json_value_to_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        serde_json::Value::Null => None,
        other => serde_json::to_string(other).ok(),
    }
}

impl ResponseVariableSpec {
    pub fn extract(&self, response: &ResponseView) -> Option<String> {
        match self.source {
            ResponseVariableSource::Header => response
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(&self.expression))
                .map(|(_, value)| value.clone()),
            ResponseVariableSource::Regex => {
                let re = regex::Regex::new(&self.expression).ok()?;
                let body = response.body_for_processing();
                re.captures(&body)
                    .and_then(|caps| caps.get(1).map(|m| m.as_str().to_owned()))
            }
            ResponseVariableSource::JsonPath => {
                let segments = parse_json_path(&self.expression)?;
                let body = response.body_for_processing();
                let value: serde_json::Value = serde_json::from_str(&body).ok()?;
                let mut current = &value;
                for segment in &segments {
                    current = match segment {
                        JsonPathSegment::Key(key) => current.get(key)?,
                        JsonPathSegment::Index(index) => current.get(*index)?,
                    };
                }
                json_value_to_string(current)
            }
        }
    }
}

/// All persistable/importable/exportable parts of an editable request.
#[derive(Clone, Debug)]
pub struct RequestSpec {
    pub name: String,
    pub method: MethodChoice,
    pub url: String,
    pub active_tab: RequestTab,
    pub headers: Vec<KvPair>,
    pub query_params: Vec<KvPair>,
    pub params: Vec<KvPair>,
    pub body_type: BodyType,
    pub body: String,
    pub description: String,
    pub tags: Vec<String>,
    pub auth: AuthSpec,
    pub script_enabled: bool,
    pub script: String,
    pub tests_enabled: bool,
    pub tests: String,
    pub response_variables: Vec<ResponseVariableSpec>,
}

impl Default for RequestSpec {
    fn default() -> Self {
        crate::state::RequestDraft::new("", None).to_spec()
    }
}

impl From<&KvRow> for KvPair {
    fn from(row: &KvRow) -> Self {
        Self {
            name: row.name.text.clone(),
            value: row.value.text.clone(),
            is_file: row.is_file,
            file_path: row.file_path.clone(),
            file_name: row.file_name.clone(),
            file_content_type: row.file_content_type.clone(),
        }
    }
}

impl From<KvPair> for KvRow {
    fn from(pair: KvPair) -> Self {
        Self {
            name: rune::TextEdit::new(pair.name),
            value: rune::TextEdit::new(pair.value),
            is_file: pair.is_file,
            file_path: pair.file_path,
            file_name: pair.file_name,
            file_content_type: pair.file_content_type,
        }
    }
}

/// A fully resolved HTTP request, ready for transport, cURL export or code generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledRequest {
    pub method: ::http::Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Header names added by auth that must not be forwarded across origins on redirect.
    pub strip_on_redirect: Vec<String>,
}

/// Headers, URL and script effects resolved before body encoding.
#[derive(Clone, Debug)]
pub struct ResolvedHead {
    pub headers: Vec<(String, String)>,
    pub url: String,
    pub effects: Option<crate::state::ScriptEffects>,
}

/// Reason a request could not be compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileError {
    Script(String),
    Request(String),
}

impl CompileError {
    pub fn message(&self) -> &str {
        match self {
            Self::Script(message) | Self::Request(message) => message,
        }
    }
}

impl CompiledRequest {
    pub fn into_http_request(self) -> Result<::http::Request<Full<Bytes>>, String> {
        let mut builder = ::http::Request::builder()
            .method(self.method)
            .uri(self.url.as_str());
        for (name, value) in &self.headers {
            builder = builder.header(
                ::http::header::HeaderName::try_from(name.as_str())
                    .map_err(|err| format!("Invalid header name '{name}': {err}"))?,
                ::http::header::HeaderValue::from_str(value)
                    .map_err(|err| format!("Invalid header value for '{name}': {err}"))?,
            );
        }
        builder
            .body(Full::new(Bytes::from(self.body)))
            .map_err(|err| format!("Invalid request: {err}"))
    }
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Encodes a multipart/form-data body as raw bytes (binary-safe).
///
/// File parts are read from disk; a missing or unreadable file fails the request rather than
/// embedding an error string in the body.
pub fn encode_multipart_form(params: &[KvPair], boundary: &str) -> Result<Vec<u8>, String> {
    let mut parts: Vec<u8> = Vec::new();
    let mut has_parts = false;
    for param in params {
        let name = param.name.trim();
        if name.is_empty() {
            continue;
        }
        has_parts = true;
        parts.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        parts.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{}\"",
                escape_quotes(&strip_crlf(name))
            )
            .as_bytes(),
        );
        if param.is_file {
            let Some(path) = &param.file_path else {
                return Err(format!("No file selected for multipart field '{name}'"));
            };
            let file_name = param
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
                format!("; filename=\"{}\"", escape_quotes(&strip_crlf(&file_name))).as_bytes(),
            );
            let ct = param
                .file_content_type
                .clone()
                .or_else(|| mime_from_path(path))
                .unwrap_or_else(|| "application/octet-stream".to_owned());
            parts.extend_from_slice(format!("\r\nContent-Type: {}", strip_crlf(&ct)).as_bytes());
            parts.extend_from_slice(b"\r\n\r\n");
            let data = std::fs::read(path)
                .map_err(|err| format!("Could not read upload file '{}': {err}", path.display()))?;
            parts.extend_from_slice(&data);
            parts.extend_from_slice(b"\r\n");
        } else {
            parts.extend_from_slice(b"\r\n\r\n");
            parts.extend_from_slice(param.value.as_bytes());
            parts.extend_from_slice(b"\r\n");
        }
    }
    if has_parts {
        parts.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    }
    Ok(parts)
}

fn escape_quotes(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Removes CR/LF from values interpolated into MIME or HTTP header lines.
fn strip_crlf(value: &str) -> String {
    value.replace(['\r', '\n'], "")
}

fn mime_from_path(path: &std::path::Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(
        match ext.as_str() {
            "txt" => "text/plain; charset=utf-8",
            "html" | "htm" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" | "mjs" => "text/javascript; charset=utf-8",
            "json" => "application/json",
            "xml" => "application/xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            "pdf" => "application/pdf",
            "zip" => "application/zip",
            _ => return None,
        }
        .to_owned(),
    )
}

impl RequestSpec {
    /// Whether this request carries a body with the selected method and body type.
    pub fn body_sends(&self) -> bool {
        match self.body_type {
            BodyType::None => self.method.sends_body(),
            _ => self.body_type.sends_body(),
        }
    }

    /// Makes a fresh multipart boundary token for this send.
    pub fn multipart_boundary(&self) -> Option<String> {
        (self.body_sends() && self.body_type == BodyType::MultipartForm)
            .then(|| format!("----APICraftFormBoundary{:x}", now_nanos()))
    }

    /// Resolves variables, scripts, auth, query params and body encoding into one request.
    pub fn compile(
        &self,
        vars: &[(String, String)],
        cookie_header: Option<&str>,
    ) -> Result<CompiledRequest, CompileError> {
        self.compile_with_effects(vars, cookie_header)
            .map(|(request, _)| request)
    }

    /// Resolves headers, query parameters, pre-request scripts, auth and URL without reading
    /// upload files. Used by exports and code generation where a missing file must not drop auth.
    pub fn resolve_headers_and_url(
        &self,
        vars: &[(String, String)],
        cookie_header: Option<&str>,
    ) -> Result<ResolvedHead, CompileError> {
        let url = self.url.trim();
        if url.is_empty() {
            return Err(CompileError::Request(
                "Enter a URL before sending the request.".to_owned(),
            ));
        }

        let mut headers: Vec<(String, String)> = self
            .headers
            .iter()
            .filter(|pair| pair.is_named())
            .map(|pair| (pair.name.trim().to_owned(), pair.value.trim().to_owned()))
            .collect();
        if let Some(cookie_header) = cookie_header
            && !cookie_header.is_empty()
        {
            if let Some((_, existing)) = headers
                .iter_mut()
                .find(|(name, _)| name.eq_ignore_ascii_case("cookie"))
            {
                if !existing.is_empty() {
                    existing.push_str("; ");
                }
                existing.push_str(cookie_header);
            } else {
                headers.push(("Cookie".to_owned(), cookie_header.to_owned()));
            }
        }
        let mut query = Vec::<(String, String)>::new();
        let mut effects = None;

        if self.script_enabled && !self.script.trim().is_empty() {
            let script_effects =
                run_pre_request_script(&self.script, vars).map_err(CompileError::Script)?;
            for (name, value) in &script_effects.headers {
                set_header(&mut headers, name.clone(), value.clone());
            }
            query.extend(script_effects.query.iter().cloned());
            effects = Some(script_effects);
        }

        for param in &self.query_params {
            if param.is_named() {
                query.push((param.name.trim().to_owned(), param.value.clone()));
            }
        }

        substitute_pairs(&mut headers, vars);
        substitute_pairs(&mut query, vars);
        let url = substitute_variables(url, vars);

        let auth = AuthSpec {
            auth_type: self.auth.auth_type,
            username: substitute_variables(&self.auth.username, vars),
            password: substitute_variables(&self.auth.password, vars),
            token: substitute_variables(&self.auth.token, vars),
            api_key: substitute_variables(&self.auth.api_key, vars),
            api_key_value: substitute_variables(&self.auth.api_key_value, vars),
            api_key_location: self.auth.api_key_location,
        };
        auth.apply_to(&mut headers, &mut query);

        Ok(ResolvedHead {
            headers,
            url: append_query(&url, &query),
            effects,
        })
    }

    /// Like [`Self::compile`], but also returns the pre-request script effects for display.
    pub fn compile_with_effects(
        &self,
        vars: &[(String, String)],
        cookie_header: Option<&str>,
    ) -> Result<(CompiledRequest, Option<crate::state::ScriptEffects>), CompileError> {
        let head = self.resolve_headers_and_url(vars, cookie_header)?;
        let mut headers = head.headers;
        let url = head.url;
        let effects = head.effects;
        let sends_body = self.body_sends();
        let mut body = if sends_body {
            substitute_variables(&self.body, vars).into_bytes()
        } else {
            Vec::new()
        };

        let boundary = self.multipart_boundary();
        if sends_body {
            match self.body_type {
                BodyType::UrlEncoded => {
                    let encoded: Vec<String> = self
                        .params
                        .iter()
                        .filter(|p| p.is_named())
                        .map(|p| {
                            let name = substitute_variables(p.name.trim(), vars);
                            let value = substitute_variables(&p.value, vars);
                            format!(
                                "{}={}",
                                encode_query_component(&name),
                                encode_query_component(&value)
                            )
                        })
                        .collect();
                    body = encoded.join("&").into_bytes();
                }
                BodyType::MultipartForm => {
                    let boundary = boundary.as_deref().expect("multipart boundary set");
                    let params = self
                        .params
                        .iter()
                        .map(|p| KvPair {
                            name: substitute_variables(p.name.trim(), vars),
                            value: substitute_variables(&p.value, vars),
                            is_file: p.is_file,
                            file_path: p.file_path.clone(),
                            file_name: p
                                .file_name
                                .as_deref()
                                .map(|s| substitute_variables(s, vars)),
                            file_content_type: p.file_content_type.clone(),
                        })
                        .collect::<Vec<_>>();
                    body =
                        encode_multipart_form(&params, boundary).map_err(CompileError::Request)?;
                }
                BodyType::Json
                | BodyType::Xml
                | BodyType::Html
                | BodyType::JavaScript
                | BodyType::RawText
                | BodyType::None => {}
            }
        }

        if sends_body
            && !headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        {
            if let Some(ct) = self.body_type.content_type() {
                let ct = match (&self.body_type, &boundary) {
                    (BodyType::MultipartForm, Some(boundary)) => {
                        format!("{ct}; boundary={boundary}")
                    }
                    _ => ct.to_owned(),
                };
                headers.push(("Content-Type".to_owned(), ct));
            } else if self.method.sends_body() {
                headers.push((
                    "Content-Type".to_owned(),
                    "text/plain; charset=utf-8".to_owned(),
                ));
            }
        }

        let mut strip_on_redirect = Vec::new();
        if self.auth.auth_type == AuthType::ApiKey
            && self.auth.api_key_location == ApiKeyLocation::Header
        {
            let name = substitute_variables(&self.auth.api_key, vars);
            let name = name.trim();
            if !name.is_empty()
                && headers
                    .iter()
                    .any(|(header, _)| header.eq_ignore_ascii_case(name))
            {
                strip_on_redirect.push(name.to_owned());
            }
        }

        Ok((
            CompiledRequest {
                method: self.method.http(),
                url,
                headers,
                body,
                strip_on_redirect,
            },
            effects,
        ))
    }
}

fn substitute_pairs(pairs: &mut [(String, String)], vars: &[(String, String)]) {
    for (name, value) in pairs {
        *name = substitute_variables(name, vars);
        *value = substitute_variables(value, vars);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AuthType, BodyType, RequestDraft};
    use rune::TextEdit;

    #[test]
    fn multipart_encoding_preserves_binary_file_bytes() {
        let dir = std::env::temp_dir().join(format!("apicraft-spec-mp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("payload.bin");
        let binary: Vec<u8> = vec![0x00, 0xFF, 0xFE, 0x80, 0x41, 0x0A, 0x0D];
        std::fs::write(&file_path, &binary).unwrap();

        let params = vec![
            KvPair::new("username", "alice"),
            KvPair {
                name: "avatar".to_owned(),
                is_file: true,
                file_path: Some(file_path.clone()),
                file_name: Some("my-avatar.bin".to_owned()),
                file_content_type: Some("application/octet-stream".to_owned()),
                ..KvPair::default()
            },
        ];
        let body = encode_multipart_form(&params, "boundary").expect("encode multipart");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("Content-Disposition: form-data; name=\"username\""));
        assert!(text.contains("\r\n\r\nalice\r\n"));
        assert!(text.contains("filename=\"my-avatar.bin\""));
        assert!(text.contains("Content-Type: application/octet-stream"));
        assert!(body.windows(binary.len()).any(|window| window == binary));
        assert!(text.ends_with("--boundary--\r\n"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn multipart_header_fields_strip_crlf_injection() {
        let dir = std::env::temp_dir().join(format!("apicraft-spec-crlf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("payload.bin");
        std::fs::write(&file_path, b"data").unwrap();

        let params = vec![KvPair {
            name: "field\r\nX-Injected: yes".to_owned(),
            value: String::new(),
            is_file: true,
            file_path: Some(file_path),
            file_name: Some("name\r\nX-Evil: 1".to_owned()),
            file_content_type: Some("text/plain\r\nX-Bad: 2".to_owned()),
        }];
        let body = encode_multipart_form(&params, "boundary").expect("encode multipart");
        let text = String::from_utf8_lossy(&body);
        assert!(!text.contains("\r\nX-Injected"));
        assert!(!text.contains("\r\nX-Evil"));
        assert!(!text.contains("\r\nX-Bad"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn compile_substitutes_names_and_values_and_encodes_body() {
        let mut draft = RequestDraft::new("test", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("{{base_url}}/items");
        draft.headers = vec![crate::state::HeaderRow::new("X-{{suffix}}", "{{token}}")];
        draft.query_params = vec![crate::state::HeaderRow::new("q-{{suffix}}", "{{token}}")];
        draft.body_type = BodyType::UrlEncoded;
        draft.params = vec![crate::state::HeaderRow::new("field-{{suffix}}", "a b&c")];
        draft.auth.auth_type = AuthType::BearerToken;
        draft.auth.token = TextEdit::new("{{token}}");

        let vars = vec![
            ("base_url".to_owned(), "https://api.test".to_owned()),
            ("suffix".to_owned(), "id".to_owned()),
            ("token".to_owned(), "tok en".to_owned()),
        ];
        let compiled = draft.to_spec().compile(&vars, None).expect("compile");
        assert_eq!(compiled.url, "https://api.test/items?q-id=tok%20en");
        assert!(
            compiled
                .headers
                .iter()
                .any(|(name, value)| name == "X-id" && value == "tok en")
        );
        assert!(
            compiled
                .headers
                .iter()
                .any(|(name, value)| name == "Authorization" && value == "Bearer tok en")
        );
        assert_eq!(
            String::from_utf8(compiled.body).unwrap(),
            "field-id=a%20b%26c"
        );
    }

    #[test]
    fn compile_fails_when_multipart_file_is_missing() {
        let mut draft = RequestDraft::new("upload", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("https://api.test/upload");
        draft.body_type = BodyType::MultipartForm;
        let mut row = crate::state::HeaderRow::new("file", "");
        row.is_file = true;
        row.file_path = Some(std::path::PathBuf::from("definitely-missing-file.bin"));
        draft.params = vec![row];
        let err = draft
            .to_spec()
            .compile(&[], None)
            .expect_err("missing upload");
        assert!(err.message().contains("Could not read upload file"));
    }
}
