use crate::state::BodyType;
use crate::state::RequestSpec;
use crate::state::http::substitute_variables;

use super::{compiled_headers, compiled_url, substituted_params};

fn java_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

pub(super) fn generate_java(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = java_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut imports = vec![
        "java.net.URI",
        "java.net.http.HttpClient",
        "java.net.http.HttpRequest",
        "java.net.http.HttpResponse",
    ];
    let mut body_lines: Vec<String> = Vec::new();
    let mut used_boundary = false;
    let mut body_expr = body_expr_java(
        spec,
        vars,
        &mut imports,
        &mut body_lines,
        &mut used_boundary,
    )
    .unwrap_or_default();
    if body_expr.is_empty() {
        body_expr = "HttpRequest.BodyPublishers.noBody()".to_owned();
    }

    let mut lines = Vec::new();
    for import in &imports {
        lines.push(format!("import {import};"));
    }
    lines.push(String::new());
    lines.push("public class Main {".to_owned());
    lines.push("    public static void main(String[] args) throws Exception {".to_owned());
    lines.push("        HttpClient client = HttpClient.newHttpClient();".to_owned());
    lines.extend(body_lines.iter().map(|line| format!("        {line}")));
    if used_boundary {
        lines.push(
            "        String contentType = \"multipart/form-data; boundary=----APICraftBoundary\";"
                .to_owned(),
        );
    }
    lines.push("        HttpRequest request = HttpRequest.newBuilder()".to_owned());
    lines.push(format!("            .uri(URI.create(\"{url}\"))"));
    lines.push(format!("            .method(\"{method}\", {body_expr})"));
    for (name, value) in &headers {
        if used_boundary && name.eq_ignore_ascii_case("content-type") {
            continue;
        }
        lines.push(format!(
            "            .header(\"{}\", \"{}\")",
            java_escape(name),
            java_escape(value)
        ));
    }
    if used_boundary {
        lines.push("            .header(\"Content-Type\", contentType)".to_owned());
    }
    lines.push("            .build();".to_owned());
    lines.push("        HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());".to_owned());
    lines.push("        System.out.println(response.statusCode());".to_owned());
    lines.push("        System.out.println(response.body());".to_owned());
    lines.push("    }".to_owned());
    lines.push("}".to_owned());
    lines.join("\n")
}

fn body_expr_java(
    spec: &RequestSpec,
    vars: &[(String, String)],
    imports: &mut Vec<&'static str>,
    body_lines: &mut Vec<String>,
    used_boundary: &mut bool,
) -> Option<String> {
    if !spec.body_sends() {
        return None;
    }
    match spec.body_type {
        BodyType::Json
        | BodyType::Xml
        | BodyType::Html
        | BodyType::JavaScript
        | BodyType::RawText
        | BodyType::Graphql
        | BodyType::Binary
        | BodyType::None => {
            let body = java_escape(&substitute_variables(&spec.body, vars));
            Some(format!("HttpRequest.BodyPublishers.ofString(\"{body}\")"))
        }
        BodyType::UrlEncoded => {
            let encoded = substituted_params(&spec.params, vars)
                .iter()
                .map(|(name, value)| {
                    format!(
                        "{}={}",
                        crate::state::http::encode_query_component(name),
                        crate::state::http::encode_query_component(value)
                    )
                })
                .collect::<Vec<_>>()
                .join("&");
            Some(format!(
                "HttpRequest.BodyPublishers.ofString(\"{}\")",
                java_escape(&encoded)
            ))
        }
        BodyType::MultipartForm => {
            *used_boundary = true;
            imports.push("java.io.ByteArrayOutputStream");
            imports.push("java.nio.file.Files");
            imports.push("java.nio.file.Path");
            body_lines.push("String boundary = \"----APICraftBoundary\";".to_owned());
            body_lines.push("ByteArrayOutputStream form = new ByteArrayOutputStream();".to_owned());
            for param in &spec.params {
                if !param.is_named() {
                    continue;
                }
                let name = java_escape(&substitute_variables(param.name.trim(), vars));
                if param.is_file
                    && let Some(path) = &param.file_path
                {
                    let file_name = param
                        .file_name
                        .as_deref()
                        .map(|n| substitute_variables(n, vars))
                        .unwrap_or_default();
                    body_lines.push(format!(
                        "form.write((\"--\" + boundary + \"\\r\\nContent-Disposition: form-data; name=\\\"{name}\\\"; filename=\\\"{}\\\"\\r\\nContent-Type: application/octet-stream\\r\\n\\r\\n\").getBytes());",
                        java_escape(&file_name)
                    ));
                    body_lines.push(format!(
                        "form.write(Files.readAllBytes(Path.of(\"{}\")));",
                        java_escape(&path.to_string_lossy())
                    ));
                    body_lines.push("form.write(\"\\r\\n\".getBytes());".to_owned());
                } else {
                    let value = java_escape(&substitute_variables(&param.value, vars));
                    body_lines.push(format!(
                        "form.write((\"--\" + boundary + \"\\r\\nContent-Disposition: form-data; name=\\\"{name}\\\"\\r\\n\\r\\n{value}\\r\\n\").getBytes());"
                    ));
                }
            }
            body_lines
                .push("form.write((\"--\" + boundary + \"--\\r\\n\").getBytes());".to_owned());
            Some("HttpRequest.BodyPublishers.ofByteArray(form.toByteArray())".to_owned())
        }
    }
}
