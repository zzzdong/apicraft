//! Code generation: converts the canonical request spec into ready-to-run snippets for fifteen
//! targets. Each language lives in its own module; shared helpers resolve URL, headers and form
//! parameters through the same pipeline APICraft uses when sending.

mod c;
mod csharp;
mod dart;
mod go;
mod java;
mod kotlin;
mod node;
mod php;
mod powershell;
mod python;
mod raw;
mod ruby;
mod rust;
mod swift;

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
    PowerShell,
    Java,
    CSharp,
    Rust,
    Ruby,
    Php,
    Dart,
    Kotlin,
    Swift,
    C,
    RawHttp,
}

impl CodeGenTarget {
    pub const ALL: [Self; 15] = [
        Self::Curl,
        Self::Python,
        Self::Node,
        Self::Go,
        Self::PowerShell,
        Self::Java,
        Self::CSharp,
        Self::Rust,
        Self::Ruby,
        Self::Php,
        Self::Dart,
        Self::Kotlin,
        Self::Swift,
        Self::C,
        Self::RawHttp,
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
            Self::Ruby => "Ruby (Net::HTTP)",
            Self::Php => "PHP (cURL)",
            Self::Dart => "Dart (http)",
            Self::Kotlin => "Kotlin (HttpURLConnection)",
            Self::Swift => "Swift (URLSession)",
            Self::C => "C (libcurl)",
            Self::RawHttp => "Raw HTTP request",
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
            Self::Ruby => "ruby",
            Self::Php => "php",
            Self::Dart => "dart",
            Self::Kotlin => "kotlin",
            Self::Swift => "swift",
            Self::C => "c",
            Self::RawHttp => "raw-http",
        }
    }

    /// Built-in `rune-highlights` lexer name used to colorize generated snippets.
    pub const fn highlight_lang(self) -> &'static str {
        match self {
            Self::Curl => "bash",
            Self::Python => "python",
            Self::Node => "javascript",
            Self::Go => "go",
            Self::PowerShell => "powershell",
            Self::Java => "java",
            Self::CSharp => "csharp",
            Self::Rust => "rust",
            Self::Ruby => "ruby",
            Self::Php => "php",
            Self::Dart => "dart",
            Self::Kotlin => "kotlin",
            Self::Swift => "swift",
            Self::C => "c",
            Self::RawHttp => "http",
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
            "ruby" => Self::Ruby,
            "php" => Self::Php,
            "dart" => Self::Dart,
            "kotlin" => Self::Kotlin,
            "swift" => Self::Swift,
            "c" => Self::C,
            "raw-http" => Self::RawHttp,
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
        CodeGenTarget::Ruby => ruby::generate_ruby(spec, vars),
        CodeGenTarget::Php => php::generate_php(spec, vars),
        CodeGenTarget::Dart => dart::generate_dart(spec, vars),
        CodeGenTarget::Kotlin => kotlin::generate_kotlin(spec, vars),
        CodeGenTarget::Swift => swift::generate_swift(spec, vars),
        CodeGenTarget::C => c::generate_c(spec, vars),
        CodeGenTarget::RawHttp => raw::generate_raw(spec, vars),
    }
}

pub(super) fn compiled_headers(
    spec: &RequestSpec,
    vars: &[(String, String)],
) -> Vec<(String, String)> {
    let mut headers = spec
        .resolve_headers_and_url(vars, None)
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
        });
    // Match the default Content-Type that `RequestSpec::compile_with_effects` adds on send.
    // Multipart is excluded because generated multipart snippets construct their own boundary.
    if spec.body_sends()
        && spec.body_type != BodyType::MultipartForm
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        if let Some(content_type) = spec.body_type.content_type() {
            headers.push(("Content-Type".to_owned(), content_type.to_owned()));
        } else if spec.method.sends_body() {
            headers.push((
                "Content-Type".to_owned(),
                "text/plain; charset=utf-8".to_owned(),
            ));
        }
    }
    headers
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
    fn additional_targets_generate_expected_snippets() {
        let spec = test_draft().to_spec();

        let ruby = generate_for(&spec, &[], CodeGenTarget::Ruby);
        assert!(ruby.contains("require 'net/http'"));
        assert!(ruby.contains("Net::HTTP::Post.new(uri)"));
        assert!(ruby.contains("request[\"Authorization\"] = \"Bearer abc123\""));
        assert!(ruby.contains("request.body = \"{\\\"name\\\":\\\"john\\\"}\""));

        let php = generate_for(&spec, &[], CodeGenTarget::Php);
        assert!(php.contains("<?php"));
        assert!(php.contains("curl_init("));
        assert!(php.contains("\"Authorization: Bearer abc123\""));

        let dart = generate_for(&spec, &[], CodeGenTarget::Dart);
        assert!(dart.contains("package:http/http.dart"));
        assert!(dart.contains("http.Request('POST', url)"));
        assert!(dart.contains("request.headers['Authorization'] = 'Bearer abc123'"));
        assert!(dart.contains("request.body = '"));

        let kotlin = generate_for(&spec, &[], CodeGenTarget::Kotlin);
        assert!(kotlin.contains("java.net.HttpURLConnection"));
        assert!(kotlin.contains("connection.requestMethod = \"POST\""));
        assert!(kotlin.contains("connection.setRequestProperty(\"Authorization\""));
        assert!(kotlin.contains("Bearer abc123"));

        let swift = generate_for(&spec, &[], CodeGenTarget::Swift);
        assert!(swift.contains("import Foundation"));
        assert!(swift.contains("URLSession.shared.data(for: request)"));
        assert!(swift.contains("request.setValue(\"Bearer abc123\""));

        let c = generate_for(&spec, &[], CodeGenTarget::C);
        assert!(c.contains("#include <curl/curl.h>"));
        assert!(c.contains("curl_easy_setopt(curl, CURLOPT_CUSTOMREQUEST, \"POST\")"));
        assert!(c.contains("\"Authorization: Bearer abc123\""));

        let raw = generate_for(&spec, &[], CodeGenTarget::RawHttp);
        assert!(raw.starts_with("POST /v1/users HTTP/1.1\r\n"));
        assert!(raw.contains("Host: api.example.com\r\n"));
        assert!(raw.contains("Authorization: Bearer abc123\r\n"));
        assert!(raw.contains("Content-Type: application/json\r\n"));
        assert!(raw.contains("Content-Length: 15\r\n"));
        assert!(raw.ends_with("{\"name\":\"john\"}"));
    }

    #[test]
    fn additional_targets_handle_multipart_files() {
        let mut draft = RequestDraft::new("upload", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("https://api.example.com/upload");
        draft.body_type = BodyType::MultipartForm;
        let mut file = HeaderRow::new("file".to_owned(), String::new());
        file.is_file = true;
        file.file_path = Some(std::path::PathBuf::from("/tmp/a.bin"));
        draft.params = vec![HeaderRow::new("user".to_owned(), "alice".to_owned()), file];
        let spec = draft.to_spec();

        for target in [
            CodeGenTarget::Ruby,
            CodeGenTarget::Php,
            CodeGenTarget::Dart,
            CodeGenTarget::Kotlin,
            CodeGenTarget::Swift,
            CodeGenTarget::C,
            CodeGenTarget::RawHttp,
        ] {
            let code = generate_for(&spec, &[], target);
            assert!(
                code.contains("alice"),
                "missing field in {target:?}:\n{code}"
            );
            assert!(
                code.contains("a.bin"),
                "missing file in {target:?}:\n{code}"
            );
        }
    }

    #[test]
    fn quotes_and_multipart_crlf_are_escaped_in_generated_snippets() {
        let mut draft = test_draft();
        draft.headers = vec![HeaderRow::new("X-Quote", "a\"b")];
        let node = generate_for(&draft.to_spec(), &[], CodeGenTarget::Node);
        assert!(
            node.contains("\"X-Quote\": \"a\\\"b\""),
            "header quotes must be escaped:\n{node}"
        );

        let mut upload = RequestDraft::new("upload", None);
        upload.method = MethodChoice::Post;
        upload.url = TextEdit::new("https://api.example.com/upload");
        upload.body_type = BodyType::MultipartForm;
        let mut file = HeaderRow::new("file", "");
        file.is_file = true;
        file.file_path = Some(std::path::PathBuf::from("/tmp/a.bin"));
        upload.params = vec![HeaderRow::new("user", "alice"), file];
        let swift = generate_for(&upload.to_spec(), &[], CodeGenTarget::Swift);
        assert!(
            swift
                .lines()
                .all(|line| !line.contains("Content-Disposition")
                    || line.contains("body.append(Data(")),
            "raw CRLF leaked out of Swift string literal:\n{swift}"
        );
        assert!(
            swift.contains(r#"Content-Disposition: form-data; name=\"user\""#),
            "escaped multipart head missing:\n{swift}"
        );
    }

    #[test]
    fn target_ids_roundtrip_for_every_language() {
        for target in CodeGenTarget::ALL {
            assert_eq!(CodeGenTarget::from_id(target.id()), target);
            assert!(!target.label().is_empty());
            assert!(!target.highlight_lang().is_empty());
        }
        assert_eq!(CodeGenTarget::Curl.highlight_lang(), "bash");
        assert_eq!(CodeGenTarget::RawHttp.highlight_lang(), "http");
        assert_eq!(CodeGenTarget::CSharp.highlight_lang(), "csharp");
        assert_eq!(CodeGenTarget::Swift.highlight_lang(), "swift");
        assert_eq!(CodeGenTarget::Rust.highlight_lang(), "rust");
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

    #[test]
    fn generated_snippets_include_default_content_type_without_explicit_header() {
        let mut draft = RequestDraft::new("json", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("https://api.example.com/items");
        draft.body_type = BodyType::Json;
        draft.body = TextEdit::new("{\"a\":1}");
        let spec = draft.to_spec();
        for target in CodeGenTarget::ALL {
            let code = generate_for(&spec, &[], target);
            assert!(
                code.contains("application/json"),
                "missing default content type in {target:?}:\n{code}"
            );
        }
    }

    #[test]
    fn go_snippets_avoid_unused_imports_and_body_redeclaration() {
        let mut get = RequestDraft::new("get", None);
        get.method = MethodChoice::Get;
        get.url = TextEdit::new("https://api.example.com/items");
        let code = generate_for(&get.to_spec(), &[], CodeGenTarget::Go);
        assert!(
            !code.contains("\"strings\""),
            "GET snippet must not import unused strings:\n{code}"
        );

        let mut post = RequestDraft::new("post", None);
        post.method = MethodChoice::Post;
        post.url = TextEdit::new("https://api.example.com/items");
        post.body_type = BodyType::Json;
        post.body = TextEdit::new("{\"a\":1}");
        let code = generate_for(&post.to_spec(), &[], CodeGenTarget::Go);
        assert!(
            !code.contains("body := strings.NewReader"),
            "request body should not share the response `body` variable:\n{code}"
        );
        assert!(code.contains("bodyReader := strings.NewReader"), "{code}");
        assert!(code.contains("body, _ := io.ReadAll(resp.Body)"), "{code}");
    }

    #[test]
    fn go_multipart_snippet_uses_the_real_file_path_and_unique_variables() {
        let mut draft = RequestDraft::new("upload", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("https://api.example.com/upload");
        draft.body_type = BodyType::MultipartForm;
        let mut file = HeaderRow::new("file", "");
        file.is_file = true;
        file.file_path = Some(std::path::PathBuf::from("/tmp/a.bin"));
        let file2 = {
            let mut f = file.clone();
            f.name = TextEdit::new("file2");
            f.file_path = Some(std::path::PathBuf::from("/tmp/b.bin"));
            f
        };
        draft.params = vec![file, file2];
        let code = generate_for(&draft.to_spec(), &[], CodeGenTarget::Go);
        assert!(code.contains("os.Open(\"/tmp/a.bin\")"), "{code}");
        assert!(code.contains("os.Open(\"/tmp/b.bin\")"), "{code}");
        assert!(!code.contains("path/to/file"), "{code}");
        assert!(code.contains("part0") && code.contains("part1"), "{code}");
    }

    #[test]
    fn ruby_multipart_escapes_quotes_only_once() {
        let mut draft = RequestDraft::new("upload", None);
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new("https://api.example.com/upload");
        draft.body_type = BodyType::MultipartForm;
        draft.params = vec![HeaderRow::new("a\"b", "say \"hi\"")];
        let code = generate_for(&draft.to_spec(), &[], CodeGenTarget::Ruby);
        assert!(
            code.contains("name=\\\"a\\\"b\\\""),
            "name should be escaped once:\n{code}"
        );
        assert!(
            !code.contains("name=\\\"a\\\\\\\"b\\\""),
            "name must not be double-escaped:\n{code}"
        );
        assert!(code.contains("say \\\"hi\\\""), "{code}");
        assert!(!code.contains("say \\\\\\\"hi"), "{code}");
    }

    #[test]
    fn csharp_preserves_explicit_custom_content_type() {
        let mut draft = test_draft();
        draft.headers = vec![
            HeaderRow::new(
                "Content-Type".to_owned(),
                "application/vnd.api+json".to_owned(),
            ),
            HeaderRow::new("X-Trace".to_owned(), "1".to_owned()),
        ];
        let code = generate_for(&draft.to_spec(), &[], CodeGenTarget::CSharp);
        assert!(code.contains("application/vnd.api+json"), "{code}");
        assert!(
            code.contains("request.Content!.Headers.TryAddWithoutValidation(\"Content-Type\""),
            "custom content type must override StringContent's default:\n{code}"
        );
    }
}
