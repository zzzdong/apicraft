//! Async HTTP execution on tokio + hyper, streaming large bodies to disk, plus sandboxed
//! pre-request scripts and value substitution.

use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use http_body::Body as _;
use rune_psychoscript::{Script, ScriptOptions, Sources, Val};
use tokio_util::sync::CancellationToken;

use crate::state::{
    AppSettings, CompiledRequest, Cookie, CookieJar, MAX_PREVIEW_BYTES, ResponseView,
    SCRIPT_MEMORY_LIMIT, SCRIPT_TIME_LIMIT, ScriptEffects, VariableMutation, VariableScope,
    VariableScopes,
};

static RESPONSE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum number of automatic redirect hops before returning the 3xx response as-is.
const MAX_REDIRECTS: usize = 10;

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Removes `.` and `..` segments from a URI path (RFC 3986 §5.2.4).
fn normalize_path(path: &str) -> String {
    let trailing_slash = path.ends_with('/') || matches!(path.rsplit('/').next(), Some("." | ".."));
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = format!("/{}", segments.join("/"));
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }
    out
}

fn normalize_uri_path(uri: &http::Uri) -> http::Uri {
    let normalized = normalize_path(uri.path());
    let mut out = String::new();
    if let Some(scheme) = uri.scheme_str() {
        out.push_str(scheme);
        out.push_str("://");
    }
    if let Some(authority) = uri.authority() {
        out.push_str(authority.as_str());
    }
    out.push_str(&normalized);
    if let Some(query) = uri.query() {
        out.push('?');
        out.push_str(query);
    }
    out.parse().unwrap_or_else(|_| uri.clone())
}

/// Resolves a `Location` header value against the base request URI (RFC 3986 §5.2 subset).
fn resolve_redirect_location(base: &http::Uri, location: &str) -> Option<http::Uri> {
    let location = location.trim();
    if location.is_empty() {
        return None;
    }
    let lower = location.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return location
            .parse::<http::Uri>()
            .ok()
            .map(|uri| normalize_uri_path(&uri));
    }
    let scheme = base.scheme_str()?;
    let host = base.host()?;
    let authority = match base.port_u16() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    let path = if let Some(rest) = location.strip_prefix("//") {
        // Scheme-relative reference: //host/path
        let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
        if auth.is_empty() {
            return None;
        }
        return format!("{scheme}://{auth}/{path}")
            .parse::<http::Uri>()
            .ok()
            .map(|uri| normalize_uri_path(&uri));
    } else if location.starts_with('/') {
        location.to_owned()
    } else if let Some(query) = location.strip_prefix('?') {
        format!("{}?{query}", normalize_path(base.path()))
    } else {
        // Relative reference: resolve against the directory of the base path.
        let mut dir = base.path();
        if let Some(slash) = dir.rfind('/') {
            dir = &dir[..=slash];
        } else {
            dir = "/";
        }
        format!("{dir}{location}")
    };
    format!("{scheme}://{authority}{path}")
        .parse::<http::Uri>()
        .ok()
        .map(|uri| normalize_uri_path(&uri))
}

/// Result of one transport execution: the final response plus every `Set-Cookie` seen along
/// the redirect chain, each paired with the URL of the response that set it.
pub(crate) struct HttpOutcome {
    pub response: ResponseView,
    pub set_cookies: Vec<(String, String)>,
    /// Effective method of the final hop (may differ from the initial method after redirects).
    pub final_method: http::Method,
}

fn effective_port(uri: &http::Uri) -> Option<u16> {
    uri.port_u16().or_else(|| match uri.scheme_str() {
        Some("http") => Some(80),
        Some("https") => Some(443),
        _ => None,
    })
}

fn same_origin(a: &http::Uri, b: &http::Uri) -> bool {
    a.scheme_str() == b.scheme_str()
        && a.host() == b.host()
        && effective_port(a) == effective_port(b)
}

fn is_sensitive_header(name: &str, extra: &[String]) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case("proxy-authorization")
        || name.eq_ignore_ascii_case("host")
        || extra.iter().any(|header| name.eq_ignore_ascii_case(header))
}

/// Runs one compiled request inside the shared tokio runtime; cancels cleanly on `cancel` or timeout.
///
/// When `cookie_jar` is supplied, matching cookies are attached on every hop (so cookies set by
/// an intermediate redirect or scoped to the redirected path are honored).
pub(crate) fn execute_http(
    compiled: CompiledRequest,
    settings: AppSettings,
    cancel: CancellationToken,
    mut cookie_jar: Option<CookieJar>,
) -> Result<HttpOutcome, String> {
    crate::net::runtime().block_on(async move {
        let start = std::time::Instant::now();
        let mut compiled = compiled;

        let client = crate::net::client::build_client(&settings)?;
        let deadline = tokio::time::Instant::now() + settings.request_timeout();

        let mut followed = 0usize;
        let mut set_cookies: Vec<(String, String)> = Vec::new();
        let response = loop {
            let uri: http::Uri = compiled
                .url
                .parse()
                .map_err(|err| format!("Invalid request URL '{}': {err}", compiled.url))?;
            if !matches!(uri.scheme(), Some(s) if s == &http::uri::Scheme::HTTP || s == &http::uri::Scheme::HTTPS)
                || uri.host().is_none()
            {
                return Err("Only http:// and https:// URLs are supported.".to_owned());
            }

            let mut hop = compiled.clone();
            if let Some(jar) = &cookie_jar
                && let Some(host) = uri.host()
            {
                let secure = uri.scheme() == Some(&http::uri::Scheme::HTTPS);
                if let Some(cookie_header) = jar.cookie_header(host, uri.path(), secure) {
                    if let Some(slot) = hop
                        .headers
                        .iter_mut()
                        .find(|(name, _)| name.eq_ignore_ascii_case("cookie"))
                    {
                        if !slot.1.is_empty() {
                            slot.1.push_str("; ");
                        }
                        slot.1.push_str(&cookie_header);
                    } else {
                        hop.headers.push(("Cookie".to_owned(), cookie_header));
                    }
                }
            }
            let request = hop.into_http_request()?;
            let response = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err("Request cancelled".to_owned()),
                result = tokio::time::timeout_at(deadline, client.request(request)) => {
                    result.map_err(|_| "Request timed out".to_owned())?
                        .map_err(|err| format!("HTTP request failed: {err}"))?
                }
            };

            // Record Set-Cookie from every hop against the URL that produced it so session state
            // and subsequent redirect hops see intermediate cookies with the right scope.
            let hop_url = uri.to_string();
            for value in response.headers().get_all("set-cookie") {
                if let Ok(raw) = value.to_str() {
                    set_cookies.push((hop_url.clone(), raw.to_owned()));
                    if let Some(jar) = &mut cookie_jar
                        && let Some(cookie) = Cookie::parse(raw, &hop_url)
                    {
                        jar.set_cookie(cookie);
                    }
                }
            }

            let status = response.status();
            let should_redirect = settings.follow_redirects
                && is_redirect(status.as_u16())
                && followed < MAX_REDIRECTS;
            if should_redirect {
                followed += 1;
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|value| value.to_str().ok());
                let Some(next_uri) = location.and_then(|loc| resolve_redirect_location(&uri, loc)) else {
                    break response;
                };
                // RFC 7231 §6.4: 301/302/303 switch to GET and drop the body (HEAD stays HEAD);
                // 307/308 preserve the method and body. Never leak credentials across origins.
                let status_code = status.as_u16();
                if (301..=303).contains(&status_code) && compiled.method != http::Method::HEAD {
                    compiled.method = http::Method::GET;
                    compiled.body.clear();
                    compiled.headers.retain(|(name, _)| {
                        !name.eq_ignore_ascii_case("content-type")
                            && !name.eq_ignore_ascii_case("content-length")
                            && !name.eq_ignore_ascii_case("transfer-encoding")
                    });
                }
                if !same_origin(&uri, &next_uri) {
                    let extra = compiled.strip_on_redirect.clone();
                    compiled
                        .headers
                        .retain(|(name, _)| !is_sensitive_header(name, &extra));
                }
                compiled.url = next_uri.to_string();
                continue;
            }
            break response;
        };

        let status = response.status().as_u16();
        let reason = response
            .status()
            .canonical_reason()
            .unwrap_or("")
            .to_owned();
        let response_headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    value.to_str().unwrap_or("").to_owned(),
                )
            })
            .collect();
        let mut body_stream = response.into_body();
        let threshold = settings.memory_limit_bytes();
        let cap = settings.max_response_bytes();
        let mut buffered: Vec<u8> = Vec::new();
        let mut preview: Vec<u8> = Vec::new();
        let mut file: Option<BufWriter<File>> = None;
        let mut body_file: Option<PathBuf> = None;
        let mut total: u64 = 0;

        loop {
            let frame = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    drop_file(&mut file, &body_file);
                    return Err("Request cancelled".to_owned());
                }
                _ = tokio::time::sleep_until(deadline) => {
                    drop_file(&mut file, &body_file);
                    return Err("Request timed out".to_owned());
                }
                frame = std::future::poll_fn(|cx| Pin::new(&mut body_stream).poll_frame(cx)) => frame,
            };
            let Some(frame) = frame else { break };
            let frame = frame.map_err(|err| {
                drop_file(&mut file, &body_file);
                format!("Response body error: {err}")
            })?;
            let Ok(chunk) = frame.into_data() else { continue };
            total += chunk.len() as u64;
            if total > cap {
                drop_file(&mut file, &body_file);
                return Err(format!(
                    "Response exceeds the {} MiB limit",
                    settings.max_response_mb
                ));
            }
            if file.is_none() && total as usize > threshold {
                let path = temp_response_path();
                match File::create(&path) {
                    Ok(handle) => {
                        let mut writer = BufWriter::new(handle);
                        if let Err(err) = writer.write_all(&buffered) {
                            drop(writer);
                            fs::remove_file(&path).ok();
                            return Err(format!("Could not write response file: {err}"));
                        }
                        buffered.clear();
                        file = Some(writer);
                        body_file = Some(path);
                    }
                    Err(err) => {
                        return Err(format!("Could not create response file: {err}"));
                    }
                }
            }
            match &mut file {
                Some(writer) => {
                    if let Err(err) = writer.write_all(&chunk) {
                        drop_file(&mut file, &body_file);
                        return Err(format!("Could not write response file: {err}"));
                    }
                }
                None => {
                    let take = chunk.len().min(MAX_PREVIEW_BYTES.saturating_sub(preview.len()));
                    preview.extend_from_slice(&chunk[..take]);
                    buffered.extend_from_slice(&chunk);
                }
            }
        }
        if let Some(mut writer) = file
            && let Err(err) = writer.flush()
        {
            drop(writer);
            if let Some(path) = &body_file {
                fs::remove_file(path).ok();
            }
            return Err(format!("Could not flush response file: {err}"));
        }
        // In-memory bodies keep the full payload; streamed bodies keep a 64 KiB preview while
        // the complete response lives in `body_file`.
        let body_bytes = if body_file.is_some() {
            &preview
        } else {
            &buffered
        };
        let final_method = compiled.method.clone();
        Ok(HttpOutcome {
            response: ResponseView {
                status,
                reason,
                body: String::from_utf8_lossy(body_bytes).into_owned(),
                raw_body: body_bytes.to_vec(),
                bytes_received: total,
                body_file,
                headers: response_headers,
                duration_ms: start.elapsed().as_millis() as u64,
                test_results: vec![],
                final_url: Some(compiled.url),
            },
            set_cookies,
            final_method,
        })
    })
}

fn drop_file(file: &mut Option<BufWriter<File>>, path: &Option<PathBuf>) {
    *file = None;
    if let Some(path) = path {
        fs::remove_file(path).ok();
    }
}

/// Applies `(url, Set-Cookie value)` pairs to a cookie jar.
pub(crate) fn apply_set_cookies(jar: &mut CookieJar, set_cookies: &[(String, String)]) {
    for (url, raw) in set_cookies {
        if let Some(cookie) = Cookie::parse(raw, url) {
            jar.set_cookie(cookie);
        }
    }
}

fn temp_response_path() -> PathBuf {
    let dir = std::env::temp_dir().join("apicraft-responses");
    fs::create_dir_all(&dir).ok();
    let seq = RESPONSE_SEQ.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("response-{}-{seq}.bin", std::process::id()))
}

/// Request metadata exposed to scripts through pm.request.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScriptRequestInfo {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// Response metadata exposed to scripts through pm.response and legacy globals.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScriptResponseInfo {
    pub status: u16,
    pub reason: String,
    pub body: String,
    pub headers: Vec<(String, String)>,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Default)]
struct ScriptState {
    scopes: VariableScopes,
    writes: Vec<VariableMutation>,
    effect_headers: Vec<(String, String)>,
    effect_query: Vec<(String, String)>,
    tests: Vec<crate::state::draft::TestResult>,
    request: ScriptRequestInfo,
    response: Option<ScriptResponseInfo>,
}

fn value_text(ctx: &rune_psychoscript::HostCtx<'_>, value: Val) -> String {
    if let Some(text) = ctx.as_str(value) {
        return text;
    }
    match value {
        Val::Undefined => "undefined".to_owned(),
        Val::Null => "null".to_owned(),
        Val::Bool(flag) => flag.to_string(),
        Val::Num(number) => {
            if number.fract() == 0.0 && number.is_finite() {
                format!("{}", number as i64)
            } else {
                number.to_string()
            }
        }
        _ => ctx.format_val(value),
    }
}

#[derive(Clone, Debug)]
enum ExpectVal {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Other(String),
}

impl ExpectVal {
    fn from_ctx(ctx: &rune_psychoscript::HostCtx<'_>, value: Val) -> Self {
        match value {
            Val::Undefined => Self::Undefined,
            Val::Null => Self::Null,
            Val::Bool(flag) => Self::Bool(flag),
            Val::Num(number) => Self::Num(number),
            _ => match ctx.as_str(value) {
                Some(text) => Self::Str(text),
                None => Self::Other(ctx.format_val(value)),
            },
        }
    }

    fn from_json(value: &serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(flag) => Self::Bool(*flag),
            serde_json::Value::Number(number) => Self::Num(number.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(text) => Self::Str(text.clone()),
            other => Self::Other(other.to_string()),
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Undefined => "undefined".to_owned(),
            Self::Null => "null".to_owned(),
            Self::Bool(flag) => flag.to_string(),
            Self::Num(number) => {
                if number.fract() == 0.0 && number.is_finite() {
                    format!("{}", *number as i64)
                } else {
                    number.to_string()
                }
            }
            Self::Str(text) | Self::Other(text) => text.clone(),
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Num(number) => Some(*number),
            Self::Str(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(flag) => *flag,
            Self::Num(number) => *number != 0.0 && !number.is_nan(),
            Self::Str(text) | Self::Other(text) => !text.is_empty(),
        }
    }

    fn length(&self) -> Option<usize> {
        match self {
            Self::Str(text) | Self::Other(text) => Some(text.chars().count()),
            _ => None,
        }
    }

    fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => (a - b).abs() < 1e-9,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Str(a), Self::Str(b)) | (Self::Other(a), Self::Other(b)) => a == b,
            (Self::Null, Self::Null) | (Self::Undefined, Self::Undefined) => true,
            (Self::Num(_), Self::Str(_)) | (Self::Str(_), Self::Num(_)) => {
                match (self.as_f64(), other.as_f64()) {
                    (Some(a), Some(b)) => (a - b).abs() < 1e-9,
                    _ => false,
                }
            }
            _ => self.text() == other.text(),
        }
    }
}

fn assertion_check(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    passed: bool,
    negated: bool,
    message: String,
) -> Result<Val, Val> {
    if passed != negated {
        Ok(Val::UNDEFINED)
    } else {
        Err(ctx.error(&format!("assertion failed: {message}")))
    }
}

fn make_assertion_leaf(
    host: &mut rune_psychoscript::HostCtx<'_>,
    actual: ExpectVal,
    negated: bool,
) -> Val {
    let object = host.new_object(28);
    macro_rules! add_method {
        ($name:expr, $actual:ident, |$ctx:ident, $args:ident| $body:block) => {{
            let method_actual = actual.clone();
            let method = host.new_local_fn($name, move |$ctx, $args| {
                let $actual = &method_actual;
                $body
            });
            host.obj_set_str(object, $name, method);
        }};
    }

    add_method!("equal", actual, |ctx, args| {
        let expected = ExpectVal::from_ctx(ctx, args.get(0));
        let passed = actual.equals(&expected);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to equal {}", actual.text(), expected.text()),
        )
    });
    let equal_fn = host.obj_get_str(object, "equal").unwrap_or(Val::UNDEFINED);
    for alias in ["equals", "eql", "eqls"] {
        host.obj_set_str(object, alias, equal_fn);
    }

    add_method!("include", actual, |ctx, args| {
        let expected = ExpectVal::from_ctx(ctx, args.get(0));
        let passed = actual.text().contains(&expected.text());
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to include {}", actual.text(), expected.text()),
        )
    });
    let include_fn = host
        .obj_get_str(object, "include")
        .unwrap_or(Val::UNDEFINED);
    for alias in ["includes", "contain", "contains"] {
        host.obj_set_str(object, alias, include_fn);
    }

    add_method!("above", actual, |ctx, args| {
        let expected = ExpectVal::from_ctx(ctx, args.get(0))
            .as_f64()
            .unwrap_or(f64::NAN);
        let passed = actual.as_f64().is_some_and(|value| value > expected);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to be above {}", actual.text(), expected),
        )
    });
    let above_fn = host.obj_get_str(object, "above").unwrap_or(Val::UNDEFINED);
    for alias in ["gt", "greaterThan"] {
        host.obj_set_str(object, alias, above_fn);
    }
    add_method!("least", actual, |ctx, args| {
        let expected = ExpectVal::from_ctx(ctx, args.get(0))
            .as_f64()
            .unwrap_or(f64::NAN);
        let passed = actual.as_f64().is_some_and(|value| value >= expected);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to be at least {}", actual.text(), expected),
        )
    });
    let least_fn = host.obj_get_str(object, "least").unwrap_or(Val::UNDEFINED);
    host.obj_set_str(object, "gte", least_fn);
    add_method!("below", actual, |ctx, args| {
        let expected = ExpectVal::from_ctx(ctx, args.get(0))
            .as_f64()
            .unwrap_or(f64::NAN);
        let passed = actual.as_f64().is_some_and(|value| value < expected);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to be below {}", actual.text(), expected),
        )
    });
    let below_fn = host.obj_get_str(object, "below").unwrap_or(Val::UNDEFINED);
    for alias in ["lt", "lessThan"] {
        host.obj_set_str(object, alias, below_fn);
    }
    add_method!("most", actual, |ctx, args| {
        let expected = ExpectVal::from_ctx(ctx, args.get(0))
            .as_f64()
            .unwrap_or(f64::NAN);
        let passed = actual.as_f64().is_some_and(|value| value <= expected);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to be at most {}", actual.text(), expected),
        )
    });
    let most_fn = host.obj_get_str(object, "most").unwrap_or(Val::UNDEFINED);
    host.obj_set_str(object, "lte", most_fn);
    add_method!("ok", actual, |ctx, _args| {
        let passed = actual.truthy();
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to be truthy", actual.text()),
        )
    });
    add_method!("match", actual, |ctx, args| {
        let pattern = ExpectVal::from_ctx(ctx, args.get(0)).text();
        let text = actual.text();
        let passed = regex::Regex::new(&pattern)
            .map(|regex| regex.is_match(&text))
            .unwrap_or(false);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {text} to match {pattern}"),
        )
    });
    add_method!("oneOf", actual, |ctx, args| {
        let options = args.get(0);
        let passed = if ctx.is_array(options) {
            let len = ctx.array_len(options).unwrap_or(0);
            (0..len).any(|index| {
                ctx.array_get(options, index)
                    .is_some_and(|item| actual.equals(&ExpectVal::from_ctx(ctx, item)))
            })
        } else {
            false
        };
        assertion_check(
            ctx,
            passed,
            negated,
            format!(
                "expected {} to be one of {}",
                actual.text(),
                value_text(ctx, options)
            ),
        )
    });
    add_method!("property", actual, |ctx, args| {
        let name = ExpectVal::from_ctx(ctx, args.get(0)).text();
        let parsed: Option<serde_json::Value> = serde_json::from_str(&actual.text()).ok();
        let found = parsed.as_ref().and_then(|value| value.get(&name));
        let passed = match found {
            Some(value) if args.len() >= 2 => actual_property_equals(ctx, value, args.get(1)),
            Some(_) => true,
            None => false,
        };
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected object to have property {name}"),
        )
    });
    add_method!("lengthOf", actual, |ctx, args| {
        let expected = ExpectVal::from_ctx(ctx, args.get(0))
            .as_f64()
            .unwrap_or(-1.0);
        let passed = actual.length().is_some_and(|len| len as f64 == expected);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to have length {}", actual.text(), expected),
        )
    });
    let length_fn = host
        .obj_get_str(object, "lengthOf")
        .unwrap_or(Val::UNDEFINED);
    host.obj_set_str(object, "length", length_fn);
    add_method!("empty", actual, |ctx, _args| {
        let passed = actual.length() == Some(0);
        assertion_check(
            ctx,
            passed,
            negated,
            format!("expected {} to be empty", actual.text()),
        )
    });
    add_method!("null", actual, |ctx, _args| {
        let passed = matches!(*actual, ExpectVal::Null);
        assertion_check(ctx, passed, negated, "expected null".to_owned())
    });
    add_method!("undefined", actual, |ctx, _args| {
        let passed = matches!(*actual, ExpectVal::Undefined);
        assertion_check(ctx, passed, negated, "expected undefined".to_owned())
    });
    add_method!("true", actual, |ctx, _args| {
        let passed = matches!(*actual, ExpectVal::Bool(true));
        assertion_check(ctx, passed, negated, "expected true".to_owned())
    });
    add_method!("false", actual, |ctx, _args| {
        let passed = matches!(*actual, ExpectVal::Bool(false));
        assertion_check(ctx, passed, negated, "expected false".to_owned())
    });
    object
}

fn actual_property_equals(
    ctx: &rune_psychoscript::HostCtx<'_>,
    property: &serde_json::Value,
    expected: Val,
) -> bool {
    ExpectVal::from_json(property).equals(&ExpectVal::from_ctx(ctx, expected))
}

const ASSERTION_METHODS: &[&str] = &[
    "equal",
    "equals",
    "eql",
    "eqls",
    "include",
    "includes",
    "contain",
    "contains",
    "above",
    "gt",
    "greaterThan",
    "least",
    "gte",
    "below",
    "lt",
    "lessThan",
    "most",
    "lte",
    "ok",
    "match",
    "oneOf",
    "property",
    "lengthOf",
    "length",
    "empty",
    "null",
    "undefined",
    "true",
    "false",
];
const ASSERTION_ALIASES: &[&str] = &[
    "to", "be", "been", "is", "that", "which", "and", "has", "have", "with", "at", "of", "same",
    "but", "does", "still", "also", "deep", "own",
];

fn assertion_layer(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    methods: Val,
    alias_target: Val,
    negated_target: Option<Val>,
) -> Val {
    let object = ctx.new_object(ASSERTION_METHODS.len() + ASSERTION_ALIASES.len() + 1);
    let method_values: Vec<(&str, Val)> = ASSERTION_METHODS
        .iter()
        .filter_map(|name| ctx.obj_get_str(methods, name).map(|value| (*name, value)))
        .collect();
    for (name, value) in method_values {
        ctx.obj_set_str(object, name, value);
    }
    for alias in ASSERTION_ALIASES {
        ctx.obj_set_str(object, alias, alias_target);
    }
    if let Some(negated_target) = negated_target {
        ctx.obj_set_str(object, "not", negated_target);
    }
    object
}

fn make_assertion(host: &mut rune_psychoscript::HostCtx<'_>, actual: Val, negated: bool) -> Val {
    let actual = ExpectVal::from_ctx(host, actual);
    let methods_neg = make_assertion_leaf(host, actual.clone(), true);
    let alias_neg1 = assertion_layer(host, methods_neg, methods_neg, None);
    let alias_neg2 = assertion_layer(host, methods_neg, alias_neg1, None);
    if negated {
        return alias_neg2;
    }
    let methods_pos = make_assertion_leaf(host, actual, false);
    let alias_pos1 = assertion_layer(host, methods_pos, methods_pos, Some(alias_neg1));
    assertion_layer(host, methods_pos, alias_pos1, Some(alias_neg2))
}

fn make_scope_api(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    state: Rc<RefCell<ScriptState>>,
    scope: VariableScope,
    merged_get: bool,
) -> Val {
    let object = ctx.new_object(4);
    let st = state.clone();
    let get = ctx.new_local_fn("get", move |ctx, args| {
        let name = value_text(ctx, args.get(0));
        let st = st.borrow();
        let value = if merged_get {
            st.scopes.get(&name)
        } else {
            st.scopes.get_in(scope, &name)
        };
        Ok(match value {
            Some(value) => ctx.new_str(value),
            None => Val::UNDEFINED,
        })
    });
    ctx.obj_set_str(object, "get", get);
    let st = state.clone();
    let set = ctx.new_local_fn("set", move |ctx, args| {
        let name = value_text(ctx, args.get(0));
        let value = script_value(ctx, args.get(1)).unwrap_or_default();
        let mut st = st.borrow_mut();
        st.scopes.set_in(scope, &name, value.clone());
        st.writes.push(VariableMutation::set(scope, name, value));
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(object, "set", set);
    let st = state.clone();
    let unset = ctx.new_local_fn("unset", move |ctx, args| {
        let name = value_text(ctx, args.get(0));
        let mut st = st.borrow_mut();
        st.scopes.unset_in(scope, &name);
        st.writes.push(VariableMutation::unset(scope, name));
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(object, "unset", unset);
    let st = state;
    let has = ctx.new_local_fn("has", move |ctx, args| {
        let name = value_text(ctx, args.get(0));
        let st = st.borrow();
        let exists = if merged_get {
            st.scopes.get(&name).is_some()
        } else {
            st.scopes.get_in(scope, &name).is_some()
        };
        Ok(Val::Bool(exists))
    });
    ctx.obj_set_str(object, "has", has);
    object
}

fn header_arg(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    args: rune_psychoscript::DirectArgs<'_>,
) -> (String, String) {
    let first = args.get(0);
    if ctx.is_plain_object(first) {
        let name = ctx
            .obj_get_str(first, "key")
            .or_else(|| ctx.obj_get_str(first, "name"))
            .map(|value| value_text(ctx, value))
            .unwrap_or_default();
        let value = ctx
            .obj_get_str(first, "value")
            .map(|value| value_text(ctx, value))
            .unwrap_or_default();
        (name, value)
    } else {
        let value = if args.len() > 1 {
            value_text(ctx, args.get(1))
        } else {
            String::new()
        };
        (value_text(ctx, first), value)
    }
}

fn make_headers_api(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    state: Rc<RefCell<ScriptState>>,
    response_side: bool,
) -> Val {
    let object = ctx.new_object(6);
    let st = state.clone();
    let get = ctx.new_local_fn("get", move |ctx, args| {
        let name = value_text(ctx, args.get(0));
        let st = st.borrow();
        let headers = if response_side {
            st.response
                .as_ref()
                .map(|response| response.headers.clone())
                .unwrap_or_default()
        } else {
            st.request.headers.clone()
        };
        Ok(headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
            .map(|(_, value)| ctx.new_str(value))
            .unwrap_or(Val::UNDEFINED))
    });
    ctx.obj_set_str(object, "get", get);
    let st = state.clone();
    let has = ctx.new_local_fn("has", move |ctx, args| {
        let name = value_text(ctx, args.get(0));
        let st = st.borrow();
        let found = if response_side {
            st.response.as_ref().is_some_and(|response| {
                response
                    .headers
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case(&name))
            })
        } else {
            st.request
                .headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(&name))
        };
        Ok(Val::Bool(found))
    });
    ctx.obj_set_str(object, "has", has);
    if !response_side {
        let st = state.clone();
        let add = ctx.new_local_fn("add", move |ctx, args| {
            let (name, value) = header_arg(ctx, args);
            let mut st = st.borrow_mut();
            st.effect_headers.push((name.clone(), value.clone()));
            st.request.headers.push((name, value));
            Ok(Val::UNDEFINED)
        });
        ctx.obj_set_str(object, "add", add);
        let st = state.clone();
        let upsert = ctx.new_local_fn("upsert", move |ctx, args| {
            let (name, value) = header_arg(ctx, args);
            let mut st = st.borrow_mut();
            st.request
                .headers
                .retain(|(key, _)| !key.eq_ignore_ascii_case(&name));
            st.request.headers.push((name.clone(), value.clone()));
            st.effect_headers
                .retain(|(key, _)| !key.eq_ignore_ascii_case(&name));
            st.effect_headers.push((name, value));
            Ok(Val::UNDEFINED)
        });
        ctx.obj_set_str(object, "upsert", upsert);
        let st = state;
        let remove = ctx.new_local_fn("remove", move |ctx, args| {
            let name = value_text(ctx, args.get(0));
            let mut st = st.borrow_mut();
            st.request
                .headers
                .retain(|(key, _)| !key.eq_ignore_ascii_case(&name));
            st.effect_headers
                .retain(|(key, _)| !key.eq_ignore_ascii_case(&name));
            Ok(Val::UNDEFINED)
        });
        ctx.obj_set_str(object, "remove", remove);
    }
    object
}

fn make_response_object(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    state: Rc<RefCell<ScriptState>>,
) -> Val {
    let response = state.borrow().response.clone().unwrap_or_default();
    let object = ctx.new_object(8);
    ctx.obj_set_str(object, "code", Val::Num(f64::from(response.status)));
    let status_val = ctx.new_str(&response.reason);
    ctx.obj_set_str(object, "status", status_val);
    ctx.obj_set_str(
        object,
        "responseTime",
        Val::Num(response.duration_ms as f64),
    );
    let headers = make_headers_api(ctx, state.clone(), true);
    ctx.obj_set_str(object, "headers", headers);
    let st = state.clone();
    let text_fn = ctx.new_local_fn("text", move |ctx, _args| {
        let body = st
            .borrow()
            .response
            .as_ref()
            .map(|response| response.body.clone())
            .unwrap_or_default();
        Ok(ctx.new_str(&body))
    });
    ctx.obj_set_str(object, "text", text_fn);
    let st = state;
    let json_fn = ctx.new_local_fn("json", move |ctx, _args| {
        let body = st
            .borrow()
            .response
            .as_ref()
            .map(|response| response.body.clone())
            .unwrap_or_default();
        ctx.parse_json(&body)
    });
    ctx.obj_set_str(object, "json", json_fn);
    object
}

fn make_request_object(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    state: Rc<RefCell<ScriptState>>,
) -> Val {
    let request = state.borrow().request.clone();
    let object = ctx.new_object(6);
    let url_val = ctx.new_str(&request.url);
    let method_val = ctx.new_str(&request.method);
    let body_val = ctx.new_str(&request.body);
    ctx.obj_set_str(object, "url", url_val);
    ctx.obj_set_str(object, "method", method_val);
    ctx.obj_set_str(object, "body", body_val);
    let headers = make_headers_api(ctx, state, false);
    ctx.obj_set_str(object, "headers", headers);
    object
}

fn make_send_request(ctx: &mut rune_psychoscript::HostCtx<'_>) -> Val {
    ctx.new_local_fn("sendRequest", move |ctx, args| {
        let target = args.get(0);
        let (method, url) = if let Some(url) = ctx.as_str(target) {
            ("GET".to_owned(), url)
        } else if ctx.is_plain_object(target) {
            let url_val = ctx.obj_get_str(target, "url").unwrap_or(Val::UNDEFINED);
            let url = if let Some(url) = ctx.as_str(url_val) {
                url
            } else if ctx.is_plain_object(url_val) {
                let raw = ctx.obj_get_str(url_val, "raw").unwrap_or(Val::UNDEFINED);
                ctx.as_str(raw).unwrap_or_default()
            } else {
                String::new()
            };
            let method = ctx
                .obj_get_str(target, "method")
                .and_then(|value| ctx.as_str(value))
                .unwrap_or_else(|| "GET".to_owned());
            (method, url)
        } else {
            return Err(ctx.type_error("pm.sendRequest expects a URL or options object"));
        };
        if url.trim().is_empty() {
            return Err(ctx.error("pm.sendRequest requires a URL"));
        }
        let mut headers: Vec<(String, String)> = Vec::new();
        if ctx.is_plain_object(target)
            && let Some(header_val) = ctx
                .obj_get_str(target, "header")
                .or_else(|| ctx.obj_get_str(target, "headers"))
        {
            if ctx.is_plain_object(header_val) {
                let ctx_ref: &rune_psychoscript::HostCtx<'_> = &*ctx;
                let mut pairs: Vec<(String, String)> = Vec::new();
                ctx_ref.obj_for_each(header_val, |name, value| {
                    pairs.push((name.to_owned(), value_text(ctx_ref, value)));
                });
                headers.extend(pairs);
            } else if ctx.is_array(header_val) {
                let len = ctx.array_len(header_val).unwrap_or(0);
                for index in 0..len {
                    let item = ctx.array_get(header_val, index).unwrap_or(Val::UNDEFINED);
                    let name = ctx
                        .obj_get_str(item, "key")
                        .or_else(|| ctx.obj_get_str(item, "name"))
                        .map(|value| value_text(ctx, value))
                        .unwrap_or_default();
                    let value = ctx
                        .obj_get_str(item, "value")
                        .map(|value| value_text(ctx, value))
                        .unwrap_or_default();
                    if !name.is_empty() {
                        headers.push((name, value));
                    }
                }
            }
        }
        let body = if ctx.is_plain_object(target) {
            let body_val = ctx.obj_get_str(target, "body").unwrap_or(Val::UNDEFINED);
            if ctx.is_plain_object(body_val) {
                let raw = ctx.obj_get_str(body_val, "raw").unwrap_or(Val::UNDEFINED);
                if raw.is_nullish() {
                    String::new()
                } else {
                    value_text(ctx, raw)
                }
            } else if body_val.is_nullish() {
                String::new()
            } else {
                value_text(ctx, body_val)
            }
        } else {
            String::new()
        };
        let method = http::Method::from_bytes(method.trim().to_ascii_uppercase().as_bytes())
            .unwrap_or(http::Method::GET);
        let compiled = CompiledRequest {
            method,
            url,
            headers,
            body: body.into_bytes(),
            strip_on_redirect: Vec::new(),
        };
        let outcome = execute_http(
            compiled,
            AppSettings::default(),
            tokio_util::sync::CancellationToken::new(),
            None,
        )
        .map_err(|err| ctx.error(&format!("pm.sendRequest failed: {err}")))?;
        let response = outcome.response;
        let body = response.body_for_processing();
        if let Some(path) = &response.body_file {
            fs::remove_file(path).ok();
        }
        let info = ScriptResponseInfo {
            status: response.status,
            reason: response.reason.clone(),
            body,
            headers: response.headers.clone(),
            duration_ms: response.duration_ms,
        };
        let temp_state = Rc::new(RefCell::new(ScriptState {
            response: Some(info),
            ..ScriptState::default()
        }));
        let response_object = make_response_object(ctx, temp_state);
        if ctx.is_fn(args.get(1)) {
            ctx.call_fn_val(args.get(1), Val::UNDEFINED, &[Val::Null, response_object])?;
            Ok(Val::UNDEFINED)
        } else {
            Ok(response_object)
        }
    })
}

fn install_pm_api(
    ctx: &mut rune_psychoscript::HostCtx<'_>,
    state: Rc<RefCell<ScriptState>>,
    with_response: bool,
) {
    let st = state.clone();
    let set_header = ctx.new_local_fn("setHeader", move |ctx, args| {
        if args.len() < 2 {
            return Err(ctx.type_error("setHeader(name, value) expects two arguments"));
        }
        match (ctx.as_str(args.get(0)), script_value(ctx, args.get(1))) {
            (Some(name), Some(value)) => {
                st.borrow_mut().effect_headers.push((name, value));
                Ok(Val::UNDEFINED)
            }
            _ => Err(ctx.type_error("setHeader(name, value) expects a string name and a value")),
        }
    });
    ctx.set_global("setHeader", set_header);

    let st = state.clone();
    let set_query = ctx.new_local_fn("setQuery", move |ctx, args| {
        if args.len() < 2 {
            return Err(ctx.type_error("setQuery(name, value) expects two arguments"));
        }
        match (ctx.as_str(args.get(0)), script_value(ctx, args.get(1))) {
            (Some(name), Some(value)) => {
                st.borrow_mut().effect_query.push((name, value));
                Ok(Val::UNDEFINED)
            }
            _ => Err(ctx.type_error("setQuery(name, value) expects a string name and a value")),
        }
    });
    ctx.set_global("setQuery", set_query);

    let st = state.clone();
    let get_env = ctx.new_local_fn("getEnv", move |ctx, args| {
        let key = ctx.as_str(args.get(0));
        Ok(key
            .and_then(|key| st.borrow().scopes.get(&key).map(str::to_owned))
            .map(|value| ctx.new_str(&value))
            .unwrap_or(Val::UNDEFINED))
    });
    ctx.set_global("getEnv", get_env);

    let pm = ctx.new_object(16);

    let st = state.clone();
    let pm_assert = ctx.new_local_fn("assert", move |ctx, args| {
        if args.len() < 2 {
            return Err(ctx.type_error("assert(condition, name) expects two arguments"));
        }
        let condition = args.get(0).as_bool().unwrap_or(false);
        let name = ctx
            .as_str(args.get(1))
            .map(|s| s.to_owned())
            .unwrap_or_else(|| "unnamed test".to_owned());
        st.borrow_mut().tests.push(crate::state::draft::TestResult {
            name,
            passed: condition,
            error: if condition {
                None
            } else {
                Some("assertion failed".to_owned())
            },
        });
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(pm, "assert", pm_assert);

    let st = state.clone();
    let pm_test = ctx.new_local_fn("test", move |ctx, args| {
        let name = ctx
            .as_str(args.get(0))
            .unwrap_or_else(|| "unnamed test".to_owned());
        let callback = args.get(1);
        let outcome = if ctx.is_fn(callback) {
            ctx.call_fn_val(callback, Val::UNDEFINED, &[])
        } else {
            Err(ctx.type_error("pm.test(name, fn) expects a function"))
        };
        let result = match outcome {
            Ok(_) => crate::state::draft::TestResult {
                name,
                passed: true,
                error: None,
            },
            Err(error) => crate::state::draft::TestResult {
                name,
                passed: false,
                error: Some(ctx.format_val(error)),
            },
        };
        st.borrow_mut().tests.push(result);
        Ok(Val::UNDEFINED)
    });
    ctx.obj_set_str(pm, "test", pm_test);

    let pm_expect = ctx.new_local_fn("expect", |ctx, args| {
        Ok(make_assertion(ctx, args.get(0), false))
    });
    ctx.obj_set_str(pm, "expect", pm_expect);

    let env_api = make_scope_api(ctx, state.clone(), VariableScope::Environment, false);
    ctx.obj_set_str(pm, "environment", env_api);
    let collection_api = make_scope_api(ctx, state.clone(), VariableScope::Collection, false);
    ctx.obj_set_str(pm, "collectionVariables", collection_api);
    let globals_api = make_scope_api(ctx, state.clone(), VariableScope::Global, false);
    ctx.obj_set_str(pm, "globals", globals_api);
    let variables_api = make_scope_api(ctx, state.clone(), VariableScope::Local, true);
    ctx.obj_set_str(pm, "variables", variables_api);

    let request_obj = make_request_object(ctx, state.clone());
    ctx.obj_set_str(pm, "request", request_obj);
    if with_response {
        let response_obj = make_response_object(ctx, state.clone());
        ctx.obj_set_str(pm, "response", response_obj);
        if let Some(response) = state.borrow().response.clone() {
            let code = ctx.new_str(&response.status.to_string());
            let reason = ctx.new_str(&response.reason);
            let body = ctx.new_str(&response.body);
            ctx.set_global("pm_response_status_code", code);
            ctx.set_global("pm_response_status_reason", reason);
            ctx.set_global("pm_response_body", body);
            let headers = ctx.new_object(response.headers.len());
            for (name, value) in &response.headers {
                let val = ctx.new_str(value);
                ctx.obj_set_str(headers, name, val);
            }
            ctx.set_global("pm_response_headers", headers);
        }
    }

    let send_request = make_send_request(ctx);
    ctx.obj_set_str(pm, "sendRequest", send_request);

    ctx.set_global("pm", pm);
}

fn run_script_source(
    source: &str,
    script_name: &str,
    state: Rc<RefCell<ScriptState>>,
    with_response: bool,
    logs: Rc<RefCell<Vec<String>>>,
) -> Result<(), String> {
    let log_sink = logs;
    let options = ScriptOptions::new()
        .with_ui(false)
        .time_limit(SCRIPT_TIME_LIMIT)
        .memory_limit(SCRIPT_MEMORY_LIMIT)
        .on_log(move |level, message| {
            log_sink.borrow_mut().push(format!("[{level:?}] {message}"));
        })
        .setup(move |host| {
            let ctx = host.ctx();
            install_pm_api(ctx, state.clone(), with_response);
            Ok(())
        });
    let wrapped = format!("module.exports = {{ run() {{\n{source}\n}} }};");
    let script = Script::with_options(script_name, Sources::single(wrapped), options);
    if let Some(error) = script.error() {
        return Err(error.message);
    }
    let module = script
        .module()
        .ok_or_else(|| "script module failed to load".to_owned())?;
    let run = script
        .with_ctx(|ctx| module.get_fn(ctx, "run"))
        .flatten()
        .ok_or_else(|| "script has no run() function".to_owned())?;
    script
        .eval_fn(&run, &[])
        .map(|_| ())
        .map_err(|error| error.message)
}

/// Runs pre-request scripts with Postman-style pm.* API and layered variable scopes.
pub(crate) fn run_pre_request_script_with(
    source: &str,
    scopes: &VariableScopes,
    request: &ScriptRequestInfo,
) -> Result<(ScriptEffects, VariableScopes, Vec<VariableMutation>), String> {
    let state = Rc::new(RefCell::new(ScriptState {
        scopes: scopes.clone(),
        request: request.clone(),
        ..ScriptState::default()
    }));
    let logs = Rc::new(RefCell::new(Vec::new()));
    run_script_source(
        source,
        "apicraft-pre-request",
        state.clone(),
        false,
        logs.clone(),
    )?;
    let st = state.borrow();
    let effects = ScriptEffects {
        headers: st.effect_headers.clone(),
        query: st.effect_query.clone(),
        logs: logs.borrow().clone(),
        variable_writes: st.writes.clone(),
    };
    Ok((effects, st.scopes.clone(), st.writes.clone()))
}

/// Backwards-compatible pre-request entry point using env vars as the environment scope.
#[allow(dead_code)]
pub(crate) fn run_pre_request_script(
    source: &str,
    env_vars: &[(String, String)],
) -> Result<ScriptEffects, String> {
    let scopes = VariableScopes::from_effective(env_vars);
    let (effects, _, _) =
        run_pre_request_script_with(source, &scopes, &ScriptRequestInfo::default())?;
    Ok(effects)
}

/// Runs one post-response script with the pm.* API, returning tests, scopes, writes and logs.
pub(crate) fn run_post_response_script_with(
    source: &str,
    scopes: &VariableScopes,
    request: &ScriptRequestInfo,
    response: &ScriptResponseInfo,
) -> (
    Vec<crate::state::draft::TestResult>,
    VariableScopes,
    Vec<VariableMutation>,
    Vec<String>,
) {
    let state = Rc::new(RefCell::new(ScriptState {
        scopes: scopes.clone(),
        request: request.clone(),
        response: Some(response.clone()),
        ..ScriptState::default()
    }));
    let logs = Rc::new(RefCell::new(Vec::new()));
    if let Err(message) = run_script_source(
        source,
        "apicraft-post-response",
        state.clone(),
        true,
        logs.clone(),
    ) {
        state
            .borrow_mut()
            .tests
            .push(crate::state::draft::TestResult {
                name: "test script error".to_owned(),
                passed: false,
                error: Some(message),
            });
    }
    let st = state.borrow();
    (
        st.tests.clone(),
        st.scopes.clone(),
        st.writes.clone(),
        logs.borrow().clone(),
    )
}

/// Backwards-compatible post-response entry point.
#[allow(dead_code)]
pub(crate) fn run_post_response_script(
    source: &str,
    status_code: u16,
    status_reason: &str,
    body: &str,
    headers: &[(String, String)],
) -> Vec<crate::state::draft::TestResult> {
    let response = ScriptResponseInfo {
        status: status_code,
        reason: status_reason.to_owned(),
        body: body.to_owned(),
        headers: headers.to_vec(),
        duration_ms: 0,
    };
    let (tests, _, _, _) = run_post_response_script_with(
        source,
        &VariableScopes::default(),
        &ScriptRequestInfo::default(),
        &response,
    );
    tests
}

/// Host header/query values keep strings as-is and stringify other non-nullish JS values
/// (numbers, booleans) so `setHeader("X-N", 42)` works naturally.
pub(crate) fn script_value(ctx: &rune_psychoscript::HostCtx<'_>, value: Val) -> Option<String> {
    if let Some(text) = ctx.as_str(value) {
        return Some(text);
    }
    if value.is_nullish() {
        return None;
    }
    Some(ctx.format_val(value))
}

/// Replaces `{{name}}` tokens once per pass with active environment variables or dynamic
/// variables prefixed with `$` (`{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$guid}}`,
/// `{{$randomInt}}`).
pub fn substitute_variables(input: &str, vars: &[(String, String)]) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = after[..end].trim();
        if let Some(dynamic) = dynamic_variable(key) {
            out.push_str(&dynamic);
        } else if let Some((_, value)) = vars.iter().find(|(name, _)| name == key) {
            out.push_str(value);
        } else {
            out.push_str("{{");
            out.push_str(&after[..end]);
            out.push_str("}}");
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Resolves Postman-style dynamic variables (`{{$timestamp}}` etc.).
fn dynamic_variable(key: &str) -> Option<String> {
    match key {
        "$timestamp" => Some(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_default(),
        ),
        "$isoTimestamp" => {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            Some(format_iso_timestamp(secs))
        }
        "$guid" => Some(random_guid()),
        "$randomInt" => Some((next_random_u64() % 1001).to_string()),
        _ => None,
    }
}

fn next_random_u64() -> u64 {
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut z =
        nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((std::process::id() as u64) << 32);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn random_guid() -> String {
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&next_random_u64().to_be_bytes());
    bytes[8..].copy_from_slice(&next_random_u64().to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

/// Formats Unix seconds as an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
fn format_iso_timestamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's days-since-1970 to civil date algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// Splits inline query parameters off a URL, returning the URL without its query string plus
/// decoded `(name, value)` pairs. A fragment is kept at the end of the URL.
pub fn take_query_params_from_url(url: &str) -> (String, Vec<(String, String)>) {
    let Some(query_start) = url.find('?') else {
        return (url.to_owned(), Vec::new());
    };
    let before = &url[..query_start];
    let after = &url[query_start + 1..];
    let (query, fragment) = match after.split_once('#') {
        Some((query, fragment)) => (query, Some(fragment)),
        None => (after, None),
    };
    let mut pairs = Vec::new();
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        pairs.push((decode_query_component(name), decode_query_component(value)));
    }
    let mut base = before.to_owned();
    if let Some(fragment) = fragment {
        base.push('#');
        base.push_str(fragment);
    }
    (base, pairs)
}

fn decode_query_component(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = |b: u8| match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                };
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(hi), Some(lo)) => {
                        out.push((hi << 4) | lo);
                        i += 3;
                    }
                    _ => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn set_header(headers: &mut Vec<(String, String)>, name: String, value: String) {
    if let Some(slot) = headers
        .iter_mut()
        .find(|(key, _)| key.eq_ignore_ascii_case(&name))
    {
        slot.1 = value;
    } else {
        headers.push((name, value));
    }
}

pub(crate) fn append_query(url: &str, pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return url.to_owned();
    }
    // Keep any fragment at the very end; inserting after '#' would send no query at all.
    let (base, fragment) = match url.split_once('#') {
        Some((base, fragment)) => (base, Some(fragment)),
        None => (url, None),
    };
    let mut out = base.to_owned();
    let mut separator = if out.contains('?') {
        if out.ends_with('?') || out.ends_with('&') {
            ""
        } else {
            "&"
        }
    } else {
        "?"
    };
    for (name, value) in pairs {
        out.push_str(separator);
        out.push_str(&encode_query_component(name));
        out.push('=');
        out.push_str(&encode_query_component(value));
        separator = "&";
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

pub(crate) fn encode_query_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        append_query, format_iso_timestamp, resolve_redirect_location, run_post_response_script,
        substitute_variables, take_query_params_from_url,
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn dynamic_variables_resolve_known_tokens_and_leave_unknown_untouched() {
        let out = substitute_variables(
            "ts={{$timestamp}} iso={{$isoTimestamp}} guid={{$guid}} n={{$randomInt}} uuid={{$missing}} env={{name}}",
            &[("name".to_owned(), "alice".to_owned())],
        );
        assert!(out.contains("env=alice"));
        assert!(out.contains("uuid={{$missing}}"));
        let ts_start = out.find("ts=").unwrap() + 3;
        let ts_end = out[ts_start..].find(' ').unwrap() + ts_start;
        let ts: u64 = out[ts_start..ts_end].parse().expect("unix timestamp");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(
            now.abs_diff(ts) <= 2,
            "timestamp within 2s of now: {ts} vs {now}"
        );
        let iso_start = out.find("iso=").unwrap() + 4;
        let iso_end = out[iso_start..].find(' ').unwrap() + iso_start;
        let iso = &out[iso_start..iso_end];
        assert_eq!(iso.len(), 20, "ISO timestamp shape: {iso}");
        assert!(iso.ends_with('Z') && iso.contains('T'), "{iso}");
        let guid_start = out.find("guid=").unwrap() + 5;
        let guid_end = out[guid_start..].find(' ').unwrap() + guid_start;
        let guid = &out[guid_start..guid_end];
        assert_eq!(guid.len(), 36, "GUID shape: {guid}");
        assert_eq!(guid.as_bytes()[14], b'4', "GUID version nibble: {guid}");
        let n_start = out.find("n=").unwrap() + 2;
        let n_end = out[n_start..].find(' ').unwrap() + n_start;
        let n: u32 = out[n_start..n_end].parse().expect("random int");
        assert!(n <= 1000);
        let first = substitute_variables("{{$guid}}", &[]);
        let second = substitute_variables("{{$guid}}", &[]);
        assert_ne!(first, second, "each call generates a fresh GUID");
    }

    #[test]
    fn iso_timestamp_formats_epoch_and_known_dates() {
        assert_eq!(format_iso_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso_timestamp(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn take_query_params_decodes_pairs_and_keeps_fragment() {
        let (base, pairs) =
            take_query_params_from_url("https://api.test/search?q=hello+world&tag=a%2Fb&flag#top");
        assert_eq!(base, "https://api.test/search#top");
        assert_eq!(
            pairs,
            vec![
                ("q".to_owned(), "hello world".to_owned()),
                ("tag".to_owned(), "a/b".to_owned()),
                ("flag".to_owned(), String::new()),
            ]
        );
        assert_eq!(
            take_query_params_from_url("https://api.test/plain"),
            ("https://api.test/plain".to_owned(), Vec::new())
        );
    }

    #[test]
    fn append_query_inserts_before_url_fragment_and_encodes_values() {
        assert_eq!(
            append_query(
                "https://api.test/items#section",
                &[("a".into(), "1".into())]
            ),
            "https://api.test/items?a=1#section"
        );
        assert_eq!(
            append_query(
                "https://api.test/items?q=0#section",
                &[("a b".into(), "1&2".into())]
            ),
            "https://api.test/items?q=0&a%20b=1%262#section"
        );
    }

    #[test]
    fn resolve_redirect_normalizes_dot_segments() {
        let base: http::Uri = "https://api.test/a/b/c?x=1".parse().unwrap();
        let next = resolve_redirect_location(&base, "../d/./e").unwrap();
        assert_eq!(next.to_string(), "https://api.test/a/d/e");
        let next = resolve_redirect_location(&base, "/a/b/../../z?y=2").unwrap();
        assert_eq!(next.to_string(), "https://api.test/z?y=2");
    }

    #[test]
    fn default_test_script_asserts_status_code() {
        let results = run_post_response_script(
            "pm.assert(pm_response_status_code == \"200\", \"Status code is 200\");\n",
            200,
            "OK",
            "{}",
            &[("content-type".to_owned(), "application/json".to_owned())],
        );
        assert_eq!(
            results.len(),
            1,
            "default example produces one result: {results:?}"
        );
        assert!(results[0].passed, "default example passes: {results:?}");
        assert_eq!(results[0].name, "Status code is 200");
    }
}
