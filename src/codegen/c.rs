use crate::state::{
    BodyType, RequestSpec, http::encode_query_component, http::substitute_variables,
};

use super::{compiled_headers, compiled_url, substituted_params};

fn c_escape(s: &str) -> String {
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

pub(super) fn generate_c(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = c_escape(&compiled_url(spec, vars));
    let mut headers = compiled_headers(spec, vars);
    let is_multipart = spec.body_sends() && spec.body_type == BodyType::MultipartForm;
    if is_multipart {
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
    }

    let mut lines = vec![
        "#include <curl/curl.h>".to_owned(),
        "#include <stdio.h>".to_owned(),
        String::new(),
        "int main(void) {".to_owned(),
        "  CURL *curl = curl_easy_init();".to_owned(),
        "  if (!curl) return 1;".to_owned(),
        format!("  curl_easy_setopt(curl, CURLOPT_URL, \"{url}\");"),
        format!("  curl_easy_setopt(curl, CURLOPT_CUSTOMREQUEST, \"{method}\");"),
    ];
    if !headers.is_empty() {
        lines.push("  struct curl_slist *headers = NULL;".to_owned());
        for (name, value) in &headers {
            lines.push(format!(
                "  headers = curl_slist_append(headers, \"{}: {}\");",
                c_escape(name),
                c_escape(value)
            ));
        }
        lines.push("  curl_easy_setopt(curl, CURLOPT_HTTPHEADER, headers);".to_owned());
    }
    if spec.body_sends() {
        match spec.body_type {
            BodyType::UrlEncoded => {
                let encoded: Vec<String> = substituted_params(&spec.params, vars)
                    .into_iter()
                    .map(|(name, value)| {
                        format!(
                            "{}={}",
                            encode_query_component(&name),
                            encode_query_component(&value)
                        )
                    })
                    .collect();
                lines.push(format!(
                    "  curl_easy_setopt(curl, CURLOPT_POSTFIELDS, \"{}\");",
                    c_escape(&encoded.join("&"))
                ));
            }
            BodyType::MultipartForm => {
                lines.push("  curl_mime *mime = curl_mime_init(curl);".to_owned());
                for param in &spec.params {
                    if !param.is_named() {
                        continue;
                    }
                    let name = c_escape(&substitute_variables(param.name.trim(), vars));
                    lines.push("  curl_mimepart *part = curl_mime_addpart(mime);".to_owned());
                    lines.push(format!("  curl_mime_name(part, \"{name}\");"));
                    if param.is_file
                        && let Some(path) = &param.file_path
                    {
                        lines.push(format!(
                            "  curl_mime_filedata(part, \"{}\");",
                            c_escape(&path.to_string_lossy())
                        ));
                    } else {
                        lines.push(format!(
                            "  curl_mime_data(part, \"{}\", CURL_ZERO_TERMINATED);",
                            c_escape(&substitute_variables(&param.value, vars))
                        ));
                    }
                }
                lines.push("  curl_easy_setopt(curl, CURLOPT_MIMEPOST, mime);".to_owned());
            }
            _ => {
                let body = c_escape(&substitute_variables(&spec.body, vars));
                lines.push(format!(
                    "  curl_easy_setopt(curl, CURLOPT_POSTFIELDS, \"{body}\");"
                ));
            }
        }
    }
    lines.push("  curl_easy_perform(curl);".to_owned());
    if !headers.is_empty() {
        lines.push("  curl_slist_free_all(headers);".to_owned());
    }
    lines.push("  curl_easy_cleanup(curl);".to_owned());
    lines.push("  return 0;".to_owned());
    lines.push("}".to_owned());
    lines.join("\n")
}
