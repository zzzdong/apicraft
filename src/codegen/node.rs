use crate::state::BodyType;
use crate::state::RequestSpec;
use crate::state::http::substitute_variables;

use super::{compiled_headers, compiled_url, substituted_params};

fn js_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('\r', "\\r")
}

/// Escapes a value for a double-quoted JS string literal (headers, form fields, URLSearchParams).
fn js_str_escape(s: &str) -> String {
    js_escape(s).replace('"', "\\\"")
}

pub(super) fn generate_node(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = js_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec![format!("const url = `{url}`;"), String::new()];
    lines.push("fetch(url, {".to_owned());
    lines.push(format!("  method: \"{method}\","));
    if !headers.is_empty() {
        lines.push("  headers: {".to_owned());
        for (name, value) in &headers {
            lines.push(format!(
                "    \"{}\": \"{}\",",
                js_str_escape(name),
                js_str_escape(value)
            ));
        }
        lines.push("  },".to_owned());
    }

    if spec.body_sends() {
        match spec.body_type {
            BodyType::Json => {
                // Keep the exact JSON payload; pretty-print when valid, otherwise emit verbatim.
                let body = substitute_variables(&spec.body, vars);
                let json = serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|val| serde_json::to_string_pretty(&val).ok())
                    .unwrap_or(body);
                lines.push(format!("  body: `{}`,", js_escape(&json)));
            }
            BodyType::Xml
            | BodyType::Html
            | BodyType::JavaScript
            | BodyType::RawText
            | BodyType::Graphql
            | BodyType::Binary
            | BodyType::None => {
                lines.push(format!(
                    "  body: `{}`,",
                    js_escape(&substitute_variables(&spec.body, vars))
                ));
            }
            BodyType::UrlEncoded => {
                lines.push("  body: new URLSearchParams({".to_owned());
                for (name, value) in substituted_params(&spec.params, vars) {
                    lines.push(format!(
                        "      \"{}\": \"{}\",",
                        js_str_escape(&name),
                        js_str_escape(&value)
                    ));
                }
                lines.push("    }),".to_owned());
            }
            BodyType::MultipartForm => {
                lines.push("  body: (() => {".to_owned());
                lines.push("    const form = new FormData();".to_owned());
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = js_str_escape(&substitute_variables(param.name.trim(), vars));
                    if param.is_file && param.file_path.is_some() {
                        let file_name = param
                            .file_name
                            .as_deref()
                            .map(|n| substitute_variables(n, vars))
                            .unwrap_or_default();
                        lines.push(format!(
                            "    form.append(\"{name}\", new Blob([/* read file */]), \"{}\");",
                            js_str_escape(&file_name)
                        ));
                    } else {
                        lines.push(format!(
                            "    form.append(\"{name}\", \"{}\");",
                            js_str_escape(&substitute_variables(&param.value, vars))
                        ));
                    }
                }
                lines.push("    return form;".to_owned());
                lines.push("  })(),".to_owned());
            }
        }
    }

    lines.push("})".to_owned());
    lines.push("  .then(res => res.text())".to_owned());
    lines.push("  .then(text => console.log(text))".to_owned());
    lines.push("  .catch(err => console.error(err));".to_owned());
    lines.join("\n")
}
