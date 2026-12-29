use crate::state::BodyType;
use crate::state::RequestSpec;
use crate::state::http::substitute_variables;

use super::{compiled_headers, compiled_url, substituted_params};

fn cs_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

pub(super) fn generate_csharp(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = cs_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut imports = vec![
        "System",
        "System.Net.Http",
        "System.Text",
        "System.Threading.Tasks",
    ];
    let mut body_lines: Vec<String> = Vec::new();
    let content_expr = csharp_content_expr(spec, vars, &mut imports, &mut body_lines);

    let explicit_content_type = spec
        .headers
        .iter()
        .filter(|h| h.is_named() && h.name.trim().eq_ignore_ascii_case("content-type"))
        .map(|h| substitute_variables(h.value.trim(), vars))
        .next();
    let mut lines = Vec::new();
    for import in &imports {
        lines.push(format!("using {import};"));
    }
    lines.push(String::new());
    lines.push("class Program {".to_owned());
    lines.push("    static async Task Main() {".to_owned());
    lines.push("        using var client = new HttpClient();".to_owned());
    lines.push(format!(
        "        using var request = new HttpRequestMessage(HttpMethod.{}, \"{url}\");",
        csharp_method(method)
    ));
    for (name, value) in &headers {
        let is_content_header = name.eq_ignore_ascii_case("content-type")
            || name.eq_ignore_ascii_case("content-length");
        if is_content_header && spec.body_sends() {
            continue;
        }
        lines.push(format!(
            "        request.Headers.TryAddWithoutValidation(\"{}\", \"{}\");",
            cs_escape(name),
            cs_escape(value)
        ));
    }
    if let Some(expr) = content_expr {
        lines.extend(body_lines.iter().map(|line| format!("        {line}")));
        lines.push(format!("        request.Content = {expr};"));
        if let Some(content_type) = &explicit_content_type {
            lines.push("        request.Content!.Headers.Remove(\"Content-Type\");".to_owned());
            lines.push(format!(
                "        request.Content!.Headers.TryAddWithoutValidation(\"Content-Type\", \"{}\");",
                cs_escape(content_type)
            ));
        }
    }
    lines.push("        using var response = await client.SendAsync(request);".to_owned());
    lines.push("        string body = await response.Content.ReadAsStringAsync();".to_owned());
    lines.push("        Console.WriteLine((int)response.StatusCode);".to_owned());
    lines.push("        Console.WriteLine(body);".to_owned());
    lines.push("    }".to_owned());
    lines.push("}".to_owned());
    lines.join("\n")
}

fn csharp_method(method: &str) -> &'static str {
    match method {
        "GET" => "Get",
        "POST" => "Post",
        "PUT" => "Put",
        "DELETE" => "Delete",
        "PATCH" => "Patch",
        "HEAD" => "Head",
        "OPTIONS" => "Options",
        "TRACE" => "Trace",
        _ => "Get",
    }
}

fn csharp_content_expr(
    spec: &RequestSpec,
    vars: &[(String, String)],
    imports: &mut Vec<&'static str>,
    body_lines: &mut Vec<String>,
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
            let body = cs_escape(&substitute_variables(&spec.body, vars));
            let media_type = match spec.body_type {
                BodyType::Json => "application/json",
                BodyType::Xml => "application/xml",
                BodyType::Html => "text/html",
                BodyType::JavaScript => "application/javascript",
                _ => "text/plain",
            };
            Some(format!(
                "new StringContent(\"{body}\", Encoding.UTF8, \"{media_type}\")"
            ))
        }
        BodyType::UrlEncoded => {
            imports.push("System.Collections.Generic");
            let mut pairs = Vec::new();
            for (name, value) in substituted_params(&spec.params, vars) {
                pairs.push(format!(
                    "{{ \"{}\", \"{}\" }}",
                    cs_escape(&name),
                    cs_escape(&value)
                ));
            }
            Some(format!(
                "new FormUrlEncodedContent(new Dictionary<string, string> {{ {} }})",
                pairs.join(", ")
            ))
        }
        BodyType::MultipartForm => {
            body_lines.push("var form = new MultipartFormDataContent();".to_owned());
            for param in &spec.params {
                if !param.is_named() {
                    continue;
                }
                let name = cs_escape(&substitute_variables(param.name.trim(), vars));
                if param.is_file
                    && let Some(path) = &param.file_path
                {
                    let file_name = param
                        .file_name
                        .as_deref()
                        .map(|n| substitute_variables(n, vars))
                        .unwrap_or_default();
                    body_lines.push(format!(
                        "var file = new ByteArrayContent(System.IO.File.ReadAllBytes(\"{}\"));",
                        cs_escape(&path.to_string_lossy())
                    ));
                    body_lines.push(
                        "file.Headers.ContentType = new System.Net.Http.Headers.MediaTypeHeaderValue(\"application/octet-stream\");".to_owned(),
                    );
                    body_lines.push(format!(
                        "form.Add(file, \"{name}\", \"{}\");",
                        cs_escape(&file_name)
                    ));
                } else {
                    let value = cs_escape(&substitute_variables(&param.value, vars));
                    body_lines.push(format!(
                        "form.Add(new StringContent(\"{value}\"), \"{name}\");"
                    ));
                }
            }
            Some("form".to_owned())
        }
    }
}
