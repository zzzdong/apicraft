//! Raw HTTP/1.1 wire-format message generated from the canonical request spec.

use ::http::Uri;

use crate::state::{
    BodyType, RequestSpec,
    http::{encode_query_component, substitute_variables},
};

use super::{compiled_headers, compiled_url, substituted_params};

fn multipart_body(spec: &RequestSpec, vars: &[(String, String)], boundary: &str) -> String {
    let mut body = String::new();
    for param in &spec.params {
        if !param.is_named() {
            continue;
        }
        let name = substitute_variables(param.name.trim(), vars);
        body.push_str(&format!("--{boundary}\r\n"));
        if param.is_file
            && let Some(path) = &param.file_path
        {
            let file_name = param
                .file_name
                .as_deref()
                .map(|n| substitute_variables(n, vars))
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default();
            let content_type = param
                .file_content_type
                .as_deref()
                .unwrap_or("application/octet-stream");
            body.push_str(&format!(
                "Content-Disposition: form-data; name=\"{name}\"; filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n"
            ));
            body.push_str(&format!("[binary file contents: {}]\r\n", path.display()));
        } else {
            body.push_str(&format!(
                "Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{}\r\n",
                substitute_variables(&param.value, vars)
            ));
        }
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    body
}

pub(super) fn generate_raw(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let url = compiled_url(spec, vars);
    let uri: Uri = url.parse().unwrap_or_else(|_| Uri::from_static("/"));
    let authority = match (uri.host(), uri.port_u16()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_owned(),
        (None, _) => "localhost".to_owned(),
    };
    let target = uri.path_and_query().map(|pq| pq.as_str()).unwrap_or("/");

    let boundary = spec.multipart_boundary();
    let body = if spec.body_sends() {
        match spec.body_type {
            BodyType::UrlEncoded => substituted_params(&spec.params, vars)
                .into_iter()
                .map(|(name, value)| {
                    format!(
                        "{}={}",
                        encode_query_component(&name),
                        encode_query_component(&value)
                    )
                })
                .collect::<Vec<_>>()
                .join("&"),
            BodyType::MultipartForm => multipart_body(
                spec,
                vars,
                &boundary
                    .clone()
                    .unwrap_or_else(|| "----apicraft-boundary".to_owned()),
            ),
            _ => substitute_variables(&spec.body, vars),
        }
    } else {
        String::new()
    };

    let mut headers = compiled_headers(spec, vars);
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        headers.insert(0, ("Host".to_owned(), authority));
    }
    if spec.body_sends()
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        && let Some(content_type) = spec.body_type.content_type()
    {
        let content_type = match (&spec.body_type, &boundary) {
            (BodyType::MultipartForm, Some(boundary)) => {
                format!("{content_type}; boundary={boundary}")
            }
            _ => content_type.to_owned(),
        };
        headers.push(("Content-Type".to_owned(), content_type));
    }
    if !body.is_empty()
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
    {
        headers.push(("Content-Length".to_owned(), body.len().to_string()));
    }

    let mut message = format!("{} {target} HTTP/1.1\r\n", spec.method.label());
    for (name, value) in headers {
        message.push_str(&format!("{name}: {value}\r\n"));
    }
    message.push_str("\r\n");
    message.push_str(&body);
    message
}
