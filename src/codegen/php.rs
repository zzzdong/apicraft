use crate::state::{BodyType, RequestSpec, http::substitute_variables};

use super::{compiled_headers, compiled_url, substituted_params};

fn php_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn generate_php(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = php_escape(&compiled_url(spec, vars));
    let mut headers = compiled_headers(spec, vars);
    let is_multipart = spec.body_sends() && spec.body_type == BodyType::MultipartForm;
    if is_multipart {
        // libcurl generates the multipart boundary and its Content-Type automatically.
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
    }

    let mut lines = vec![
        "<?php".to_owned(),
        format!("$ch = curl_init(\"{url}\");"),
        format!("curl_setopt($ch, CURLOPT_CUSTOMREQUEST, \"{method}\");"),
    ];
    if !headers.is_empty() {
        lines.push("curl_setopt($ch, CURLOPT_HTTPHEADER, [".to_owned());
        for (name, value) in &headers {
            lines.push(format!(
                "    \"{}: {}\",",
                php_escape(name),
                php_escape(value)
            ));
        }
        lines.push("]);".to_owned());
    }
    if spec.body_sends() {
        match spec.body_type {
            BodyType::UrlEncoded => {
                let pairs: Vec<String> = substituted_params(&spec.params, vars)
                    .into_iter()
                    .map(|(name, value)| {
                        format!("\"{}\" => \"{}\"", php_escape(&name), php_escape(&value))
                    })
                    .collect();
                lines.push(format!(
                    "curl_setopt($ch, CURLOPT_POSTFIELDS, http_build_query([{}]));",
                    pairs.join(", ")
                ));
            }
            BodyType::MultipartForm => {
                let mut fields = Vec::new();
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = php_escape(&substitute_variables(param.name.trim(), vars));
                    if param.is_file
                        && let Some(path) = &param.file_path
                    {
                        fields.push(format!(
                            "\"{name}\" => new CURLFile(\"{}\")",
                            php_escape(&path.to_string_lossy())
                        ));
                    } else {
                        fields.push(format!(
                            "\"{name}\" => \"{}\"",
                            php_escape(&substitute_variables(&param.value, vars))
                        ));
                    }
                }
                lines.push(format!(
                    "curl_setopt($ch, CURLOPT_POSTFIELDS, [{}]);",
                    fields.join(", ")
                ));
            }
            _ => {
                let body = php_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("curl_setopt($ch, CURLOPT_POSTFIELDS, \"{body}\");"));
            }
        }
    }
    lines.push("curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);".to_owned());
    lines.push("$response = curl_exec($ch);".to_owned());
    lines.push("curl_close($ch);".to_owned());
    lines.push("echo $response;".to_owned());
    lines.join("\n")
}
