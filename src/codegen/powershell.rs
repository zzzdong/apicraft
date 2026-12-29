use crate::state::BodyType;
use crate::state::RequestSpec;
use crate::state::http::substitute_variables;

use super::{compiled_headers, compiled_url, substituted_params};

fn ps_escape(s: &str) -> String {
    s.replace('`', "``")
        .replace('"', "`\"")
        .replace('$', "`$")
        .replace('\r', "`r")
        .replace('\n', "`n")
        .replace('\t', "`t")
}

pub(super) fn generate_powershell(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = ps_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec![
        "$ErrorActionPreference = \"Stop\"".to_owned(),
        String::new(),
    ];
    if !headers.is_empty() {
        lines.push("$headers = @{".to_owned());
        for (name, value) in &headers {
            lines.push(format!(
                "    \"{}\" = \"{}\"",
                ps_escape(name),
                ps_escape(value)
            ));
        }
        lines.push("}".to_owned());
    }

    let mut args = vec![format!("-Uri \"{url}\""), format!("-Method {method}")];
    if !headers.is_empty() {
        args.push("-Headers $headers".to_owned());
    }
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
                let body = ps_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("$body = \"{body}\""));
                args.push("-Body $body".to_owned());
            }
            BodyType::UrlEncoded => {
                lines.push("$body = @{".to_owned());
                for (name, value) in substituted_params(&spec.params, vars) {
                    lines.push(format!(
                        "    \"{}\" = \"{}\"",
                        ps_escape(&name),
                        ps_escape(&value)
                    ));
                }
                lines.push("}".to_owned());
                args.push("-Body $body".to_owned());
            }
            BodyType::MultipartForm => {
                lines.push("$form = @{".to_owned());
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = ps_escape(&substitute_variables(param.name.trim(), vars));
                    if param.is_file
                        && let Some(path) = &param.file_path
                    {
                        let file_name = param
                            .file_name
                            .as_deref()
                            .map(|n| substitute_variables(n, vars))
                            .unwrap_or_default();
                        lines.push(format!(
                            "    \"{name}\" = Get-Item -Path \"{}\"  # {file_name}",
                            ps_escape(&path.to_string_lossy())
                        ));
                    } else {
                        lines.push(format!(
                            "    \"{name}\" = \"{}\"",
                            ps_escape(&substitute_variables(&param.value, vars))
                        ));
                    }
                }
                lines.push("}".to_owned());
                args.push("-Form $form".to_owned());
            }
        }
    }
    lines.push(String::new());
    lines.push(format!("$response = Invoke-RestMethod {}", args.join(" ")));
    lines.push("$response | ConvertTo-Json -Depth 10".to_owned());
    lines.join("\n")
}
