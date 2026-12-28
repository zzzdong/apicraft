use crate::state::{BodyType, RequestSpec, http::substitute_variables};

use super::{compiled_headers, compiled_url, substituted_params};

fn rb_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '#' => out.push_str("\\#"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds a Ruby expression concatenating literal chunks with `File.binread` for file parts.
fn multipart_body(spec: &RequestSpec, vars: &[(String, String)], boundary: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for param in &spec.params {
        if !param.is_named() {
            continue;
        }
        let name = rb_escape(&substitute_variables(param.name.trim(), vars));
        let mut chunk = format!("--{boundary}\r\n");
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
            chunk.push_str(&format!(
                "Content-Disposition: form-data; name=\"{name}\"; filename=\"{}\"\r\nContent-Type: {content_type}\r\n\r\n",
                rb_escape(&file_name)
            ));
            parts.push(format!("\"{}\"", rb_escape(&chunk)));
            parts.push(format!(
                "File.binread(\"{}\")",
                rb_escape(&path.to_string_lossy())
            ));
            parts.push("\"\\r\\n\"".to_owned());
            continue;
        }
        chunk.push_str(&format!(
            "Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{}\r\n",
            rb_escape(&substitute_variables(&param.value, vars))
        ));
        parts.push(format!("\"{}\"", rb_escape(&chunk)));
    }
    parts.push(format!("\"--{boundary}--\\r\\n\""));
    parts.join(" + ")
}

pub(super) fn generate_ruby(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = rb_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec![
        "require 'net/http'".to_owned(),
        "require 'uri'".to_owned(),
        String::new(),
        format!("uri = URI(\"{url}\")"),
        format!("request = Net::HTTP::{}.new(uri)", ruby_class(method)),
    ];
    for (name, value) in &headers {
        lines.push(format!(
            "request[\"{}\"] = \"{}\"",
            rb_escape(name),
            rb_escape(value)
        ));
    }
    if spec.body_sends() {
        match spec.body_type {
            BodyType::UrlEncoded => {
                let pairs: Vec<String> = substituted_params(&spec.params, vars)
                    .into_iter()
                    .map(|(name, value)| {
                        format!("\"{}\" => \"{}\"", rb_escape(&name), rb_escape(&value))
                    })
                    .collect();
                lines.push(format!("request.set_form_data({{ {} }})", pairs.join(", ")));
            }
            BodyType::MultipartForm => {
                let boundary = spec
                    .multipart_boundary()
                    .unwrap_or_else(|| "----apicraft-boundary".to_owned());
                let body = multipart_body(spec, vars, &boundary);
                lines.push(format!(
                    "request[\"Content-Type\"] = \"multipart/form-data; boundary={boundary}\""
                ));
                lines.push(format!("request.body = {body}"));
            }
            _ => {
                let body = rb_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("request.body = \"{body}\""));
            }
        }
    }
    lines.push(String::new());
    lines.push(
        "response = Net::HTTP.start(uri.hostname, uri.port, use_ssl: uri.scheme == 'https') do |http|"
            .to_owned(),
    );
    lines.push("  http.request(request)".to_owned());
    lines.push("end".to_owned());
    lines.push("puts response.code".to_owned());
    lines.push("puts response.body".to_owned());
    lines.join("\n")
}

fn ruby_class(method: &str) -> &'static str {
    match method {
        "GET" => "Get",
        "POST" => "Post",
        "PUT" => "Put",
        "DELETE" => "Delete",
        "HEAD" => "Head",
        "OPTIONS" => "Options",
        "PATCH" => "Patch",
        "TRACE" => "Trace",
        _ => "Get",
    }
}
