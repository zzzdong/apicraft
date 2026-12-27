use crate::state::BodyType;
use crate::state::RequestSpec;
use crate::state::http::substitute_variables;

use super::{compiled_headers, compiled_url, substituted_params};

fn go_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

pub(super) fn generate_go(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = go_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut imports = vec!["\"fmt\"", "\"io\"", "\"net/http\""];
    if matches!(
        spec.body_type,
        BodyType::Json
            | BodyType::Xml
            | BodyType::Html
            | BodyType::JavaScript
            | BodyType::RawText
            | BodyType::None
            | BodyType::UrlEncoded
    ) {
        imports.push("\"strings\"");
    }
    match spec.body_type {
        BodyType::UrlEncoded => imports.push("neturl \"net/url\""),
        BodyType::MultipartForm => {
            imports.push("\"bytes\"");
            imports.push("\"mime/multipart\"");
            imports.push("\"os\"");
        }
        _ => {}
    }
    imports.sort_unstable();

    let mut lines = vec![
        "package main".to_owned(),
        String::new(),
        "import (".to_owned(),
    ];
    for import in imports {
        lines.push(format!("    {import}"));
    }
    lines.push(")".to_owned());
    lines.push(String::new());
    lines.push("func main() {".to_owned());
    lines.push(format!("    url := \"{url}\""));
    lines.push(format!(
        "    req, _ := http.NewRequest(\"{method}\", url, nil)"
    ));
    for (name, value) in &headers {
        lines.push(format!(
            "    req.Header.Set(\"{}\", \"{}\")",
            go_escape(name),
            go_escape(value)
        ));
    }
    lines.push(String::new());

    let mut resp_var = "body";
    if spec.body_sends() {
        match spec.body_type {
            BodyType::Json
            | BodyType::Xml
            | BodyType::Html
            | BodyType::JavaScript
            | BodyType::RawText
            | BodyType::None => {
                let body = go_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("    body := strings.NewReader(\"{body}\")"));
                lines.push("    req.Body = io.NopCloser(body)".to_owned());
            }
            BodyType::UrlEncoded => {
                lines.push("    form := neturl.Values{}".to_owned());
                for (name, value) in substituted_params(&spec.params, vars) {
                    lines.push(format!(
                        "    form.Add(\"{}\", \"{}\")",
                        go_escape(&name),
                        go_escape(&value)
                    ));
                }
                lines.push(
                    "    req.Body = io.NopCloser(strings.NewReader(form.Encode()))".to_owned(),
                );
                lines.push(
                    "    req.Header.Set(\"Content-Type\", \"application/x-www-form-urlencoded\")"
                        .to_owned(),
                );
            }
            BodyType::MultipartForm => {
                lines.push("    var payload bytes.Buffer".to_owned());
                lines.push("    writer := multipart.NewWriter(&payload)".to_owned());
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = go_escape(&substitute_variables(param.name.trim(), vars));
                    if param.is_file && param.file_path.is_some() {
                        let file_name = param
                            .file_name
                            .as_deref()
                            .map(|n| substitute_variables(n, vars))
                            .unwrap_or_default();
                        lines.push(format!(
                            "    part, _ := writer.CreateFormFile(\"{name}\", \"{}\")",
                            go_escape(&file_name)
                        ));
                        lines.push("    file, _ := os.Open(\"path/to/file\")".to_owned());
                        lines.push("    defer file.Close()".to_owned());
                        lines.push("    io.Copy(part, file)".to_owned());
                    } else {
                        lines.push(format!(
                            "    writer.WriteField(\"{name}\", \"{}\")",
                            go_escape(&substitute_variables(&param.value, vars))
                        ));
                    }
                }
                lines.push("    writer.Close()".to_owned());
                lines.push("    req.Body = io.NopCloser(&payload)".to_owned());
                lines.push(
                    "    req.Header.Set(\"Content-Type\", writer.FormDataContentType())".to_owned(),
                );
                resp_var = "respBody";
            }
        }
    }
    lines.push(String::new());
    lines.push("    client := &http.Client{}".to_owned());
    lines.push("    resp, _ := client.Do(req)".to_owned());
    lines.push("    defer resp.Body.Close()".to_owned());
    lines.push(format!("    {resp_var}, _ := io.ReadAll(resp.Body)"));
    lines.push(format!("    fmt.Println(string({resp_var}))"));
    lines.push("}".to_owned());
    lines.join("\n")
}
