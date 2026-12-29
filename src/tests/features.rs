use super::*;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use crate::state::{AppSettings, Dialog, ProxyMode};

fn spawn_proxy() -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind proxy");
    let addr = listener.local_addr().expect("proxy addr");
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("proxy accept");
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut request_line = String::new();
        reader.read_line(&mut request_line).expect("request line");
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("header line");
            if line.trim().is_empty() {
                break;
            }
        }
        assert!(
            request_line.starts_with("GET http://example.invalid/proxied HTTP/1.1"),
            "expected absolute-form proxy request, got: {request_line}"
        );
        let body = "served-by-proxy";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).expect("proxy reply");
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn custom_proxy_routes_requests_through_hyper_proxy_connector() {
    let (proxy_url, proxy_thread) = spawn_proxy();
    let mut rt = runtime();
    rt.update(|s, _| {
        s.settings = AppSettings {
            proxy_mode: ProxyMode::Custom,
            proxy_url: proxy_url.clone(),
            no_proxy: String::new(),
            ignore_ssl_errors: false,
            ..AppSettings::default()
        };
        s.active_draft_mut().unwrap().url = TextEdit::new("http://example.invalid/proxied");
    });
    rt.click("send");
    wait_for_reply(&mut rt);

    let response = rt.state.active_draft().unwrap().response.as_ref().unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body, "served-by-proxy");
    proxy_thread.join().expect("proxy thread");
}

#[test]
fn settings_dialog_configures_proxy_and_ssl_verification() {
    let mut rt = runtime();
    assert!(
        rt.find("open-settings").is_some(),
        "settings icon button is laid out"
    );
    rt.click("open-settings");
    rt.frame(0.0);
    assert!(rt.find("settings-dialog").is_some());
    assert!(rt.find("settings-proxy-row").is_some());
    assert!(rt.find("settings-ssl-row").is_some());
    assert!(rt.find("settings-proxy-url").is_some());
    assert!(rt.find("settings-no-proxy").is_some());

    rt.click("settings-proxy-picker-trigger");
    rt.frame(0.0);
    assert!(
        rt.find("settings-proxy-picker-option-2").is_some(),
        "proxy mode picker lists the Custom option"
    );
    rt.click("settings-proxy-picker-option-2");
    rt.frame(0.0);

    rt.update(|s, _| {
        if let Some(Dialog::Settings(draft)) = &mut s.dialog {
            draft.proxy_url = TextEdit::new("http://127.0.0.1:8080");
            draft.no_proxy = TextEdit::new("localhost");
            draft.ignore_ssl_errors = true;
        }
    });
    rt.click("dialog-save");
    rt.frame(0.0);
    assert!(rt.state.dialog.is_none());
    assert_eq!(rt.state.settings.proxy_mode, ProxyMode::Custom);
    assert_eq!(rt.state.settings.proxy_url, "http://127.0.0.1:8080");
    assert_eq!(rt.state.settings.no_proxy, "localhost");
    assert!(rt.state.settings.ignore_ssl_errors);
}

#[test]
fn import_dialog_pastes_curl_as_new_request_and_postman_json() {
    let mut rt = runtime();
    let initial_tabs = rt.state.open_tabs.clone();
    assert!(
        rt.find("open-import").is_some(),
        "import button is laid out in the sidebar"
    );
    rt.click("open-import");
    rt.frame(0.0);
    assert!(rt.find("import-dialog").is_some());
    assert!(rt.find("import-curl-input").is_some());
    assert!(rt.find("import-tab-curl").is_some());
    assert!(rt.find("import-tab-postman").is_some());
    assert!(rt.find("import-tab-openapi").is_some());
    assert!(rt.find("import-openapi").is_none());

    rt.update(|s, _| {
        s.dialog = Some(Dialog::Import {
            source: ImportSource::Curl,
            curl: Box::new(TextEdit::new(
                "curl -X POST 'http://127.0.0.1:8787/imported' -H 'X-From: curl' -d 'hello=curl'",
            )),
            postman: Box::new(TextEdit::new("")),
            openapi: Box::new(TextEdit::new("")),
            error: None,
        });
    });
    rt.frame(0.0);
    rt.click("import-submit");
    rt.frame(0.0);

    assert!(rt.state.dialog.is_none());
    assert_eq!(rt.state.open_tabs.len(), initial_tabs.len() + 1);
    let imported_id = rt.state.active_request_id;
    assert!(!initial_tabs.contains(&imported_id));
    let draft = rt.state.active_draft().unwrap();
    assert_eq!(draft.name, "POST imported");
    assert_eq!(draft.method, crate::state::MethodChoice::Post);
    assert_eq!(draft.url.text, "http://127.0.0.1:8787/imported");
    assert_eq!(draft.headers[0].name.text, "X-From");
    assert_eq!(draft.headers[0].value.text, "curl");
    assert_eq!(draft.body.text, "hello=curl");
    let generated = rt.state.generated_curl();
    assert!(generated.contains("--data-raw 'hello=curl'"), "{generated}");
    assert!(generated.contains("'http://127.0.0.1:8787/imported'"));

    // The sidebar import button opens the same dialog, switched to Postman JSON.
    rt.click("open-import");
    rt.frame(0.0);
    assert!(rt.find("import-dialog").is_some());
    rt.click("import-tab-postman");
    rt.frame(0.0);
    assert!(rt.find("import-postman-input").is_some());
    assert!(rt.find("import-postman-file").is_some());

    // Invalid input stays in the dialog with an error callout.
    rt.update(|s, _| {
        if let Some(Dialog::Import { postman, .. }) = &mut s.dialog {
            **postman = TextEdit::new("not json");
        }
    });
    rt.click("import-submit");
    rt.frame(0.0);
    assert!(rt.find("import-error").is_some());
    assert!(rt.state.dialog.is_some());

    // Pasting a Postman Collection v2.1 JSON imports its requests under a new folder.
    rt.update(|s, _| {
        if let Some(Dialog::Import { postman, .. }) = &mut s.dialog {
            **postman = TextEdit::new(
                r#"{"info":{"name":"Pasted API"},"item":[{"name":"Ping","request":{"method":"GET","url":"https://example.com/ping"}}]}"#,
            );
        }
    });
    rt.click("import-submit");
    rt.frame(0.0);
    assert!(rt.state.dialog.is_none());
    assert!(
        rt.state
            .active_workspace()
            .tree
            .iter()
            .any(|node| node.name() == "Pasted API"),
        "Postman collection folder was created"
    );

    // OpenAPI tab supports pasting JSON/YAML or choosing a file.
    rt.click("open-import");
    rt.frame(0.0);
    rt.click("import-tab-openapi");
    rt.frame(0.0);
    assert!(rt.find("import-openapi-input").is_some());
    assert!(rt.find("import-openapi-file").is_some());
    rt.update(|s, _| {
        if let Some(Dialog::Import { openapi, .. }) = &mut s.dialog {
            **openapi = TextEdit::new(
                r#"{"openapi":"3.0.0","info":{"title":"Spec API","version":"1.0"},"paths":{"/ping":{"get":{"operationId":"ping"}}}}"#,
            );
        }
    });
    rt.click("import-submit");
    rt.frame(0.0);
    assert!(rt.state.dialog.is_none());
    assert!(
        rt.state
            .active_workspace()
            .tree
            .iter()
            .any(|node| node.name() == "Spec API"),
        "OpenAPI folder was created"
    );
}

#[test]
fn request_bar_code_generation_button_sits_next_to_send() {
    let mut rt = runtime();
    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let bar = find("request-bar").expect("request bar").rect;
    let generate = find("generate-code").expect("generate code button").rect;
    let send = find("send").expect("send button").rect;
    assert!(
        generate[0] >= bar[0] && generate[0] + generate[2] <= bar[0] + bar[2],
        "generate button stays inside the request bar"
    );
    assert!(
        generate[0] < send[0],
        "generate button sits immediately before Send"
    );
    rt.click("generate-code");
    rt.frame(0.0);
    assert!(rt.find("codegen-dialog").is_some());
}

#[test]
fn workspace_import_export_buttons_are_exposed_with_tooltips() {
    let rt = runtime();
    let elements = rt.elements();
    for key in [
        "import-workspace",
        "export-workspace",
        "open-settings",
        "open-import",
        "generate-code",
    ] {
        let element = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing button {key}"));
        assert!(element.help.is_some(), "{key} needs a tooltip");
    }
}

#[test]
fn auto_save_writes_and_restores_state_file() {
    let mut rt = runtime();
    let dir = std::env::temp_dir().join(format!("apicraft-autosave-{}", std::process::id()));
    rt.update(|s, _| {
        s.data_dir = Some(dir.clone());
        s.active_draft_mut().unwrap().url = TextEdit::new("http://autosave.local/check");
        s.last_save_check = 0.0;
    });
    rt.frame(0.6);
    assert!(
        rt.state.storage_error.is_none(),
        "{:?}",
        rt.state.storage_error
    );

    let file = crate::store::state_file(&dir);
    assert!(file.exists(), "auto-save wrote state.json");

    let mut restored = PostmanState::default();
    assert!(restored.load_from_disk(&file).expect("reload state"));
    assert_eq!(
        restored.active_draft().unwrap().url.text,
        "http://autosave.local/check"
    );
    std::fs::remove_dir_all(&dir).ok();
}

fn spawn_streaming_server(bytes: usize, delay: Duration) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind streaming server");
    let addr = listener.local_addr().expect("server addr");
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("read head");
            if line.trim().is_empty() {
                break;
            }
        }
        thread::sleep(delay);
        let head =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {bytes}\r\nConnection: close\r\n\r\n");
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let chunk = vec![b'x'; 64 * 1024];
        let mut sent = 0;
        while sent < bytes {
            let take = (bytes - sent).min(chunk.len());
            if stream.write_all(&chunk[..take]).is_err() {
                return;
            }
            sent += take;
        }
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn large_response_streams_to_a_file_instead_of_memory() {
    let size = 3 * 1024 * 1024;
    let (base, server) = spawn_streaming_server(size, Duration::ZERO);
    let mut rt = runtime();
    rt.update(|s, _| {
        s.settings.memory_limit_mb = 1;
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("{base}/large"));
    });
    rt.click("send");
    wait_for_reply(&mut rt);

    let response = rt
        .state
        .active_draft()
        .unwrap()
        .response
        .clone()
        .expect("response");
    assert_eq!(response.status, 200);
    assert_eq!(response.bytes_received, size as u64);
    assert_eq!(response.body.len(), crate::state::MAX_PREVIEW_BYTES);
    let path = response.body_file.expect("body streamed to disk");
    assert_eq!(std::fs::metadata(&path).expect("file").len(), size as u64);
    assert!(rt.find("response-file-row").is_some());
    assert!(rt.find("save-response").is_some());
    std::fs::remove_file(&path).ok();
    server.join().expect("server thread");
}

#[test]
fn medium_in_memory_response_keeps_the_full_body() {
    let size = 128 * 1024;
    let (base, server) = spawn_streaming_server(size, Duration::ZERO);
    let mut rt = runtime();
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("{base}/medium"));
    });
    rt.click("send");
    wait_for_reply(&mut rt);

    let response = rt
        .state
        .active_draft()
        .unwrap()
        .response
        .clone()
        .expect("response");
    assert_eq!(response.bytes_received, size as u64);
    assert_eq!(
        response.body.len(),
        size,
        "in-memory body must not be truncated to the 64 KiB preview"
    );
    assert!(response.body_file.is_none(), "128 KiB stays in memory");
    server.join().expect("server thread");
}

#[test]
fn request_timeout_aborts_a_silent_server() {
    let (base, server) = spawn_streaming_server(16, Duration::from_secs(5));
    let mut rt = runtime();
    rt.update(|s, _| {
        s.settings.request_timeout_secs = 1;
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("{base}/slow"));
    });
    let started = Instant::now();
    rt.click("send");
    wait_for_reply(&mut rt);
    assert!(started.elapsed() < Duration::from_secs(4));
    let error = rt
        .state
        .active_draft()
        .unwrap()
        .error
        .as_deref()
        .expect("timeout error");
    assert!(error.contains("timed out"), "{error}");
    server.join().expect("server thread");
}

#[test]
fn patch_options_and_trace_send_through_hyper() {
    let server = TestServer::start(3);
    let mut rt = runtime();
    for (index, method) in [
        MethodChoice::Patch,
        MethodChoice::Options,
        MethodChoice::Trace,
    ]
    .into_iter()
    .enumerate()
    {
        rt.update(|s, _| {
            let draft = s.active_draft_mut().unwrap();
            draft.method = method;
            draft.url = TextEdit::new(server.url(&format!("/m-{index}")));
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
                .status,
            200
        );
    }
    let captured = server.join();
    assert_eq!(captured.len(), 3);
    for (index, method) in [
        MethodChoice::Patch,
        MethodChoice::Options,
        MethodChoice::Trace,
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            captured[index]
                .request_line
                .starts_with(&format!("{} /m-{index} ", method.label())),
            "got: {}",
            captured[index].request_line
        );
    }
}

#[test]
fn cancelled_token_aborts_execute_http() {
    let token = tokio_util::sync::CancellationToken::new();
    token.cancel();
    let result = crate::state::http::execute_http(
        crate::state::CompiledRequest {
            method: ::http::Method::GET,
            url: "http://127.0.0.1:1/unused".to_owned(),
            headers: vec![],
            body: Vec::new(),
            strip_on_redirect: Vec::new(),
        },
        AppSettings::default(),
        token,
        None,
    );
    assert_eq!(result.err().as_deref(), Some("Request cancelled"));
}

#[test]
fn tls_config_installs_no_verify_only_when_requested() {
    let strict = crate::net::tls::client_config(false, None, None).expect("strict config");
    let permissive = crate::net::tls::client_config(true, None, None).expect("permissive config");
    assert!(!format!("{strict:?}").contains("NoVerify"));
    assert!(format!("{permissive:?}").contains("NoVerify"));
}

#[test]
fn cookies_work_with_variable_urls_without_mutating_draft_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind cookie server");
    let addr = listener.local_addr().expect("cookie server addr");
    let (tx, rx) = mpsc::channel::<Captured>();
    let server = thread::spawn(move || {
        for index in 0..2 {
            let (mut stream, _) = listener.accept().expect("accept cookie request");
            tx.send(read_request(&stream)).ok();
            let response = if index == 0 {
                "HTTP/1.1 200 OK\r\nSet-Cookie: sid=abc123; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            };
            stream.write_all(response.as_bytes()).expect("cookie reply");
        }
    });

    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft
            .extracted_variables
            .push(("api_host".to_owned(), format!("http://{addr}")));
        draft.url = TextEdit::new("{{api_host}}/api");
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    rt.click("send");
    wait_for_reply(&mut rt);
    server.join().expect("cookie server");

    let first = rx.recv().expect("first request");
    let second = rx.recv().expect("second request");
    assert!(header(&first.headers, "cookie").is_none());
    assert_eq!(
        header(&second.headers, "cookie").as_deref(),
        Some("sid=abc123")
    );
    assert!(
        rt.state
            .active_draft()
            .unwrap()
            .headers
            .iter()
            .all(|h| !h.name.text.eq_ignore_ascii_case("cookie")),
        "cookie jar must not write cookies into the editable request headers"
    );
}

#[test]
fn redirect_switches_put_to_get_and_strips_credentials_across_origins() {
    let first_listener = TcpListener::bind("127.0.0.1:0").expect("bind first server");
    let first_addr = first_listener.local_addr().expect("first addr");
    let second_listener = TcpListener::bind("127.0.0.1:0").expect("bind second server");
    let second_addr = second_listener.local_addr().expect("second addr");
    let (tx, rx) = mpsc::channel::<Captured>();
    let first = thread::spawn(move || {
        let (mut stream, _) = first_listener.accept().expect("accept first request");
        let _ = read_request(&stream);
        let response = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{second_addr}/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream
            .write_all(response.as_bytes())
            .expect("redirect reply");
    });
    let second = thread::spawn(move || {
        let (mut stream, _) = second_listener.accept().expect("accept redirect request");
        tx.send(read_request(&stream)).ok();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .expect("final reply");
    });

    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.method = crate::state::MethodChoice::Put;
        draft.url = TextEdit::new(format!("http://{first_addr}/start"));
        draft.headers = vec![
            HeaderRow::new("Authorization".to_owned(), "Bearer secret".to_owned()),
            HeaderRow::new("Cookie".to_owned(), "a=1".to_owned()),
            HeaderRow::new("Content-Type".to_owned(), "text/plain".to_owned()),
        ];
        draft.auth.auth_type = crate::state::AuthType::ApiKey;
        draft.auth.api_key = TextEdit::new("X-Api-Key".to_owned());
        draft.auth.api_key_value = TextEdit::new("secret".to_owned());
        draft.auth.api_key_location = crate::state::ApiKeyLocation::Header;
        draft.body = TextEdit::new("payload".to_owned());
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    first.join().expect("first server");
    second.join().expect("second server");

    let captured = rx.recv().expect("redirected request");
    assert!(
        captured.request_line.starts_with("GET /target "),
        "got: {}",
        captured.request_line
    );
    assert!(captured.body.is_empty(), "redirect to GET drops the body");
    assert!(header(&captured.headers, "authorization").is_none());
    assert!(header(&captured.headers, "cookie").is_none());
    assert!(header(&captured.headers, "content-type").is_none());
    assert!(
        header(&captured.headers, "x-api-key").is_none(),
        "custom API key header must not leak across origins"
    );
}

#[test]
fn redirect_set_cookie_is_stored_and_sent_on_the_next_hop() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind redirect server");
    let addr = listener.local_addr().expect("addr");
    let (tx, rx) = mpsc::channel::<Captured>();
    let server = thread::spawn(move || {
        let (mut first, _) = listener.accept().expect("accept first hop");
        tx.send(read_request(&first)).ok();
        let reply = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{addr}/final\r\nSet-Cookie: hop=1; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        first.write_all(reply.as_bytes()).expect("redirect reply");
        let (mut second, _) = listener.accept().expect("accept final hop");
        tx.send(read_request(&second)).ok();
        second
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .expect("final reply");
    });
    let mut rt = runtime();
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("http://{addr}/start"));
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    server.join().expect("redirect server");

    let first = rx.recv().expect("first hop request");
    let second = rx.recv().expect("final hop request");
    assert!(header(&first.headers, "cookie").is_none());
    assert_eq!(
        header(&second.headers, "cookie").as_deref(),
        Some("hop=1"),
        "intermediate Set-Cookie is sent on the next hop"
    );
    assert!(
        rt.state
            .cookie_jar
            .cookies
            .iter()
            .any(|cookie| cookie.name == "hop"),
        "intermediate Set-Cookie is merged into the session jar"
    );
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
}

#[test]
fn params_tab_imports_query_string_from_url() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.url = TextEdit::new("https://api.test/search?q=hello+world&page=2#top");
        draft.query_params = vec![HeaderRow::new("existing", "1")];
    });
    rt.click("tab-params");
    rt.frame(0.0);
    assert!(rt.find("import-query-from-url").is_some());
    rt.click("import-query-from-url");
    rt.frame(0.0);

    let draft = rt.state.active_draft().unwrap();
    assert_eq!(draft.url.text, "https://api.test/search#top");
    let pairs: Vec<(String, String)> = draft
        .query_params
        .iter()
        .filter(|row| !row.name.text.trim().is_empty())
        .map(|row| (row.name.text.clone(), row.value.text.clone()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("existing".to_owned(), "1".to_owned()),
            ("q".to_owned(), "hello world".to_owned()),
            ("page".to_owned(), "2".to_owned()),
        ]
    );
    // Importing again does not duplicate rows.
    rt.click("import-query-from-url");
    rt.frame(0.0);
    let count = rt
        .state
        .active_draft()
        .unwrap()
        .query_params
        .iter()
        .filter(|row| !row.name.text.trim().is_empty())
        .count();
    assert_eq!(count, 3);
    assert!(rt.find("param-name-0").is_some());
    assert!(rt.find("param-name-2").is_some());
}

#[test]
fn cancel_button_aborts_an_in_flight_request() {
    let (base, server) = spawn_streaming_server(16, Duration::from_secs(1));
    let mut rt = runtime();
    rt.update(|s, _| {
        s.settings.request_timeout_secs = 10;
        s.active_draft_mut().unwrap().url = TextEdit::new(format!("{base}/slow"));
    });
    rt.click("send");
    rt.frame(0.0);
    assert!(
        rt.find("cancel-request").is_some(),
        "in-flight request can be cancelled"
    );
    rt.click("cancel-request");
    wait_for_reply(&mut rt);
    let error = rt
        .state
        .active_draft()
        .unwrap()
        .error
        .clone()
        .expect("cancelled request reports an error");
    assert!(error.contains("cancelled"), "{error}");
    // The silent server thread finishes on its own; no need to block the test on it.
    drop(server);
}

#[test]
fn cookies_dialog_lists_deletes_and_clears_cookies() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.cookie_jar.set_cookie(
            crate::state::Cookie::parse(
                "sid=abc; Path=/; HttpOnly; Secure",
                "https://example.com/",
            )
            .unwrap(),
        );
        s.cookie_jar.set_cookie(
            crate::state::Cookie::parse("theme=dark; Path=/app", "https://example.com/app/x")
                .unwrap(),
        );
    });
    rt.click("open-cookies");
    rt.frame(0.0);
    assert!(rt.find("cookies-dialog").is_some());
    assert!(rt.find("cookie-row-0").is_some());
    assert!(rt.find("cookie-row-1").is_some());
    assert!(rt.find("cookie-delete-0").is_some());

    rt.click("cookie-delete-0");
    rt.frame(0.0);
    assert_eq!(rt.state.cookie_jar.cookies.len(), 1);
    assert_eq!(rt.state.cookie_jar.cookies[0].name, "theme");
    assert!(rt.find("cookie-row-0").is_some());

    rt.click("cookies-clear");
    rt.frame(0.0);
    assert!(rt.state.cookie_jar.cookies.is_empty());
    assert!(rt.find("cookies-empty").is_some());
}

#[test]
fn in_memory_response_offers_save_action() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "hello".to_owned(),
            raw_body: Vec::new(),
            bytes_received: 5,
            body_file: None,
            headers: vec![("content-type".to_owned(), "text/plain".to_owned())],
            duration_ms: 1,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new("hello");
    });
    rt.frame(0.0);
    assert!(
        rt.find("save-response").is_some(),
        "save works without streaming"
    );
    rt.click("response-tab-raw");
    rt.frame(0.0);
    assert!(rt.find("save-response").is_some());
}

#[test]
fn xml_and_javascript_bodies_send_matching_content_types() {
    let server = TestServer::start(2);
    let mut rt = runtime();
    for (body_type, body) in [
        (BodyType::Xml, "<root><a>1</a></root>"),
        (BodyType::JavaScript, "console.log(1);"),
    ] {
        rt.update(|s, _| {
            let draft = s.active_draft_mut().unwrap();
            draft.method = crate::state::MethodChoice::Post;
            draft.url = TextEdit::new(server.url("/raw"));
            draft.headers = vec![];
            draft.body_type = body_type;
            draft.body = TextEdit::new(body);
        });
        rt.click("send");
        wait_for_reply(&mut rt);
    }
    let captured = server.join();
    assert_eq!(
        header(&captured[0].headers, "content-type").as_deref(),
        Some("application/xml")
    );
    assert_eq!(captured[0].body, "<root><a>1</a></root>");
    assert_eq!(
        header(&captured[1].headers, "content-type").as_deref(),
        Some("application/javascript")
    );
    assert_eq!(captured[1].body, "console.log(1);");
}

#[test]
fn inherited_scripts_variables_and_auth_apply_to_requests() {
    use crate::state::{AuthType, TreeNode};
    let server = TestServer::start(1);
    let base = server.url("");
    let mut rt = runtime();
    rt.update(|s, _| {
        let ws = s.active_workspace_mut();
        ws.environments[0].vars[0].value = TextEdit::new(base.clone());
        ws.pre_script = TextEdit::new(
            "setHeader(\"X-Collection\", \"1\");\npm.collectionVariables.set(\"col_var\", \"c1\");",
        );
        ws.test_script = TextEdit::new("");
        ws.auth.auth_type = AuthType::BearerToken;
        ws.auth.token = TextEdit::new("collection-token");
        if let TreeNode::Folder {
            children,
            variables,
            pre_script,
            test_script,
            auth,
            ..
        } = &mut ws.tree[0]
        {
            variables.push(crate::state::EnvVarRow::new("folder_var", "from-folder"));
            *pre_script = TextEdit::new("setHeader(\"X-Folder\", \"1\");");
            *test_script = TextEdit::new(
                "pm.test(\"folder assertion\", function() { pm.expect(pm.response.code).to.equal(200); });",
            );
            auth.auth_type = AuthType::BearerToken;
            auth.token = TextEdit::new("folder-token");
            if let Some(TreeNode::Request { draft, .. }) = children.first_mut() {
                draft.url = TextEdit::new("{{base_url}}/{{folder_var}}?x={{col_var}}");
                draft.auth.auth_type = AuthType::None;
                draft.auth_inherit = true;
            }
        }
    });
    rt.click("send");
    wait_for_reply(&mut rt);
    let response = rt
        .state
        .active_draft()
        .unwrap()
        .response
        .clone()
        .expect("response");
    assert_eq!(response.status, 200);
    assert!(
        response
            .test_results
            .iter()
            .any(|test| test.name == "folder assertion" && test.passed),
        "folder test script ran: {:?}",
        response.test_results
    );
    assert!(
        rt.state
            .active_workspace()
            .variables
            .iter()
            .any(|row| row.name.text == "col_var" && row.value.text == "c1"),
        "script collection variable write persisted"
    );
    let captured = server.join();
    let request = &captured[0];
    assert!(
        request.request_line.contains("/from-folder?x=c1"),
        "inherited + script variables substituted: {}",
        request.request_line
    );
    assert_eq!(
        header(&request.headers, "x-collection").as_deref(),
        Some("1")
    );
    assert_eq!(header(&request.headers, "x-folder").as_deref(), Some("1"));
    assert_eq!(
        header(&request.headers, "authorization").as_deref(),
        Some("Bearer folder-token"),
        "nearest folder auth overrides collection auth"
    );
}
