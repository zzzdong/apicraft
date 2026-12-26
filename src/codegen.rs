//! Code generation: converts the active request draft into code snippets for popular
//! languages/runtimes: cURL, Python (requests), Node.js (fetch), Go (net/http).

use serde::{Deserialize, Serialize};

use crate::state::{HeaderRow, MethodChoice, PostmanState, RequestDraft};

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
    pub const ALL: [Self; 4] = [
        Self::Curl,
        Self::Python,
        Self::Node,
        Self::Go,
    ];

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
}

/// Generate a code snippet for the active request draft in the given target language.
pub fn generate_code(s: &PostmanState, target: CodeGenTarget) -> String {
    let draft = match s.active_draft() {
        Some(d) => d,
        None => return String::new(),
    };
    match target {
        CodeGenTarget::Curl => generate_curl(draft),
        CodeGenTarget::Python => generate_python(draft),
        CodeGenTarget::Node => generate_node(draft),
        CodeGenTarget::Go => generate_go(draft),
    }
}

fn headers_to_snippet(headers: &[HeaderRow]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|h| !h.name.text.trim().is_empty())
        .map(|h| (h.name.text.clone(), h.value.text.clone()))
        .collect()
}

fn url_with_query(draft: &RequestDraft) -> String {
    let query: Vec<(String, String)> = draft
        .query_params
        .iter()
        .filter(|p| !p.name.text.trim().is_empty())
        .map(|p| {
            (
                p.name.text.trim().to_owned(),
                p.value.text.trim().to_owned(),
            )
        })
        .collect();
    crate::state::http::append_query(&draft.url.text, &query)
}

/// Escape a string for inclusion in a cURL single-quoted argument.
fn curl_escape(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// Escape a string for inclusion in a Python double-quoted string.
fn py_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Escape a string for inclusion in a JavaScript template literal.
fn js_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('`', "\\`").replace('$', "\\$").replace('\n', "\\n")
}

/// Escape a string for inclusion in a Go double-quoted string.
fn go_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

fn generate_curl(draft: &RequestDraft) -> String {
    use crate::curl::generate;
    generate(draft)
}

fn generate_python(draft: &RequestDraft) -> String {
    let method = draft.method.label().to_ascii_lowercase();
    let url = py_escape(&url_with_query(draft));
    let headers = headers_to_snippet(&draft.headers);

    let mut lines: Vec<String> = Vec::new();
    lines.push("import requests".to_owned());
    lines.push(String::new());
    lines.push(format!("url = \"{}\"", url));
    lines.push(format!("method = \"{}\"", method));
    if !headers.is_empty() {
        lines.push("headers = {".to_owned());
        for (name, value) in &headers {
            lines.push(format!("    \"{}\": \"{}\",", py_escape(name), py_escape(value)));
        }
        lines.push("}".to_owned());
    } else {
        lines.push("headers = None".to_owned());
    }
    lines.push(String::new());

    let body_sends = match draft.body_type {
        crate::state::BodyType::None => draft.method.sends_body(),
        _ => draft.body_type.sends_body(),
    };

    if body_sends {
        match draft.body_type {
            crate::state::BodyType::Json => {
                lines.push(format!("data = \"{}\"", py_escape(&draft.body.text)));
                lines.push("response = requests.request(method, url, headers=headers, data=data)".to_owned());
            }
            crate::state::BodyType::RawText => {
                lines.push(format!("data = \"{}\"", py_escape(&draft.body.text)));
                lines.push("response = requests.request(method, url, headers=headers, data=data)".to_owned());
            }
            crate::state::BodyType::UrlEncoded => {
                lines.push("data = {".to_owned());
                for p in &draft.params {
                    if !p.name.text.trim().is_empty() {
                        lines.push(format!("    \"{}\": \"{}\",", py_escape(&p.name.text), py_escape(&p.value.text)));
                    }
                }
                lines.push("}".to_owned());
                lines.push("response = requests.request(method, url, headers=headers, data=data)".to_owned());
            }
            _ => {
                lines.push("response = requests.request(method, url, headers=headers)".to_owned());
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

fn generate_node(draft: &RequestDraft) -> String {
    let method = draft.method.label();
    let url = js_escape(&url_with_query(draft));
    let headers = headers_to_snippet(&draft.headers);

    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("const url = `{}`;", url));
    lines.push(String::new());
    lines.push("fetch(url, {".to_owned());
    lines.push(format!("  method: \"{}\",", method));
    if !headers.is_empty() {
        lines.push("  headers: {".to_owned());
        for (name, value) in &headers {
            lines.push(format!("    \"{}\": \"{}\",", js_escape(name), js_escape(value)));
        }
        lines.push("  },".to_owned());
    }

    let body_sends = match draft.body_type {
        crate::state::BodyType::None => draft.method.sends_body(),
        _ => draft.body_type.sends_body(),
    };

    if body_sends {
        match draft.body_type {
            crate::state::BodyType::Json => {
                // Keep the exact JSON payload; pretty-print when valid, otherwise emit verbatim.
                let json = serde_json::from_str::<serde_json::Value>(&draft.body.text)
                    .ok()
                    .and_then(|val| serde_json::to_string_pretty(&val).ok())
                    .unwrap_or_else(|| draft.body.text.clone());
                lines.push(format!("  body: `{}`,", js_escape(&json)));
            }
            crate::state::BodyType::RawText => {
                lines.push(format!("  body: `{}`,", js_escape(&draft.body.text)));
            }
            crate::state::BodyType::UrlEncoded => {
                lines.push("  body: new URLSearchParams({".to_owned());
                for p in &draft.params {
                    if !p.name.text.trim().is_empty() {
                        lines.push(format!("      \"{}\": \"{}\",", js_escape(&p.name.text), js_escape(&p.value.text)));
                    }
                }
                lines.push("    }),".to_owned());
            }
            _ => {}
        }
    }

    lines.push("})".to_owned());
    lines.push("  .then(res => res.text())".to_owned());
    lines.push("  .then(text => console.log(text))".to_owned());
    lines.push("  .catch(err => console.error(err));".to_owned());
    lines.join("\n")
}

fn generate_go(draft: &RequestDraft) -> String {
    let method = draft.method.label();
    let url = go_escape(&url_with_query(draft));
    let headers = headers_to_snippet(&draft.headers);

    let mut lines: Vec<String> = Vec::new();
    lines.push("package main".to_owned());
    lines.push(String::new());
    lines.push("import (".to_owned());
    lines.push("    \"fmt\"".to_owned());
    lines.push("    \"io\"".to_owned());
    lines.push("    \"net/http\"".to_owned());
    lines.push("    \"strings\"".to_owned());
    lines.push("    \"net/url\"".to_owned());
    lines.push(")".to_owned());
    lines.push(String::new());
    lines.push("func main() {".to_owned());
    lines.push(format!("    url := \"{}\"", url));
    lines.push(format!("    req, _ := http.NewRequest(\"{}\", url, nil)", method));
    for (name, value) in &headers {
        lines.push(format!("    req.Header.Set(\"{}\", \"{}\")", go_escape(name), go_escape(value)));
    }

    let body_sends = match draft.body_type {
        crate::state::BodyType::None => draft.method.sends_body(),
        _ => draft.body_type.sends_body(),
    };

    if body_sends {
        match draft.body_type {
            crate::state::BodyType::Json | crate::state::BodyType::RawText => {
                lines.push(format!("    body := strings.NewReader(\"{}\")", go_escape(&draft.body.text)));
                lines.push("    req.Body = io.NopCloser(body)".to_owned());
            }
            crate::state::BodyType::UrlEncoded => {
                lines.push("    form := url.Values{}".to_owned());
                for p in &draft.params {
                    if !p.name.text.trim().is_empty() {
                        lines.push(format!("    form.Add(\"{}\", \"{}\")", go_escape(&p.name.text), go_escape(&p.value.text)));
                    }
                }
                lines.push("    req.Body = io.NopCloser(strings.NewReader(form.Encode()))".to_owned());
                lines.push("    req.Header.Set(\"Content-Type\", \"application/x-www-form-urlencoded\")".to_owned());
            }
            _ => {}
        }
    }

    lines.push("    client := &http.Client{}".to_owned());
    lines.push("    resp, _ := client.Do(req)".to_owned());
    lines.push("    defer resp.Body.Close()".to_owned());
    lines.push("    body, _ := io.ReadAll(resp.Body)".to_owned());
    lines.push("    fmt.Println(string(body))".to_owned());
    lines.push("}".to_owned());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{BodyType, RequestDraft};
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
        let draft = test_draft();
        let code = generate_python(&draft);
        assert!(code.contains("import requests"));
        assert!(code.contains("url = \"https://api.example.com/v1/users\""));
        assert!(code.contains("method = \"post\""));
        assert!(code.contains("\"Authorization\": \"Bearer abc123\""));
        assert!(code.contains("requests.request(method, url"));
        assert!(code.contains("data = \"{\\\"name\\\":\\\"john\\\"}\""));
    }

    #[test]
    fn generate_node_snippet() {
        let draft = test_draft();
        let code = generate_node(&draft);
        assert!(code.contains("const url = `https://api.example.com/v1/users`;"));
        assert!(code.contains("fetch(url"));
        assert!(code.contains("method: \"POST\""));
        assert!(code.contains("\"Authorization\": \"Bearer abc123\""));
        assert!(code.contains("\"name\": \"john\""));
    }

    #[test]
    fn generate_go_snippet() {
        let draft = test_draft();
        let code = generate_go(&draft);
        assert!(code.contains("url := \"https://api.example.com/v1/users\""));
        assert!(code.contains("http.NewRequest"));
        assert!(code.contains("req.Header.Set(\"Authorization\", \"Bearer abc123\")"));
    }

    #[test]
    fn generated_snippets_include_query_params() {
        let mut draft = test_draft();
        draft.query_params = vec![HeaderRow::new("page", "2")];
        for code in [
            generate_python(&draft),
            generate_node(&draft),
            generate_go(&draft),
            generate_curl(&draft),
        ] {
            assert!(code.contains("page=2"), "missing query parameter:\n{code}");
        }
    }
}
