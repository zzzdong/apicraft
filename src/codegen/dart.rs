use crate::state::{BodyType, RequestSpec, http::substitute_variables};

use super::{compiled_headers, compiled_url, substituted_params};

fn dart_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn generate_dart(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = dart_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec![
        "import 'package:http/http.dart' as http;".to_owned(),
        String::new(),
        format!("final url = Uri.parse('{url}');"),
    ];

    if spec.body_sends() && spec.body_type == BodyType::MultipartForm {
        lines.push(format!(
            "final request = http.MultipartRequest('{method}', url);"
        ));
        for (name, value) in &headers {
            lines.push(format!(
                "request.headers['{}'] = '{}';",
                dart_escape(name),
                dart_escape(value)
            ));
        }
        for param in &spec.params {
            if !param.is_named() {
                continue;
            }
            let name = dart_escape(&substitute_variables(param.name.trim(), vars));
            if param.is_file
                && let Some(path) = &param.file_path
            {
                lines.push(format!(
                    "request.files.add(await http.MultipartFile.fromPath('{name}', '{}'));",
                    dart_escape(&path.to_string_lossy())
                ));
            } else {
                lines.push(format!(
                    "request.fields['{name}'] = '{}';",
                    dart_escape(&substitute_variables(&param.value, vars))
                ));
            }
        }
        lines.push("final response = await request.send();".to_owned());
        lines.push("final body = await response.stream.bytesToString();".to_owned());
        lines.push("print(response.statusCode);".to_owned());
        lines.push("print(body);".to_owned());
        return lines.join("\n");
    }

    lines.push(format!("final request = http.Request('{method}', url);"));
    for (name, value) in &headers {
        lines.push(format!(
            "request.headers['{}'] = '{}';",
            dart_escape(name),
            dart_escape(value)
        ));
    }
    if spec.body_sends() {
        match spec.body_type {
            BodyType::UrlEncoded => {
                let pairs: Vec<String> = substituted_params(&spec.params, vars)
                    .into_iter()
                    .map(|(name, value)| {
                        format!("'{}': '{}'", dart_escape(&name), dart_escape(&value))
                    })
                    .collect();
                lines.push(format!("request.bodyFields = {{{}}};", pairs.join(", ")));
            }
            _ => {
                let body = dart_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("request.body = '{body}';"));
            }
        }
    }
    lines.push("final response = await request.send();".to_owned());
    lines.push("final body = await response.stream.bytesToString();".to_owned());
    lines.push("print(response.statusCode);".to_owned());
    lines.push("print(body);".to_owned());
    lines.join("\n")
}
