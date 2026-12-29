use crate::state::BodyType;
use crate::state::RequestSpec;
use crate::state::http::substitute_variables;

use super::{compiled_headers, compiled_url, substituted_params};

fn py_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

pub(super) fn generate_python(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label().to_ascii_lowercase();
    let url = py_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec!["import requests".to_owned(), String::new()];
    lines.push(format!("url = \"{url}\""));
    lines.push(format!("method = \"{method}\""));
    if headers.is_empty() {
        lines.push("headers = None".to_owned());
    } else {
        lines.push("headers = {".to_owned());
        for (name, value) in &headers {
            lines.push(format!(
                "    \"{}\": \"{}\",",
                py_escape(name),
                py_escape(value)
            ));
        }
        lines.push("}".to_owned());
    }
    lines.push(String::new());

    if spec.body_sends() {
        match spec.body_type {
            BodyType::Json
            | BodyType::Xml
            | BodyType::Html
            | BodyType::JavaScript
            | BodyType::RawText
            | BodyType::Graphql
            | BodyType::Binary
            | BodyType::None => {
                let body = py_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("data = \"{body}\""));
                lines.push(
                    "response = requests.request(method, url, headers=headers, data=data)"
                        .to_owned(),
                );
            }
            BodyType::UrlEncoded => {
                lines.push("data = {".to_owned());
                for (name, value) in substituted_params(&spec.params, vars) {
                    lines.push(format!(
                        "    \"{}\": \"{}\",",
                        py_escape(&name),
                        py_escape(&value)
                    ));
                }
                lines.push("}".to_owned());
                lines.push(
                    "response = requests.request(method, url, headers=headers, data=data)"
                        .to_owned(),
                );
            }
            BodyType::MultipartForm => {
                lines.push("files = {".to_owned());
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = py_escape(&substitute_variables(param.name.trim(), vars));
                    if param.is_file
                        && let Some(path) = &param.file_path
                    {
                        let file_name = param
                            .file_name
                            .as_deref()
                            .map(|n| substitute_variables(n, vars))
                            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                            .unwrap_or_default();
                        lines.push(format!(
                            "    \"{name}\": (\"{}\", open(\"{}\", \"rb\")),",
                            py_escape(&file_name),
                            py_escape(&path.to_string_lossy())
                        ));
                    } else {
                        lines.push(format!(
                            "    \"{name}\": (None, \"{}\"),",
                            py_escape(&substitute_variables(&param.value, vars))
                        ));
                    }
                }
                lines.push("}".to_owned());
                lines.push(
                    "response = requests.request(method, url, headers=headers, files=files)"
                        .to_owned(),
                );
            }
        }
    } else {
        lines.push("response = requests.request(method, url, headers=headers)".to_owned());
    }

    lines.push(String::new());
    lines.push("print(response.status_code)".to_owned());
    lines.push("print(response.text)".to_owned());
    lines.join("\n")
}
