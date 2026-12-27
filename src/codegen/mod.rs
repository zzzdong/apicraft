//! Code generation: converts the canonical request spec into ready-to-run snippets for eight
//! targets. Each language lives in its own module; shared helpers resolve URL, headers and form
//! parameters through the same pipeline APICraft uses when sending.

mod csharp;
mod go;
mod java;
mod node;
mod powershell;
mod python;
mod rust;

use serde::{Deserialize, Serialize};

use crate::state::{KvPair, PostmanState, RequestSpec, http::substitute_variables};

/// Target language for code generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodeGenTarget {
    #[default]
    Curl,
    Python,
    Node,
    Go,
    PowerShell,
    Java,
    CSharp,
    Rust,
}

impl CodeGenTarget {
    pub const ALL: [Self; 8] = [
        Self::Curl,
        Self::Python,
        Self::Node,
        Self::Go,
        Self::PowerShell,
        Self::Java,
        Self::CSharp,
        Self::Rust,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Curl => "cURL",
            Self::Python => "Python (requests)",
            Self::Node => "Node.js (fetch)",
            Self::Go => "Go (net/http)",
            Self::PowerShell => "PowerShell (Invoke-RestMethod)",
            Self::Java => "Java (HttpClient)",
            Self::CSharp => "C# (HttpClient)",
            Self::Rust => "Rust (reqwest)",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Curl => "curl",
            Self::Python => "python",
            Self::Node => "node",
            Self::Go => "go",
            Self::PowerShell => "powershell",
            Self::Java => "java",
            Self::CSharp => "csharp",
            Self::Rust => "rust",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "python" => Self::Python,
            "node" => Self::Node,
            "go" => Self::Go,
            "powershell" => Self::PowerShell,
            "java" => Self::Java,
            "csharp" => Self::CSharp,
            "rust" => Self::Rust,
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
        CodeGenTarget::Python => python::generate_python(spec, vars),
        CodeGenTarget::Node => node::generate_node(spec, vars),
        CodeGenTarget::Go => go::generate_go(spec, vars),
        CodeGenTarget::PowerShell => powershell::generate_powershell(spec, vars),
        CodeGenTarget::Java => java::generate_java(spec, vars),
        CodeGenTarget::CSharp => csharp::generate_csharp(spec, vars),
        CodeGenTarget::Rust => rust::generate_rust(spec, vars),
    }
}

pub(super) fn compiled_headers(
    spec: &RequestSpec,
    vars: &[(String, String)],
) -> Vec<(String, String)> {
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

pub(super) fn compiled_url(spec: &RequestSpec, vars: &[(String, String)]) -> String {
    spec.resolve_headers_and_url(vars, None)
        .map(|head| head.url)
        .unwrap_or_else(|_| substitute_variables(&spec.url, vars))
}

pub(super) fn substituted_params(
    params: &[KvPair],
    vars: &[(String, String)],
) -> Vec<(String, String)> {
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
        for target in CodeGenTarget::ALL {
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

    #[test]
    fn new_targets_generate_expected_snippets() {
        let spec = test_draft().to_spec();
        let powershell = generate_for(&spec, &[], CodeGenTarget::PowerShell);
        assert!(powershell.contains("Invoke-RestMethod"));
        assert!(powershell.contains("https://api.example.com/v1/users"));
        assert!(powershell.contains("Authorization"));
        assert!(powershell.contains("Bearer abc123"));

        let java = generate_for(&spec, &[], CodeGenTarget::Java);
        assert!(java.contains("HttpClient"));
        assert!(java.contains("HttpRequest.newBuilder()"));
        assert!(java.contains("HttpMethod") || java.contains(".method(\"POST\""));
        assert!(java.contains("Bearer abc123"));

        let csharp = generate_for(&spec, &[], CodeGenTarget::CSharp);
        assert!(csharp.contains("HttpClient"));
        assert!(csharp.contains("HttpMethod.Post"));
        assert!(csharp.contains("TryAddWithoutValidation(\"Authorization\""));
        assert!(csharp.contains("Bearer abc123"));

        let rust = generate_for(&spec, &[], CodeGenTarget::Rust);
        assert!(rust.contains("reqwest::blocking::Client"));
        assert!(rust.contains("reqwest::Method::POST"));
        assert!(rust.contains(".header(\"Authorization\""));
        assert!(rust.contains("Bearer abc123"));
    }

    #[test]
    fn target_ids_roundtrip_for_every_language() {
        for target in CodeGenTarget::ALL {
            assert_eq!(CodeGenTarget::from_id(target.id()), target);
            assert!(!target.label().is_empty());
        }
    }

    #[test]
    fn raw_xml_and_javascript_bodies_appear_in_every_target() {
        for (body_type, content_type, payload) in [
            (BodyType::Xml, "application/xml", "<root><a>1</a></root>"),
            (
                BodyType::JavaScript,
                "application/javascript",
                "console.log(1);",
            ),
        ] {
            let mut draft = RequestDraft::new("raw", None);
            draft.method = MethodChoice::Post;
            draft.url = TextEdit::new("https://api.example.com/raw");
            draft.body_type = body_type;
            draft.body = TextEdit::new(payload);
            let spec = draft.to_spec();
            assert_eq!(spec.body_type.content_type(), Some(content_type));
            for target in CodeGenTarget::ALL {
                let code = generate_for(&spec, &[], target);
                assert!(
                    code.contains(payload),
                    "missing {body_type:?} body in {target:?}:\n{code}"
                );
            }
        }
    }
}
