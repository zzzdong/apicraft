use super::*;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use crate::codegen::{CodeGenTarget, generate_for};
use crate::state::{
    AppSettings, BodyType, Cookie, CookieJar, Dialog, HeaderRow, MethodChoice, RequestDraft,
    RequestTab, ResponseTab, ResponseView,
};

#[test]
fn binary_multipart_upload_reaches_server_byte_for_byte() {
    let dir = std::env::temp_dir().join(format!("apicraft-e2e-mp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("payload.bin");
    let binary: Vec<u8> = (0u8..=255).collect();
    std::fs::write(&file_path, &binary).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind upload server");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let captured = std::sync::mpsc::channel::<Vec<u8>>();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept upload");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("read header");
            let trimmed = line.trim_end();
            if trimmed.is_empty() {
                break;
            }
            if let Some((name, value)) = trimmed.split_once(':') {
                headers.push((name.trim().to_owned(), value.trim().to_owned()));
            }
        }
        let length = header(&headers, "content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .expect("content-length");
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body).expect("read body");
        captured.0.send(body).ok();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .expect("write reply");
    });

    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new(format!("{base}/upload"));
        draft.body_type = BodyType::MultipartForm;
        let mut file = HeaderRow::new("payload", "");
        file.is_file = true;
        file.file_path = Some(file_path.clone());
        draft.params = vec![HeaderRow::new("title", "binary"), file];
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    assert_eq!(
        rt.state
            .active_draft()
            .unwrap()
            .response
            .as_ref()
            .unwrap()
            .body,
        "ok"
    );
    server.join().expect("server thread");
    let body = captured.1.recv().expect("upload body");
    assert!(body.windows(binary.len()).any(|window| window == binary));
    assert!(String::from_utf8_lossy(&body).contains("name=\"title\""));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cookie_attributes_are_parsed_and_applied_once() {
    let jar = CookieJar::default();
    let cookie = Cookie::parse(
        "sid=abc; Path=/api; Max-Age=3600; HttpOnly; Secure",
        "https://api.example.com/api/v1/users",
    )
    .expect("parse cookie");
    assert_eq!(cookie.name, "sid");
    assert_eq!(cookie.value, "abc");
    assert_eq!(cookie.path, "/api");
    assert_eq!(cookie.max_age, Some(3600));
    assert!(cookie.http_only && cookie.secure && cookie.host_only);

    let mut jar = jar;
    jar.set_cookie(cookie);
    assert_eq!(
        jar.cookie_header("api.example.com", "/api/v1/items", true)
            .as_deref(),
        Some("sid=abc")
    );
    assert!(
        jar.cookie_header("api.example.com", "/api/v1/items", false)
            .is_none(),
        "secure cookies are not sent over HTTP"
    );
    assert!(
        jar.cookie_header("api.example.com", "/other", true)
            .is_none(),
        "default cookie path is /api"
    );
    assert!(
        jar.cookie_header("evil.example.com", "/api/v1/items", true)
            .is_none(),
        "host-only cookies do not match sibling hosts"
    );

    let expired = Cookie::parse(
        "sid=abc; Path=/api; Max-Age=0",
        "https://api.example.com/api",
    )
    .expect("parse expired cookie");
    jar.set_cookie(expired);
    assert!(jar.cookies.is_empty(), "expired cookies are removed");

    // RFC 6265 default path is the directory of the request path.
    let default_path = Cookie::parse("a=1", "http://example.com/foo/bar").expect("parse cookie");
    assert_eq!(default_path.path, "/foo");
    assert!(default_path.matches_path("/foo/baz"));
    assert!(!default_path.matches_path("/foobar"));

    let domain_cookie = Cookie::parse("a=1; Domain=example.com", "http://api.example.com/x")
        .expect("parse domain cookie");
    assert!(!domain_cookie.host_only);
    assert!(domain_cookie.matches_domain("sub.example.com"));
    assert!(!domain_cookie.matches_domain("notexample.com"));
}

#[test]
fn set_cookie_is_processed_once_per_response() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind cookie server");
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<Captured>();
    let server = thread::spawn(move || {
        for index in 0..3 {
            let (mut stream, _) = listener.accept().expect("accept");
            tx.send(read_request(&stream)).ok();
            let response = if index == 0 {
                "HTTP/1.1 200 OK\r\nSet-Cookie: sid=abc; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            };
            stream.write_all(response.as_bytes()).expect("reply");
        }
    });

    let mut rt = runtime();
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("http://{addr}/first"));
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    // Poll several frames without sending; the cookie must not be re-processed with a new timestamp.
    for _ in 0..5 {
        rt.frame(0.05);
    }
    assert_eq!(rt.state.cookie_jar.cookies.len(), 1);
    let created_at = rt.state.cookie_jar.cookies[0].created_at;

    rt.update(|s, _| {
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("http://{addr}/second"));
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    assert_eq!(rt.state.cookie_jar.cookies.len(), 1);
    assert_eq!(rt.state.cookie_jar.cookies[0].created_at, created_at);
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("http://{addr}/third"));
    });
    rt.click("send");
    wait_for_reply(&mut rt);

    server.join().expect("server thread");
    let first = rx.recv().expect("first request");
    let second = rx.recv().expect("second request");
    let third = rx.recv().expect("third request");
    assert!(header(&first.headers, "cookie").is_none());
    assert_eq!(
        header(&second.headers, "cookie").as_deref(),
        Some("sid=abc")
    );
    assert_eq!(header(&third.headers, "cookie").as_deref(), Some("sid=abc"));
}

#[test]
fn history_replay_restores_the_request_not_the_response() {
    let server = TestServer::start(1);
    let replay_url = server.url("/replay");
    let mut rt = runtime();
    let sent_headers = vec![HeaderRow::new("X-Original", "from-request")];
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new(replay_url.clone());
        draft.headers = sent_headers;
        draft.body = TextEdit::new("original-body");
        draft.body_type = BodyType::RawText;
        draft.query_params = vec![HeaderRow::new("page", "7")];
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    server.join();

    let entry = rt.state.history.last().expect("history entry").clone();
    assert_eq!(
        entry.response_body,
        "method=POST\npath=/replay?page=7\nbody=original-body\nx-test=<none>"
    );

    // Mutate the draft before replaying.
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Get;
        draft.url = TextEdit::new("http://changed.invalid");
        draft.headers = vec![HeaderRow::new("X-Changed", "yes")];
        draft.body = TextEdit::new("changed-body");
        draft.query_params = vec![];
    });
    rt.update(|s, _| s.replay_history_entry(entry.id));
    let draft = rt.state.active_draft().unwrap();
    assert_eq!(draft.method, MethodChoice::Post);
    assert_eq!(draft.url.text, replay_url);
    assert_eq!(draft.body.text, "original-body");
    assert_eq!(draft.body_type, BodyType::RawText);
    assert_eq!(draft.query_params.len(), 1);
    assert_eq!(draft.query_params[0].name.text, "page");
    assert_eq!(draft.query_params[0].value.text, "7");
    assert_eq!(draft.headers.len(), 1);
    assert_eq!(draft.headers[0].name.text, "X-Original");
    assert_eq!(draft.headers[0].value.text, "from-request");
    assert_eq!(draft.active_tab, RequestTab::Headers);
}

#[test]
fn codegen_target_picker_exposes_all_targets_and_drives_generate_button() {
    let mut rt = runtime();
    assert!(rt.find("codegen-target-picker-trigger").is_some());
    rt.click("codegen-target-picker-trigger");
    rt.frame(0.0);
    for index in 0..CodeGenTarget::ALL.len() {
        assert!(
            rt.find(&format!("codegen-target-picker-option-{index}"))
                .is_some(),
            "target option {index} is exposed"
        );
    }
    rt.click("codegen-target-picker-option-3"); // Go
    rt.frame(0.0);
    assert_eq!(rt.state.codegen_target, CodeGenTarget::Go);
    rt.click("generate-code");
    rt.frame(0.0);
    match &rt.state.dialog {
        Some(Dialog::CodeGen { target, code }) => {
            assert_eq!(*target, CodeGenTarget::Go);
            assert!(code.contains("http.NewRequest"), "{code}");
        }
        _ => panic!("expected generated code dialog"),
    }
    assert!(rt.find("codegen-dialog").is_some());
    assert!(rt.find("codegen-copy").is_some());
}

#[test]
fn codegen_covers_multipart_and_auth_across_targets() {
    let mut draft = RequestDraft::new("upload", None);
    draft.method = MethodChoice::Post;
    draft.url = TextEdit::new("https://api.test/upload");
    draft.body_type = BodyType::MultipartForm;
    let mut file = HeaderRow::new("file", "");
    file.is_file = true;
    file.file_path = Some(std::path::PathBuf::from("C:/tmp/a.bin"));
    file.file_name = Some("a.bin".to_owned());
    draft.params = vec![HeaderRow::new("title", "hello"), file];
    draft.auth.auth_type = crate::state::AuthType::ApiKey;
    draft.auth.api_key = TextEdit::new("X-Key");
    draft.auth.api_key_value = TextEdit::new("secret");
    let spec = draft.to_spec();
    for target in CodeGenTarget::ALL {
        let code = generate_for(&spec, &[], target);
        assert!(
            code.contains("X-Key"),
            "missing api key in {target:?}:\n{code}"
        );
        assert!(
            code.contains("hello"),
            "missing form text in {target:?}:\n{code}"
        );
        assert!(
            code.contains("a.bin"),
            "missing file name in {target:?}:\n{code}"
        );
    }
}

#[test]
fn digest_authorization_matches_rfc_2617_examples() {
    let headers = vec![(
        "WWW-Authenticate".to_owned(),
        r#"Digest realm="testrealm@host.com", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", qop="auth,auth-int""#
            .to_owned(),
    )];
    let auth = crate::state::draft::build_digest_authorization(
        &headers,
        &::http::Method::GET,
        "http://127.0.0.1/dir/index.html",
        "Mufasa",
        "Circle Of Life",
    )
    .expect("digest auth");
    assert!(auth.contains("qop=\"auth\""));
    assert!(auth.contains("nc=00000001"));
    assert!(auth.contains("username=\"Mufasa\""));

    let legacy = vec![(
        "WWW-Authenticate".to_owned(),
        r#"Digest realm="testrealm@host.com", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093""#
            .to_owned(),
    )];
    let auth = crate::state::draft::build_digest_authorization(
        &legacy,
        &::http::Method::GET,
        "http://127.0.0.1/dir/index.html",
        "Mufasa",
        "Circle Of Life",
    )
    .expect("digest auth without qop");
    assert!(!auth.contains("qop="));
    assert!(!auth.contains("nc="));
    assert!(auth.contains("response=\"670fd8c2df070c60b045671b8b24ff02\""));
}

#[test]
fn openapi_and_postman_imports_populate_the_collection_tree() {
    let mut rt = runtime();
    let openapi_json = r#"
{
  "swagger": "2.0",
  "info": { "title": "Sample", "version": "1.0" },
  "host": "api.example.com",
  "basePath": "/v1",
  "schemes": ["https"],
  "paths": {
    "/users/{id}": {
      "get": {
        "operationId": "getUser",
        "parameters": [
          { "name": "id", "in": "path", "required": true },
          { "name": "expand", "in": "query", "required": true }
        ]
      }
    }
  }
}
"#;
    let parsed = crate::openapi::parse_openapi(openapi_json).expect("parse swagger");
    let folder_id = crate::openapi::import_openapi_parsed(&mut rt.state, parsed);
    let folder = rt
        .state
        .active_workspace()
        .tree
        .iter()
        .find(|node| node.id() == folder_id)
        .expect("imported folder");
    let crate::state::TreeNode::Folder { children, .. } = folder else {
        panic!("expected folder");
    };
    assert_eq!(children.len(), 1);
    let crate::state::TreeNode::Request { draft, .. } = &children[0] else {
        panic!("expected request");
    };
    assert_eq!(draft.url.text, "{{base_url}}/users/{{id}}");
    assert!(
        rt.state
            .active_environment_vars()
            .iter()
            .any(|(key, value)| { key == "base_url" && value == "https://api.example.com/v1" })
    );
    assert_eq!(draft.query_params.len(), 1);
    assert_eq!(draft.query_params[0].name.text, "expand");

    let postman_json = r#"
{
  "info": { "name": "Postman Sample" },
  "item": [
    {
      "name": "Create",
      "request": {
        "method": "POST",
        "url": "https://api.example.com/items",
        "body": { "mode": "raw", "raw": "{\"x\":1}" }
      }
    }
  ]
}
"#;
    let parsed = crate::postman::parse_postman_collection(postman_json).expect("parse postman");
    assert_eq!(parsed.name.as_deref(), Some("Postman Sample"));
    let folder_id = crate::postman::import_postman_items(&mut rt.state, parsed.items, parsed.name);
    let folder = rt
        .state
        .active_workspace()
        .tree
        .iter()
        .find(|node| node.id() == folder_id)
        .expect("imported postman folder");
    let crate::state::TreeNode::Folder { children, .. } = folder else {
        panic!("expected folder");
    };
    assert_eq!(children.len(), 1);
    let crate::state::TreeNode::Request { draft, .. } = &children[0] else {
        panic!("expected request");
    };
    assert_eq!(draft.method, MethodChoice::Post);
    assert_eq!(draft.body_type, BodyType::RawText);
    assert_eq!(draft.body.text, "{\"x\":1}");
}

#[test]
fn response_tab_is_typed_and_drives_ui_state() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "[]".to_owned(),
            raw_body: Vec::new(),
            bytes_received: 2,
            body_file: None,
            headers: vec![],
            duration_ms: 1,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new("[]");
        s.response_body_view = ResponseTab::Headers;
    });
    rt.frame(0.0);
    assert!(rt.find("response-headers-panel").is_some());
    rt.click("response-tab-raw");
    rt.frame(0.0);
    assert_eq!(rt.state.response_body_view, ResponseTab::Raw);
}

#[test]
fn settings_draft_rejects_invalid_mtls_pairing() {
    let mut draft = crate::state::SettingsDraft::from_settings(&AppSettings::default());
    draft.client_cert_path = TextEdit::new("/tmp/cert.pem");
    let settings = draft.apply();
    assert!(!settings.client_cert_path.is_empty());
    assert!(settings.client_key_path.is_empty());
    assert!(
        crate::net::tls::client_config(
            false,
            Some(std::path::Path::new(&settings.client_cert_path)),
            None
        )
        .is_err()
    );
}

#[test]
fn postman_export_roundtrips_collection_requests() {
    let mut state = PostmanState::default();
    let post_id = state.request_id_named("Post echo").unwrap();
    state.open_request(post_id);
    {
        let draft = state.active_draft_mut().unwrap();
        draft.url = TextEdit::new("{{base_url}}/items");
        draft.query_params = vec![
            HeaderRow::new("page", "2"),
            HeaderRow::new("q", "hello world"),
        ];
        draft.body_type = BodyType::Json;
        draft.body = TextEdit::new("{\"name\":\"john\"}");
        draft.headers = vec![
            HeaderRow::new("X-Trace", "1"),
            HeaderRow::new("Content-Type", "application/json"),
        ];
        draft.auth.auth_type = crate::state::AuthType::BearerToken;
        draft.auth.token = TextEdit::new("{{token}}");
        draft.description = TextEdit::new("Create item");
    }
    let json = crate::postman::export_workspace_collection(state.active_workspace()).unwrap();
    let document: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        document["info"]["schema"],
        "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
    );
    assert_eq!(document["info"]["name"], "Default");

    let parsed = crate::postman::parse_postman_collection(&json).expect("parse exported");
    let mut target = PostmanState::default();
    let (folder_id, name) = crate::postman::import_parsed_postman(&mut target, parsed);
    assert_eq!(name, "Default");
    let imported = target
        .active_workspace()
        .tree
        .iter()
        .find(|node| node.id() == folder_id)
        .expect("imported folder");
    let crate::state::TreeNode::Folder { children, .. } = imported else {
        panic!("expected folder");
    };
    let crate::state::TreeNode::Folder {
        children: requests, ..
    } = &children[0]
    else {
        panic!("expected nested starter folder");
    };
    let crate::state::TreeNode::Request { draft, .. } = requests
        .iter()
        .find(|node| node.name() == "Post echo")
        .expect("Post echo roundtripped")
    else {
        panic!("expected request");
    };
    assert_eq!(draft.url.text, "{{base_url}}/items");
    let query: Vec<(String, String)> = draft
        .query_params
        .iter()
        .filter(|row| !row.name.text.is_empty())
        .map(|row| (row.name.text.clone(), row.value.text.clone()))
        .collect();
    assert_eq!(
        query,
        vec![
            ("page".to_owned(), "2".to_owned()),
            ("q".to_owned(), "hello world".to_owned()),
        ]
    );
    assert_eq!(draft.body_type, BodyType::Json);
    assert_eq!(draft.body.text, "{\"name\":\"john\"}");
    assert_eq!(draft.auth.auth_type, crate::state::AuthType::BearerToken);
    assert_eq!(draft.auth.token.text, "{{token}}");
    assert_eq!(draft.description.text, "Create item");
    assert!(draft.headers.iter().any(|h| h.name.text == "X-Trace"));
}

#[test]
fn postman_import_maps_collection_variables_to_environment() {
    let json = r#"
{
  "info": { "name": "Variables API", "schema": "v2.1" },
  "variable": [
    { "key": "baseUrl", "value": "https://api.example.com" },
    { "key": "disabled_var", "value": "nope", "disabled": true }
  ],
  "item": [
    {
      "name": "List",
      "request": { "method": "GET", "url": "{{baseUrl}}/items" }
    }
  ]
}
"#;
    let parsed = crate::postman::parse_postman_collection(json).expect("parse");
    assert_eq!(
        parsed.variables,
        vec![("baseUrl".to_owned(), "https://api.example.com".to_owned())]
    );
    let mut state = PostmanState::default();
    let before_envs = state.active_workspace().environments.len();
    let (folder_id, _) = crate::postman::import_parsed_postman(&mut state, parsed);
    assert!(folder_id > 0);
    let envs = &state.active_workspace().environments;
    assert_eq!(envs.len(), before_envs + 1);
    let created = envs.last().unwrap();
    assert_eq!(created.name, "Variables API variables");
    assert!(state.active_environment_id == Some(created.id));
    let vars = state.active_environment_vars();
    assert!(vars.contains(&("baseUrl".to_owned(), "https://api.example.com".to_owned())));
}
