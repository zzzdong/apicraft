//! Code generation: converts the canonical request spec into snippets for cURL, Python
//! (requests), Node.js (fetch) and Go (net/http).
//!
//! All targets share [`RequestSpec::compile`] so method, URL, headers, auth, query parameters,
//! and body encoding match what APICraft actually sends.

use serde::{Deserialize, Serialize};

use crate::state::{BodyType, KvPair, PostmanState, RequestSpec, http::substitute_variables};

/// Target language for code generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodeGenTarget {
    #[default]
    Curl,
    Python,
    Node,
    Go,
}

impl CodeGenTarget {
    pub const ALL: [Self; 4] = [Self::Curl, Self::Python, Self::Node, Self::Go];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Curl => "cURL",
            Self::Python => "Python (requests)",
            Self::Node => "Node.js (fetch)",
            Self::Go => "Go (net/http)",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Curl => "curl",
            Self::Python => "python",
            Self::Node => "node",
            Self::Go => "go",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "python" => Self::Python,
            "node" => Self::Node,
            "go" => Self::Go,
            _ => Self::Curl,
        }
    }

    pub fn options() -> Vec<anomaly_rune_ui::PickerOption> {
        Self::ALL
            .iter()
            .map(|t| anomaly_rune_ui::PickerOption::new(t.id(), t.label()))
            .collect()
    }
}

/// Generate a code snippet for the active request in the given target language.
pub fn generate_code(s: &PostmanState, target: CodeGenTarget) -> String {
    let Some(draft) = s.active_draft() else {
        return String::new();
    };
    let mut vars = s.active_environment_vars();
    vars.extend(draft.extracted_variables.iter().cloned());
    generate_for(&draft.to_spec(), &vars, target)
}

/// Generate a snippet from a canonical spec and variable bindings.
pub fn generate_for(
    spec: &RequestSpec,
    vars: &[(String, String)],
    target: CodeGenTarget,
) -> String {
    match target {
        CodeGenTarget::Curl => crate::curl::generate(spec, vars),
        CodeGenTarget::Python => generate_python(spec, vars),
        CodeGenTarget::Node => generate_node(spec, vars),
        CodeGenTarget::Go => generate_go(spec, vars),
    }
}

fn compiled_headers(spec: &RequestSpec, vars: &[(String, String)]) -> Vec<(String, String)> {
    spec.resolve_headers_and_url(vars, None)
        .map(|head| head.headers)
        .unwrap_or_else(|_| {
            spec.headers
                .iter()
                .filter(|h| h.is_named())
                .map(|h| {
                    (
                        substitute_variables(&h.name, vars),
                        substitute_variables(&h.value, vars),
                    )
                })
                .collect()
        })
}

fn compiled_url(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    spec.resolve_headers_and_url(vars, None)
        .map(|head| head.url)
        .unwrap_or_else(|_| substitute_variables(&spec.url, vars))
}

fn substituted_params(params: &[KvPair], vars: &[(String, String)]) -> Vec<(String, String)> {
    params
        .iter()
        .filter(|p| p.is_named())
        .map(|p| {
            (
                substitute_variables(p.name.trim(), vars),
                substitute_variables(&p.value, vars),
            )
        })
        .collect()
}

fn py_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn js_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('\r', "\\r")
}

fn go_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn generate_python(spec: &RequestSpec, vars: &[(String, String)]) -> String {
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
            BodyType::Json | BodyType::RawText | BodyType::None => {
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

fn generate_node(spec: &RequestSpec, vars: &[(String, String)]) -> String {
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
                js_escape(name),
                js_escape(value)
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
            BodyType::RawText | BodyType::None => {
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
                        js_escape(&name),
                        js_escape(&value)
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
                    let name = js_escape(&substitute_variables(param.name.trim(), vars));
                    if param.is_file && param.file_path.is_some() {
                        let file_name = param
                            .file_name
                            .as_deref()
                            .map(|n| substitute_variables(n, vars))
                            .unwrap_or_default();
                        lines.push(format!(
                            "    form.append(\"{name}\", new Blob([/* read file */]), \"{}\");",
                            js_escape(&file_name)
                        ));
                    } else {
                        lines.push(format!(
                            "    form.append(\"{name}\", \"{}\");",
                            js_escape(&substitute_variables(&param.value, vars))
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

fn generate_go(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    let method = spec.method.label();
    let url = go_escape(&compiled_url(spec, vars));
    let headers = compiled_headers(spec, vars);

    let mut imports = vec!["\"fmt\"", "\"io\"", "\"net/http\""];
    if matches!(
        spec.body_type,
        BodyType::Json | BodyType::RawText | BodyType::None | BodyType::UrlEncoded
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
            BodyType::Json | BodyType::RawText | BodyType::None => {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AuthType, BodyType, HeaderRow, MethodChoice, RequestDraft};
    use rune::TextEdit;

    fn test_draft() -> RequestDraft {
        let mut d = RequestDraft::new("test".to_owned(), None);
        d.method = MethodChoice::Post;
        d.url = TextEdit::new("https://api.example.com/v1/users");
        d.headers = vec![
            HeaderRow::new("Content-Type".to_owned(), "application/json".to_owned()),
            HeaderRow::new("Authorization".to_owned(), "Bearer abc123".to_owned()),
        ];
        d.body_type = BodyType::Json;
        d.body = TextEdit::new(r#"{"name":"john"}"#.to_owned());
        d
    }

    #[test]
    fn generate_python_snippet() {
        let code = generate_for(&test_draft().to_spec(), &[], CodeGenTarget::Python);
        assert!(code.contains("import requests"));
        assert!(code.contains("url = \"https://api.example.com/v1/users\""));
        assert!(code.contains("method = \"post\""));
        assert!(code.contains("\"Authorization\": \"Bearer abc123\""));
        assert!(code.contains("requests.request(method, url"));
        assert!(code.contains("data = \"{\\\"name\\\":\\\"john\\\"}\""));
    }

    #[test]
    fn generate_node_snippet() {
        let code = generate_for(&test_draft().to_spec(), &[], CodeGenTarget::Node);
        assert!(code.contains("const url = `https://api.example.com/v1/users`;"));
        assert!(code.contains("fetch(url"));
        assert!(code.contains("method: \"POST\""));
        assert!(code.contains("\"Authorization\": \"Bearer abc123\""));
        assert!(code.contains("\"name\": \"john\""));
    }

    #[test]
    fn generate_go_snippet() {
        let code = generate_for(&test_draft().to_spec(), &[], CodeGenTarget::Go);
        assert!(code.contains("url := \"https://api.example.com/v1/users\""));
        assert!(code.contains("http.NewRequest"));
        assert!(code.contains("req.Header.Set(\"Authorization\", \"Bearer abc123\")"));
    }

    #[test]
    fn generated_snippets_include_query_params() {
        let mut draft = test_draft();
        draft.query_params = vec![HeaderRow::new("page", "2")];
        let spec = draft.to_spec();
        for target in CodeGenTarget::ALL {
            let code = generate_for(&spec, &[], target);
            assert!(code.contains("page=2"), "missing query parameter:\n{code}");
        }
    }

    #[test]
    fn generated_snippets_include_auth_and_form_params() {
        let mut draft = RequestDraft::new("form", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("https://api.example.com/login");
        draft.body_type = BodyType::UrlEncoded;
        draft.params = vec![HeaderRow::new("user", "alice")];
        draft.auth.auth_type = AuthType::BearerToken;
        draft.auth.token = TextEdit::new("{{token}}");
        let spec = draft.to_spec();
        let vars = vec![("token".to_owned(), "secret".to_owned())];
        for target in [
            CodeGenTarget::Curl,
            CodeGenTarget::Python,
            CodeGenTarget::Node,
            CodeGenTarget::Go,
        ] {
            let code = generate_for(&spec, &vars, target);
            assert!(
                code.contains("Bearer secret"),
                "missing auth in {target:?}:\n{code}"
            );
            assert!(
                code.contains("alice"),
                "missing form param in {target:?}:\n{code}"
            );
        }
        let go = generate_for(&spec, &vars, CodeGenTarget::Go);
        assert!(go.contains("neturl \"net/url\""));
        assert!(go.contains("form := neturl.Values{}"));
        assert!(
            !go.lines()
                .any(|line| line.trim().starts_with("form := url.Values{}"))
        );
    }
}
