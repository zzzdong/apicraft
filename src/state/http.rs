//! Async HTTP execution on tokio + hyper, streaming large bodies to disk, plus sandboxed
//! pre-request scripts and value substitution.

use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use http_body::Body as _;
use http_body_util::Full;
use rune_psychoscript::{Script, ScriptOptions, Sources, Val};
use tokio_util::sync::CancellationToken;

use crate::state::{
    AppSettings, HeaderRow, MAX_PREVIEW_BYTES, ResponseView, SCRIPT_MEMORY_LIMIT,
    SCRIPT_TIME_LIMIT, ScriptEffects,
};

static RESPONSE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum number of automatic redirect hops before returning the 3xx response as-is.
const MAX_REDIRECTS: usize = 10;

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Resolves a `Location` header value against the base request URI. Absolute URIs are used as-is;
/// path-absolute and relative references are resolved against the base scheme, host and path.
fn resolve_redirect_location(base: &http::Uri, location: &str) -> Option<http::Uri> {
    let location = location.trim();
    if location.is_empty() {
        return None;
    }
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.parse::<http::Uri>().ok();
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
        return format!("{scheme}://{auth}/{path}").parse::<http::Uri>().ok();
    } else if location.starts_with('/') {
        location.to_owned()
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
    format!("{scheme}://{authority}{path}").parse::<http::Uri>().ok()
}

/// Runs one request inside the shared tokio runtime; cancels cleanly on `cancel` or timeout.
pub(crate) fn execute_http(
    method: http::Method,
    url: String,
    headers: Vec<(String, String)>,
    body: String,
    settings: AppSettings,
    cancel: CancellationToken,
) -> Result<ResponseView, String> {
    crate::net::runtime().block_on(async move {
        let start = std::time::Instant::now();
        let mut method = method;
        let mut url = url;
        let mut headers = headers;
        let mut body = body;

        let client = crate::net::client::build_client(&settings)?;
        let deadline = tokio::time::Instant::now() + settings.request_timeout();

        let mut followed = 0usize;
        let response = loop {
            let uri: http::Uri = url
                .parse()
                .map_err(|err| format!("Invalid request URL '{url}': {err}"))?;
            if !matches!(uri.scheme(), Some(s) if s == &http::uri::Scheme::HTTP || s == &http::uri::Scheme::HTTPS)
                || uri.host().is_none()
            {
                return Err("Only http:// and https:// URLs are supported.".to_owned());
            }

            let mut builder = http::Request::builder().method(method.clone()).uri(uri.clone());
            for (name, value) in &headers {
                builder = builder.header(
                    http::header::HeaderName::try_from(name.as_str())
                        .map_err(|err| format!("Invalid header name '{name}': {err}"))?,
                    http::header::HeaderValue::from_str(value)
                        .map_err(|err| format!("Invalid header value for '{name}': {err}"))?,
                );
            }
            let request = builder
                .body(Full::new(Bytes::from(body.clone())))
                .map_err(|err| format!("Invalid request: {err}"))?;

            let response = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err("Request cancelled".to_owned()),
                result = tokio::time::timeout_at(deadline, client.request(request)) => {
                    result.map_err(|_| "Request timed out".to_owned())?
                        .map_err(|err| format!("HTTP request failed: {err}"))?
                }
            };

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
                // RFC 7231 §6.4: 301/302/303 switch to GET and drop the body;
                // 307/308 preserve the method and body. Never leak credentials across origins.
                let status_code = status.as_u16();
                let same_origin = uri.host() == next_uri.host()
                    && uri.port_u16() == next_uri.port_u16()
                    && uri.scheme() == next_uri.scheme();
                if (301..=303).contains(&status_code) {
                    method = http::Method::GET;
                    body = String::new();
                    headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
                }
                if !same_origin {
                    headers.retain(|(name, _)| {
                        !name.eq_ignore_ascii_case("authorization")
                            && !name.eq_ignore_ascii_case("cookie")
                    });
                }
                url = next_uri.to_string();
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
                        writer
                            .write_all(&buffered)
                            .map_err(|err| format!("Could not write response file: {err}"))?;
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
                Some(writer) => writer
                    .write_all(&chunk)
                    .map_err(|err| format!("Could not write response file: {err}"))?,
                None => {
                    let take = chunk.len().min(MAX_PREVIEW_BYTES.saturating_sub(preview.len()));
                    preview.extend_from_slice(&chunk[..take]);
                    buffered.extend_from_slice(&chunk);
                }
            }
        }
        if let Some(mut writer) = file {
            writer
                .flush()
                .map_err(|err| format!("Could not flush response file: {err}"))?;
        }
        Ok(ResponseView {
            status,
            reason,
            body: String::from_utf8_lossy(&preview).into_owned(),
            bytes_received: total,
            body_file,
            headers: response_headers,
            duration_ms: start.elapsed().as_millis() as u64,
            test_results: vec![],
        })
    })
}

fn drop_file(file: &mut Option<BufWriter<File>>, path: &Option<PathBuf>) {
    *file = None;
    if let Some(path) = path {
        fs::remove_file(path).ok();
    }
}

fn temp_response_path() -> PathBuf {
    let dir = std::env::temp_dir().join("apicraft-responses");
    fs::create_dir_all(&dir).ok();
    let seq = RESPONSE_SEQ.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("response-{}-{seq}.bin", std::process::id()))
}

/// Runs the user's pre-request script synchronously in a fresh sandboxed PsychoScript VM.
pub(crate) fn run_pre_request_script(
    source: &str,
    env_vars: &[(String, String)],
) -> Result<ScriptEffects, String> {
    let headers = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
    let query = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
    let logs = Rc::new(RefCell::new(Vec::<String>::new()));

    let header_sink = Rc::clone(&headers);
    let query_sink = Rc::clone(&query);
    let log_sink = Rc::clone(&logs);
    let env_snapshot = env_vars.to_vec();

    let options =
        ScriptOptions::new()
            .with_ui(false)
            .time_limit(SCRIPT_TIME_LIMIT)
            .memory_limit(SCRIPT_MEMORY_LIMIT)
            .on_log(move |level, message| {
                log_sink.borrow_mut().push(format!("[{level:?}] {message}"));
            })
            .setup(move |host| {
                let headers = Rc::clone(&header_sink);
                let set_header = host.ctx().new_local_fn("setHeader", move |ctx, args| {
                    if args.len() < 2 {
                        return Err(ctx.type_error("setHeader(name, value) expects two arguments"));
                    }
                    match (ctx.as_str(args.get(0)), script_value(ctx, args.get(1))) {
                        (Some(name), Some(value)) => {
                            headers.borrow_mut().push((name, value));
                            Ok(Val::UNDEFINED)
                        }
                        _ => Err(ctx.type_error(
                            "setHeader(name, value) expects a string name and a value",
                        )),
                    }
                });
                host.global("setHeader", set_header);

                let query = Rc::clone(&query_sink);
                let set_query = host.ctx().new_local_fn("setQuery", move |ctx, args| {
                    if args.len() < 2 {
                        return Err(ctx.type_error("setQuery(name, value) expects two arguments"));
                    }
                    match (ctx.as_str(args.get(0)), script_value(ctx, args.get(1))) {
                        (Some(name), Some(value)) => {
                            query.borrow_mut().push((name, value));
                            Ok(Val::UNDEFINED)
                        }
                        _ => Err(ctx
                            .type_error("setQuery(name, value) expects a string name and a value")),
                    }
                });
                host.global("setQuery", set_query);

                let env = env_snapshot.clone();
                let get_env = host.ctx().new_local_fn("getEnv", move |ctx, args| {
                    let key = ctx.as_str(args.get(0));
                    match key.and_then(|key| env.iter().find(|(name, _)| name == &key)) {
                        Some((_, value)) => Ok(ctx.new_str(value)),
                        None => Ok(Val::UNDEFINED),
                    }
                });
                host.global("getEnv", get_env);
                Ok(())
            });

    let wrapped = format!("module.exports = {{ run() {{\n{source}\n}} }};");
    let script = Script::with_options("apicraft-pre-request", Sources::single(wrapped), options);
    if let Some(error) = script.error() {
        return Err(error.message);
    }
    let module = script
        .module()
        .ok_or_else(|| "pre-request script module failed to load".to_owned())?;
    let run = script
        .with_ctx(|ctx| module.get_fn(ctx, "run"))
        .flatten()
        .ok_or_else(|| "pre-request script has no run() function".to_owned())?;
    script.eval_fn(&run, &[]).map_err(|error| error.message)?;

    Ok(ScriptEffects {
        headers: headers.borrow().clone(),
        query: query.borrow().clone(),
        logs: logs.borrow().clone(),
    })
}

/// Runs post-response test assertions in a sandboxed PsychoScript VM.
///
/// Exposes response data as globals:
/// `pm_response_status_code`, `pm_response_status_reason`, `pm_response_body`,
/// `pm_response_headers` (object).
/// Exposes `pm.assert(condition, name)` for assertions.
/// Returns a vector of test results.
pub(crate) fn run_post_response_script(
    source: &str,
    status_code: u16,
    status_reason: &str,
    body: &str,
    headers: &[(String, String)],
) -> Vec<crate::state::draft::TestResult> {
    let test_results = Rc::new(RefCell::new(Vec::<crate::state::draft::TestResult>::new()));
    let logs = Rc::new(RefCell::new(Vec::<String>::new()));

    let results_sink = Rc::clone(&test_results);
    let log_sink = Rc::clone(&logs);
    let reason_owned = status_reason.to_owned();
    let body_owned = body.to_owned();
    let headers_owned: Vec<(String, String)> = headers.to_vec();
    let status_code_owned = status_code;

    let options = ScriptOptions::new()
        .with_ui(false)
        .time_limit(SCRIPT_TIME_LIMIT)
        .memory_limit(SCRIPT_MEMORY_LIMIT)
        .on_log(move |level, message| {
            log_sink.borrow_mut().push(format!("[{level:?}] {message}"));
        })
        .setup(move |host| {
            let ctx = host.ctx();

            // Expose response data as globals.
            let status_code_val = ctx.new_str(&status_code_owned.to_string());
            let reason_val = ctx.new_str(&reason_owned);
            let body_val = ctx.new_str(&body_owned);
            ctx.set_global("pm_response_status_code", status_code_val);
            ctx.set_global("pm_response_status_reason", reason_val);
            ctx.set_global("pm_response_body", body_val);

            // Expose headers as an object.
            let headers_obj = ctx.new_object(headers_owned.len());
            for (name, value) in &headers_owned {
                let val = ctx.new_str(value);
                ctx.obj_set_str(headers_obj, name, val);
            }
            ctx.set_global("pm_response_headers", headers_obj);

            // pm.assert(condition, name) - record a test result.
            let results = Rc::clone(&results_sink);
            let pm_assert = ctx.new_local_fn("assert", move |ctx, args| {
                if args.len() < 2 {
                    return Err(ctx.type_error("assert(condition, name) expects two arguments"));
                }
                let condition = args.get(0).as_bool().unwrap_or(false);
                let name = ctx
                    .as_str(args.get(1))
                    .map(|s| s.to_owned())
                    .unwrap_or_else(|| "unnamed test".to_owned());
                results.borrow_mut().push(crate::state::draft::TestResult {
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
            let pm_obj = ctx.new_object(1);
            ctx.obj_set_str(pm_obj, "assert", pm_assert);
            ctx.set_global("pm", pm_obj);
            Ok(())
        });

    let wrapped = format!("module.exports = {{ run() {{\n{source}\n}} }};");
    let script = Script::with_options("apicraft-post-response", Sources::single(wrapped), options);
    if let Some(error) = script.error() {
        return vec![crate::state::draft::TestResult {
            name: "test script load error".to_owned(),
            passed: false,
            error: Some(error.message),
        }];
    }
    let module = match script.module() {
        Some(m) => m,
        None => {
            return vec![crate::state::draft::TestResult {
                name: "test script module error".to_owned(),
                passed: false,
                error: Some("module failed to load".to_owned()),
            }];
        }
    };
    let run = match script.with_ctx(|ctx| module.get_fn(ctx, "run")).flatten() {
        Some(r) => r,
        None => {
            return vec![crate::state::draft::TestResult {
                name: "test script run error".to_owned(),
                passed: false,
                error: Some("no run() function".to_owned()),
            }];
        }
    };
    if let Err(error) = script.eval_fn(&run, &[]) {
        test_results
            .borrow_mut()
            .push(crate::state::draft::TestResult {
                name: "test script error".to_owned(),
                passed: false,
                error: Some(error.message),
            });
    }

    test_results.borrow().clone()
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

/// Replaces `{{name}}` tokens once per pass with active environment variables.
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
        if let Some((_, value)) = vars.iter().find(|(name, _)| name == key) {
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

pub(crate) fn collect_headers(rows: &[HeaderRow]) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|row| {
            let name = row.name.text.trim();
            if name.is_empty() {
                return None;
            }
            Some((name.to_owned(), row.value.text.trim().to_owned()))
        })
        .collect()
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
    let mut out = url.to_owned();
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
    use super::run_post_response_script;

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
