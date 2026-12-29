//! cURL command-line import and generation.
//!
//! Supports the common subset of `curl(1)` flags used when copying requests from a browser or
//! terminal: method, URL, headers, plain-text/`--json` bodies, `-F` multipart forms, `-u` basic
//! auth, `-G`, `-I`, `-A`.
//! Unsupported flags produce an explicit error instead of silently dropping data.

use std::path::PathBuf;

use crate::state::{BodyType, KvPair, MethodChoice, RequestSpec, http::encode_query_component};
use crate::util::base64_encode;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CurlRequest {
    pub method: Option<MethodChoice>,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub query_params: Vec<(String, String)>,
    pub body_type: BodyType,
    pub body: String,
    /// Fields parsed from `-F` / `--form` (multipart/form-data).
    pub form_params: Vec<KvPair>,
}

/// Derives a short display name for a parsed cURL command.
pub fn request_name(cmd: &CurlRequest) -> String {
    let url = cmd.url.trim();
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let without_query = rest.split(['?', '#']).next().unwrap_or(rest);
    let label = without_query
        .split('/')
        .rfind(|part| !part.is_empty())
        .unwrap_or("Imported cURL");
    format!("{} {label}", cmd.method.unwrap_or_default().label())
}

/// Parses a shell-style cURL command into a request.
pub fn parse(command: &str) -> Result<CurlRequest, String> {
    let mut tokens = tokenize(command)?;
    if tokens
        .first()
        .is_some_and(|token| token == "curl" || token == "curl.exe")
    {
        tokens.remove(0);
    }
    let mut out = CurlRequest::default();
    let mut data_parts: Vec<String> = Vec::new();
    let mut force_get = false;
    let mut saw_json = false;
    let mut url_encoded_pairs: Vec<(String, String)> = Vec::new();
    let mut iter = tokens.into_iter().peekable();
    let mut end_of_options = false;

    while let Some(token) = iter.next() {
        if end_of_options || !token.starts_with('-') || token == "-" {
            if out.url.is_empty() {
                out.url = token;
            } else {
                return Err(format!("Unexpected extra URL argument: {token}"));
            }
            continue;
        }
        if token == "--" {
            end_of_options = true;
            continue;
        }
        let (flag, inline_value) = match token.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (token.as_str(), None),
        };
        // Boolean flags do not consume the next token.
        let consumes_value = matches!(
            flag,
            "-X" | "--request"
                | "-H"
                | "--header"
                | "-d"
                | "--data"
                | "--data-raw"
                | "--data-binary"
                | "--data-ascii"
                | "--data-urlencode"
                | "--json"
                | "-F"
                | "--form"
                | "-u"
                | "--user"
                | "-A"
                | "--user-agent"
                | "-e"
                | "--referer"
                | "-b"
                | "--cookie"
                | "--url"
                | "-m"
                | "--max-time"
                | "--connect-timeout"
        );
        let value = match inline_value {
            Some(value) => Some(value),
            None if consumes_value => Some(
                iter.next()
                    .ok_or_else(|| format!("Missing value for {flag}"))?,
            ),
            None => None,
        };

        match flag {
            "-X" | "--request" => {
                let label = value.expect("checked above");
                out.method = Some(
                    MethodChoice::from_label(&label)
                        .ok_or_else(|| format!("Unsupported HTTP method: {label}"))?,
                );
            }
            "-H" | "--header" => {
                let header = value.expect("checked above");
                let (name, val) = header
                    .split_once(':')
                    .ok_or_else(|| format!("Invalid header (expected 'Name: value'): {header}"))?;
                if name.trim().is_empty() {
                    return Err(format!("Invalid header name: {header}"));
                }
                out.headers
                    .push((name.trim().to_owned(), val.trim().to_owned()));
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" => {
                data_parts.push(value.expect("checked above"));
            }
            "--data-urlencode" => {
                let encoded = value.expect("checked above");
                if let Some((name, val)) = encoded.split_once('=') {
                    url_encoded_pairs.push((name.to_owned(), val.to_owned()));
                } else {
                    url_encoded_pairs.push((String::new(), encoded));
                }
            }
            "--json" => {
                data_parts.push(value.expect("checked above"));
                saw_json = true;
            }
            "-F" | "--form" => {
                let field = value.expect("checked above");
                out.form_params.push(parse_form_field(&field));
                out.body_type = BodyType::MultipartForm;
            }
            "-u" | "--user" => {
                let credentials = value.expect("checked above");
                out.headers.push((
                    "Authorization".to_owned(),
                    format!("Basic {}", base64_encode(credentials.as_bytes())),
                ));
            }
            "-A" | "--user-agent" => out
                .headers
                .push(("User-Agent".to_owned(), value.expect("checked above"))),
            "-e" | "--referer" => out
                .headers
                .push(("Referer".to_owned(), value.expect("checked above"))),
            "-b" | "--cookie" => out
                .headers
                .push(("Cookie".to_owned(), value.expect("checked above"))),
            "--url" => {
                out.url = value.expect("checked above");
            }
            "-G" | "--get" => force_get = true,
            "-I" | "--head" => out.method = Some(MethodChoice::Head),
            "-k" | "--insecure" | "-L" | "--location" | "-s" | "--silent" | "-S"
            | "--show-error" | "-v" | "--verbose" | "-i" | "--include" | "--compressed" | "-#"
            | "--progress-bar" | "-m" | "--max-time" | "--connect-timeout" => {}
            other => {
                return Err(format!("Unsupported cURL option: {other}"));
            }
        }
    }

    if saw_json
        && !out
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        out.headers
            .push(("Content-Type".to_owned(), "application/json".to_owned()));
    }
    if force_get {
        out.method = Some(MethodChoice::Get);
        out.body.clear();
        let mut query = url_encoded_pairs;
        for part in data_parts
            .join("&")
            .split('&')
            .filter(|part| !part.is_empty())
        {
            if let Some((name, value)) = part.split_once('=') {
                query.push((name.to_owned(), value.to_owned()));
            } else {
                query.push((part.to_owned(), String::new()));
            }
        }
        if !query.is_empty() {
            out.query_params = query;
        }
    } else {
        if !url_encoded_pairs.is_empty() {
            let body = url_encoded_pairs
                .iter()
                .map(|(name, value)| {
                    let encoded = encode_query_component(value);
                    if name.is_empty() {
                        encoded
                    } else {
                        format!("{}={encoded}", encode_query_component(name))
                    }
                })
                .collect::<Vec<_>>()
                .join("&");
            data_parts.push(body);
            out.body_type = BodyType::UrlEncoded;
        } else if saw_json {
            out.body_type = BodyType::Json;
        } else if !data_parts.is_empty() {
            out.body_type = BodyType::RawText;
        }
        out.body = data_parts.join("&");
        if !out.form_params.is_empty() {
            out.body.clear();
        }
        if out.method.is_none() && (!out.body.is_empty() || !out.form_params.is_empty()) {
            out.method = Some(MethodChoice::Post);
        }
    }

    if out.url.trim().is_empty() {
        return Err("No URL found in cURL command.".to_owned());
    }
    Ok(out)
}

/// Parses one `-F name=value` field, including `@path` file uploads and `;filename=`/`;type=`.
fn parse_form_field(field: &str) -> KvPair {
    let Some((name, raw)) = field.split_once('=') else {
        return KvPair::new(field.trim(), "");
    };
    let name = name.trim().to_owned();
    if let Some(file_spec) = raw.strip_prefix('@') {
        let (path, attrs) = match file_spec.split_once(';') {
            Some((path, attrs)) => (path, Some(attrs)),
            None => (file_spec, None),
        };
        let mut pair = KvPair::new(name, "");
        pair.is_file = true;
        pair.file_path = Some(PathBuf::from(path));
        if let Some(attrs) = attrs {
            for attr in attrs.split(';') {
                if let Some((key, val)) = attr.trim().split_once('=') {
                    match key.trim() {
                        "filename" => pair.file_name = Some(val.trim().to_owned()),
                        "type" => pair.file_content_type = Some(val.trim().to_owned()),
                        _ => {}
                    }
                }
            }
        }
        return pair;
    }
    if let Some(path) = raw.strip_prefix('<') {
        let contents = std::fs::read_to_string(path).unwrap_or_default();
        return KvPair::new(name, contents);
    }
    KvPair::new(name, raw.to_owned())
}

/// Generates a POSIX-shell-quoted cURL command from the canonical request spec.
///
/// Uses the same compilation pipeline as sending, so auth, body types, form parameters and
/// environment variables are reflected in the exported command.
pub fn generate(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let head =
        spec.resolve_headers_and_url(vars, None)
            .unwrap_or(crate::state::spec::ResolvedHead {
                headers: Vec::new(),
                url: crate::state::http::substitute_variables(&spec.url, vars),
                effects: None,
            });
    let mut headers = head.headers;
    let is_multipart = spec.body_sends() && spec.body_type == BodyType::MultipartForm;
    if is_multipart {
        // curl -F generates its own multipart Content-Type with the boundary.
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
    } else if spec.body_sends()
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        if let Some(content_type) = spec.body_type.content_type() {
            headers.push(("Content-Type".to_owned(), content_type.to_owned()));
        } else if spec.method.sends_body() {
            headers.push((
                "Content-Type".to_owned(),
                "text/plain; charset=utf-8".to_owned(),
            ));
        }
    }
    let url = &head.url;
    let mut parts = vec![
        "curl".to_owned(),
        "-X".to_owned(),
        spec.method.label().to_owned(),
    ];
    for (name, value) in &headers {
        parts.push("-H".to_owned());
        parts.push(quote(&format!("{name}: {value}")));
    }
    if is_multipart {
        for param in spec.params.iter().filter(|p| p.is_named()) {
            let name = crate::state::http::substitute_variables(param.name.trim(), vars);
            let value = if param.is_file {
                match &param.file_path {
                    Some(path) => {
                        let mut value = format!("@{}", path.display());
                        if let Some(file_name) = &param.file_name {
                            let file_name =
                                crate::state::http::substitute_variables(file_name, vars);
                            value.push_str(&format!(";filename={file_name}"));
                        }
                        if let Some(content_type) = &param.file_content_type {
                            let content_type =
                                crate::state::http::substitute_variables(content_type, vars);
                            value.push_str(&format!(";type={content_type}"));
                        }
                        value
                    }
                    None => String::new(),
                }
            } else {
                crate::state::http::substitute_variables(&param.value, vars)
            };
            parts.push("-F".to_owned());
            parts.push(quote(&format!("{name}={value}")));
        }
    } else if let Ok(compiled) = spec.compile(vars, None)
        && !compiled.body.is_empty()
    {
        parts.push("--data-raw".to_owned());
        parts.push(quote(&String::from_utf8_lossy(&compiled.body)));
    }
    parts.push(quote(url));
    parts.join(" ")
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Splits a shell-like command line into arguments, supporting single/double quotes, backslash
/// escapes and `\`+newline continuations.
fn tokenize(input: &str) -> Result<Vec<String>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
    let mut index = 0;

    while index < chars.len() {
        let ch = chars[index];
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    current.push(ch);
                }
                index += 1;
            }
            Some('"') => match ch {
                '"' => {
                    quote = None;
                    index += 1;
                }
                '\\' if index + 1 < chars.len() => {
                    let next = chars[index + 1];
                    match next {
                        '\\' | '"' | '$' | '`' => current.push(next),
                        'n' => current.push('\n'),
                        'r' => current.push('\r'),
                        't' => current.push('\t'),
                        _ => {
                            current.push('\\');
                            current.push(next);
                        }
                    }
                    index += 2;
                }
                _ => {
                    current.push(ch);
                    index += 1;
                }
            },
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    has_token = true;
                    index += 1;
                }
                '\\' if index + 1 < chars.len() => {
                    let next = chars[index + 1];
                    if next == '\n' {
                        index += 2;
                    } else if next == '\r' && index + 2 < chars.len() && chars[index + 2] == '\n' {
                        index += 3;
                    } else {
                        current.push(next);
                        has_token = true;
                        index += 2;
                    }
                }
                c if c.is_whitespace() => {
                    if has_token {
                        tokens.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                    index += 1;
                }
                _ => {
                    current.push(ch);
                    has_token = true;
                    index += 1;
                }
            },
            Some(_) => unreachable!("only single and double quotes are tracked"),
        }
    }
    if quote.is_some() {
        return Err("Unterminated quote in cURL command.".to_owned());
    }
    if has_token {
        tokens.push(current);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::http::append_query;
    use rune::TextEdit;

    #[test]
    fn parses_quoted_headers_and_json_body() {
        let parsed = parse(
            r#"curl -X POST 'http://127.0.0.1:8787/echo' \
  -H 'Content-Type: application/json' \
  -H "X-Token: it's a test" \
  --json '{"name":"apicraft"}'"#,
        )
        .expect("parse curl");
        assert_eq!(parsed.method, Some(MethodChoice::Post));
        assert_eq!(parsed.url, "http://127.0.0.1:8787/echo");
        assert_eq!(
            parsed.headers,
            vec![
                ("Content-Type".into(), "application/json".into()),
                ("X-Token".into(), "it's a test".into()),
            ]
        );
        assert_eq!(parsed.body, r#"{"name":"apicraft"}"#);
    }

    #[test]
    fn infers_post_from_data_and_get_from_quadruple_g() {
        let parsed = parse("curl -d 'a=1' http://example.com/api").expect("parse data");
        assert_eq!(parsed.method, Some(MethodChoice::Post));
        assert_eq!(parsed.body, "a=1");

        let get = parse("curl -G -d 'q=hello world' http://example.com/search").expect("parse -G");
        assert_eq!(get.method, Some(MethodChoice::Get));
        assert_eq!(
            append_query(&get.url, &get.query_params),
            "http://example.com/search?q=hello%20world"
        );
        assert_eq!(
            get.query_params,
            vec![("q".to_owned(), "hello world".to_owned())]
        );
        assert!(get.body.is_empty());
    }

    #[test]
    fn basic_auth_and_head_are_supported() {
        let parsed = parse("curl -I -u user:pass http://example.com").expect("parse auth");
        assert_eq!(parsed.method, Some(MethodChoice::Head));
        assert_eq!(
            parsed.headers,
            vec![("Authorization".into(), "Basic dXNlcjpwYXNz".into())]
        );
    }

    #[test]
    fn rejects_unknown_options_and_unsupported_methods() {
        assert!(parse("curl --resolve example.com:443:127.0.0.1 http://example.com").is_err());
        let form = parse("curl --form a=b http://example.com").expect("--form is supported");
        assert_eq!(form.body_type, BodyType::MultipartForm);
        assert_eq!(form.form_params[0].name, "a");
        assert_eq!(form.form_params[0].value, "b");
        assert_eq!(
            parse("curl -X PATCH http://example.com")
                .expect("PATCH is supported")
                .method,
            Some(MethodChoice::Patch)
        );
        assert!(parse("curl -X POST").is_err());
    }

    #[test]
    fn request_name_uses_method_and_url_tail() {
        let post = parse("curl -X POST 'https://example.com/v1/users/' -d '{}'").unwrap();
        assert_eq!(request_name(&post), "POST users");
        let get = parse("curl '{{base_url}}/echo?x=1'").unwrap();
        assert_eq!(request_name(&get), "GET echo");
        let host_only = parse("curl https://api.example.com").unwrap();
        assert_eq!(request_name(&host_only), "GET api.example.com");
    }

    #[test]
    fn multipart_form_flags_roundtrip_through_generate_and_parse() {
        let parsed = parse(
            "curl -F 'user=alice' -F 'avatar=@/tmp/a.png;filename=pic.png;type=image/png' http://example.com/upload",
        )
        .expect("parse multipart curl");
        assert_eq!(parsed.body_type, BodyType::MultipartForm);
        assert_eq!(parsed.method, Some(MethodChoice::Post));
        assert_eq!(parsed.form_params.len(), 2);
        assert!(!parsed.form_params[0].is_file);
        assert_eq!(parsed.form_params[0].value, "alice");
        assert!(parsed.form_params[1].is_file);
        assert_eq!(parsed.form_params[1].file_name.as_deref(), Some("pic.png"));
        assert_eq!(
            parsed.form_params[1].file_content_type.as_deref(),
            Some("image/png")
        );

        let mut draft = crate::state::RequestDraft::new("upload", None);
        draft.method = MethodChoice::Post;
        draft.url = rune::TextEdit::new("http://example.com/upload");
        draft.body_type = BodyType::MultipartForm;
        let file = KvPair {
            name: "avatar".to_owned(),
            is_file: true,
            file_path: Some(std::path::PathBuf::from("/tmp/a.png")),
            file_content_type: Some("image/png".to_owned()),
            ..KvPair::default()
        };
        draft.params = vec![crate::state::HeaderRow::new("user", "alice"), file.into()];
        let exported = generate(&draft.to_spec(), &[]);
        let reimported = parse(&exported).expect("re-import generated curl");
        assert_eq!(reimported.body_type, BodyType::MultipartForm);
        assert_eq!(reimported.form_params.len(), 2);
        assert!(reimported.form_params[1].is_file);
        assert_eq!(
            reimported.form_params[1].file_content_type.as_deref(),
            Some("image/png")
        );
    }

    #[test]
    fn generated_command_roundtrips() {
        let mut draft = crate::state::RequestDraft::new("Roundtrip", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("http://127.0.0.1:8787/echo");
        draft.set_headers(&[("X-One", "it's ok")]);
        draft.body = TextEdit::new("line1\nline2");
        let cmd = generate(&draft.to_spec(), &[]);
        assert!(cmd.contains("it'\\''s ok"));
        let parsed = parse(&cmd).expect("parse generated command");
        assert_eq!(parsed.method, Some(MethodChoice::Post));
        assert_eq!(parsed.url, draft.url.text);
        assert_eq!(parsed.body, draft.body.text);
        assert_eq!(
            parsed.headers,
            vec![
                ("X-One".into(), "it's ok".into()),
                ("Content-Type".into(), "text/plain; charset=utf-8".into()),
            ]
        );
    }
}
