use crate::state::{
    BodyType, RequestSpec, http::encode_query_component, http::substitute_variables,
};

use super::{compiled_headers, compiled_url, substituted_params};

fn kt_escape(s: &str) -> String {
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

/// Removes CR/LF from values interpolated into multipart header lines.
fn header_safe(s: &str) -> String {
    s.replace(['\r', '\n'], "")
}

pub(super) fn generate_kotlin(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = kt_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec![
        "import java.net.HttpURLConnection".to_owned(),
        "import java.net.URL".to_owned(),
        "import java.net.URLEncoder".to_owned(),
        String::new(),
        format!("val url = URL(\"{url}\")"),
        "val connection = url.openConnection() as HttpURLConnection".to_owned(),
        format!("connection.requestMethod = \"{method}\""),
    ];
    for (name, value) in &headers {
        lines.push(format!(
            "connection.setRequestProperty(\"{}\", \"{}\")",
            kt_escape(name),
            kt_escape(value)
        ));
    }
    let mut body_expr: Option<String> = None;
    if spec.body_sends() {
        lines.push("connection.doOutput = true".to_owned());
        match spec.body_type {
            BodyType::UrlEncoded => {
                let pairs: Vec<String> = substituted_params(&spec.params, vars)
                    .into_iter()
                    .map(|(name, value)| {
                        format!(
                            "\"{}={}\"",
                            kt_escape(&encode_query_component(&name)),
                            kt_escape(&encode_query_component(&value))
                        )
                    })
                    .collect();
                body_expr = Some(format!("listOf({}).joinToString(\"&\")", pairs.join(", ")));
            }
            BodyType::MultipartForm => {
                let boundary = spec
                    .multipart_boundary()
                    .unwrap_or_else(|| "----apicraft-boundary".to_owned());
                let mut chunks: Vec<String> = Vec::new();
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
                        chunks.push(format!("\"{}\".toByteArray()", kt_escape(&head)));
                        chunks.push(format!(
                            "java.io.File(\"{}\").readBytes()",
                            kt_escape(&path.to_string_lossy())
                        ));
                        chunks.push("\"\\r\\n\".toByteArray()".to_owned());
                        continue;
                    }
                    head.push_str(&format!(
                        "Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{}\r\n",
                        substitute_variables(&param.value, vars)
                    ));
                    chunks.push(format!("\"{}\".toByteArray()", kt_escape(&head)));
                }
                chunks.push(format!("\"--{boundary}--\\r\\n\".toByteArray()"));
                let write = chunks
                    .iter()
                    .map(|chunk| format!("        out.write({chunk})"))
                    .collect::<Vec<_>>()
                    .join("\n");
                lines.push(format!(
                    "connection.outputStream.use {{ out ->\n{write}\n    }}"
                ));
            }
            _ => {
                let body = kt_escape(&substitute_variables(&spec.body, vars));
                body_expr = Some(format!("\"{body}\""));
            }
        }
        if let Some(expr) = body_expr {
            lines.push(format!(
                "connection.outputStream.use {{ it.write({expr}.toByteArray()) }}"
            ));
        }
    }
    lines.push("println(connection.responseCode)".to_owned());
    lines.push("println(connection.inputStream.bufferedReader().use { it.readText() })".to_owned());
    lines.join("\n")
}
