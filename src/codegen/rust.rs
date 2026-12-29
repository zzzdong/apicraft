use crate::state::BodyType;
use crate::state::RequestSpec;
use crate::state::http::substitute_variables;

use super::{compiled_headers, compiled_url, substituted_params};

fn rs_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

pub(super) fn generate_rust(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = rs_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut lines = vec![
        "use reqwest::blocking::Client;".to_owned(),
        String::new(),
        "fn main() -> Result<(), Box<dyn std::error::Error>> {".to_owned(),
        "    let client = Client::new();".to_owned(),
        "    let response = client".to_owned(),
        format!("        .request(reqwest::Method::{method}, \"{url}\")"),
    ];
    for (name, value) in &headers {
        lines.push(format!(
            "        .header(\"{}\", \"{}\")",
            rs_escape(name),
            rs_escape(value)
        ));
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
                let body = rs_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!("        .body(\"{body}\")"));
            }
            BodyType::UrlEncoded => {
                let mut pairs = Vec::new();
                for (name, value) in substituted_params(&spec.params, vars) {
                    pairs.push(format!(
                        "(\"{}\", \"{}\")",
                        rs_escape(&name),
                        rs_escape(&value)
                    ));
                }
                lines.push(format!("        .form(&[{}])", pairs.join(", ")));
            }
            BodyType::MultipartForm => {
                let mut parts = vec!["reqwest::blocking::multipart::Form::new()".to_owned()];
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = rs_escape(&substitute_variables(param.name.trim(), vars));
                    if param.is_file
                        && let Some(path) = &param.file_path
                    {
                        parts.push(format!(
                            ".file(\"{name}\", \"{}\")?",
                            rs_escape(&path.to_string_lossy())
                        ));
                    } else {
                        parts.push(format!(
                            ".text(\"{name}\", \"{}\")",
                            rs_escape(&substitute_variables(&param.value, vars))
                        ));
                    }
                }
                lines.push(format!(
                    "        .multipart({})",
                    parts.join("\n            ")
                ));
            }
        }
    }
    lines.push("        .send()?;".to_owned());
    lines.push("    println!(\"{}\", response.status());".to_owned());
    lines.push("    println!(\"{}\", response.text()?);".to_owned());
    lines.push("    Ok(())".to_owned());
    lines.push("}".to_owned());
    lines.join("\n")
}
