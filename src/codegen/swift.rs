use crate::state::{
    BodyType, RequestSpec, http::encode_query_component, http::substitute_variables,
};

use super::{compiled_headers, compiled_url, substituted_params};

fn swift_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// Removes CR/LF from values interpolated into multipart header lines.
fn header_safe(s: &str) -> String {
    s.replace(['\r', '\n'], "")
}

pub(super) fn generate_swift(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = swift_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec![
        "import Foundation".to_owned(),
        String::new(),
        format!("let url = URL(string: \"{url}\")!"),
        "var request = URLRequest(url: url)".to_owned(),
        format!("request.httpMethod = \"{method}\""),
    ];
    for (name, value) in &headers {
        lines.push(format!(
            "request.setValue(\"{}\", forHTTPHeaderField: \"{}\")",
            swift_escape(value),
            swift_escape(name)
        ));
    }
    if spec.body_sends() {
        match spec.body_type {
            BodyType::UrlEncoded => {
                let pairs: Vec<String> = substituted_params(&spec.params, vars)
                    .into_iter()
                    .map(|(name, value)| {
                        format!(
                            "\"{}={}\"",
                            swift_escape(&encode_query_component(&name)),
                            swift_escape(&encode_query_component(&value))
                        )
                    })
                    .collect();
                lines.push(format!(
                    "request.httpBody = [{}].joined(separator: \"&\").data(using: .utf8)",
                    pairs.join(", ")
                ));
            }
            BodyType::MultipartForm => {
                let boundary = spec
                    .multipart_boundary()
                    .unwrap_or_else(|| "----apicraft-boundary".to_owned());
                lines.push("var body = Data()".to_owned());
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = header_safe(&substitute_variables(param.name.trim(), vars));
                    let mut head = format!("--{boundary}\r\n");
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
                        head.push_str(&format!(
                            "Content-Disposition: form-data; name=\"{name}\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
                            header_safe(&file_name),
                            header_safe(content_type)
                        ));
                        lines.push(format!(
                            "body.append(Data(\"{}\".utf8))",
                            swift_escape(&head)
                        ));
                        lines.push(format!(
                            "body.append(try Data(contentsOf: URL(fileURLWithPath: \"{}\")))",
                            swift_escape(&path.to_string_lossy())
                        ));
                        lines.push("body.append(Data(\"\\r\\n\".utf8))".to_owned());
                        continue;
                    }
                    head.push_str(&format!(
                        "Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{}\r\n",
                        substitute_variables(&param.value, vars)
                    ));
                    lines.push(format!(
                        "body.append(Data(\"{}\".utf8))",
                        swift_escape(&head)
                    ));
                }
                lines.push(format!("body.append(Data(\"--{boundary}--\\r\\n\".utf8))"));
                lines.push("request.httpBody = body".to_owned());
            }
            _ => {
                let body = swift_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("request.httpBody = \"{body}\".data(using: .utf8)"));
            }
        }
    }
    lines.push("let (data, response) = try await URLSession.shared.data(for: request)".to_owned());
    lines.push("print((response as? HTTPURLResponse)?.statusCode ?? 0)".to_owned());
    lines.push("print(String(data: data, encoding: .utf8) ?? \"\")".to_owned());
    lines.join("\n")
}
