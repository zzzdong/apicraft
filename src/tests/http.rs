use super::*;

#[test]
fn clicking_send_fetches_a_get_and_updates_the_tree() {
    let server = TestServer::start(1);
    let mut rt = runtime();
    let url = server.url("/hello");
    rt.update(|s, _| {
        let draft = s.active_draft_mut().expect("draft");
        draft.method = MethodChoice::Get;
        draft.url = TextEdit::new(url);
        draft.set_headers(&[("X-Test", "from-ui")]);
    });
    rt.frame(0.0);
    assert!(
        rt.find("response-empty").is_some(),
        "empty state shows before any response"
    );
    assert!(rt.find("send").is_some(), "send button is laid out");
    assert!(rt.find("sidebar").is_some(), "sidebar tree is visible");
    assert!(
        rt.find("request-tab-strip").is_some(),
        "request tabs are visible"
    );
    assert_eq!(rt.state.open_tabs.len(), 2);
    assert!(rt.find("request-tabs").is_some());
    assert!(rt.find("tab-headers").is_some());
    assert!(rt.find("tab-body").is_some());
    assert!(rt.find("tab-script").is_some());
    assert!(
        rt.find("headers-panel").is_some(),
        "headers tab is active by default"
    );
    assert!(rt.find("header-name-0").is_some());
    assert!(rt.find("header-value-0").is_some());
    assert!(rt.find("add-header").is_some());
    assert!(
        rt.find("request-body").is_none(),
        "only the active request tab is mounted"
    );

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
    assert_eq!(response.reason, "OK");
    assert!(
        response.body.contains("method=GET"),
        "body: {}",
        response.body
    );
    assert!(
        response.body.contains("path=/hello"),
        "body: {}",
        response.body
    );
    assert!(
        response.body.contains("x-test=from-ui"),
        "body: {}",
        response.body
    );
    assert_eq!(
        rt.state.active_draft().unwrap().response_body.text,
        response.body
    );

    assert!(
        rt.find("status").is_some(),
        "status pill is in the element tree"
    );
    assert!(
        rt.find("response-body").is_some(),
        "response body is in the element tree"
    );
    assert!(rt.find("response-empty").is_none(), "empty state is gone");
    assert!(rt.find("headers-panel").is_some());
    assert!(
        rt.elements().iter().any(|element| element
            .text
            .as_deref()
            .is_some_and(|text| text.contains("method=GET"))),
        "the element tree carries the response body text"
    );

    let requests = server.join();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request_line, "GET /hello HTTP/1.1");
    assert_eq!(
        header(&requests[0].headers, "x-test").as_deref(),
        Some("from-ui")
    );
}

#[test]
fn clicking_send_posts_body_and_applies_the_pre_request_script() {
    let server = TestServer::start(1);
    let mut rt = runtime();
    let url = server.url("/echo");
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new(url);
        draft.set_headers(&[("X-Test", "typed"), ("X-Override", "old")]);
        draft.body = TextEdit::new("hello=world");
        draft.script_enabled = true;
        draft.script = TextEdit::new(
            "setHeader(\"X-Request-Id\", \"scripted\");\nsetHeader(\"X-Override\", \"new\");\nsetQuery(\"page\", \"2\");\nconsole.log(\"scripted!\");",
        );
    });
    rt.frame(0.0);

    rt.click("send");
    wait_for_reply(&mut rt);

    let draft = rt.state.active_draft().unwrap();
    let response = draft.response.clone().expect("response stored in state");
    assert!(
        response.body.contains("method=POST"),
        "body: {}",
        response.body
    );
    assert!(
        response.body.contains("path=/echo?page=2"),
        "body: {}",
        response.body
    );
    assert!(
        response.body.contains("body=hello=world"),
        "body: {}",
        response.body
    );
    assert!(
        response.body.contains("x-test=typed"),
        "body: {}",
        response.body
    );
    assert!(rt.find("status").is_some());
    assert!(
        draft
            .script_output
            .text
            .contains("setHeader X-Request-Id: scripted"),
        "script output: {}",
        draft.script_output.text
    );
    rt.click("tab-script");
    rt.frame(0.0);
    assert!(
        rt.find("script-output").is_some(),
        "script output is shown in the Script tab"
    );
    assert!(rt.find("script-help").is_some());

    let requests = server.join();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request_line, "POST /echo?page=2 HTTP/1.1");
    assert_eq!(
        header(&requests[0].headers, "x-request-id").as_deref(),
        Some("scripted")
    );
    assert_eq!(
        header(&requests[0].headers, "x-override").as_deref(),
        Some("new")
    );
    assert_eq!(
        header(&requests[0].headers, "content-type").as_deref(),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(requests[0].body, "hello=world");
}

#[test]
fn a_failed_request_shows_a_danger_callout() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().url = TextEdit::new("http://127.0.0.1:1/");
    });
    rt.frame(0.0);
    rt.click("send");
    wait_for_reply(&mut rt);

    assert!(
        rt.state.active_draft().unwrap().error.is_some(),
        "error stored in state"
    );
    assert!(rt.state.active_draft().unwrap().response.is_none());
    assert!(
        rt.find("request-error").is_some(),
        "error callout is in the tree"
    );
    assert!(
        rt.find("status").is_none(),
        "no status pill for a failed request"
    );
}

#[test]
fn a_script_error_stops_the_request_and_shows_a_callout() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.url = TextEdit::new("http://127.0.0.1:1/");
        draft.script_enabled = true;
        draft.script = TextEdit::new("throw new Error(\"script boom\");");
    });
    rt.frame(0.0);
    rt.click("send");
    rt.frame(0.05);

    let draft = rt.state.active_draft().unwrap();
    let error = draft.error.clone().expect("script error stored");
    assert!(
        error.contains("Pre-request script failed"),
        "error: {error}"
    );
    assert!(error.contains("script boom"), "error: {error}");
    assert!(!draft.in_flight, "no HTTP request was dispatched");
    assert!(rt.find("request-error").is_some());
    rt.click("tab-script");
    rt.frame(0.0);
    assert!(rt.find("script-output").is_some());
}

#[test]
fn primary_enter_sends_the_request() {
    let server = TestServer::start(1);
    let mut rt = runtime();
    let url = server.url("/hello");
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.url = TextEdit::new(url);
        draft.set_headers(&[("X-Test", "from-shortcut")]);
    });
    rt.frame(0.0);

    rt.key(KeyEvent {
        key: Key::Enter,
        mods: rune::Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            ..rune::Mods::default()
        },
    });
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
    let requests = server.join();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        header(&requests[0].headers, "x-test").as_deref(),
        Some("from-shortcut")
    );
}

#[test]
fn method_dropdown_lists_standard_methods_and_chooses_post_and_put() {
    let mut rt = runtime();
    assert!(
        rt.find("method-trigger").is_some(),
        "method dropdown trigger is visible"
    );
    rt.click("method-trigger");
    rt.frame(0.0);
    assert!(
        rt.find("method-listbox").is_some(),
        "picker listbox mounts in the overlay layer"
    );
    assert!(rt.find("method-option-8").is_some(), "PATCH is listed");
    rt.click("method-option-8");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().method,
        MethodChoice::Patch,
        "PATCH is now executable"
    );
    assert!(rt.find("method-listbox").is_none());

    rt.click("method-trigger");
    rt.frame(0.0);
    rt.click("method-option-2");
    rt.frame(0.0);
    assert_eq!(rt.state.active_draft().unwrap().method, MethodChoice::Post);
    assert!(
        rt.find("method-listbox").is_none(),
        "listbox closes after choosing"
    );

    rt.click("method-trigger");
    rt.frame(0.0);
    rt.click("method-option-3");
    rt.frame(0.0);
    assert_eq!(rt.state.active_draft().unwrap().method, MethodChoice::Put);
}

#[test]
fn put_method_sends_through_hyper() {
    let server = TestServer::start(1);
    let mut rt = runtime();
    let url = server.url("/items/1");
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Put;
        draft.url = TextEdit::new(url);
        draft.body = TextEdit::new("updated value");
    });
    rt.frame(0.0);
    rt.click("send");
    wait_for_reply(&mut rt);

    let response = rt
        .state
        .active_draft()
        .unwrap()
        .response
        .clone()
        .expect("response");
    assert!(
        response.body.contains("method=PUT"),
        "body: {}",
        response.body
    );
    assert!(
        response.body.contains("body=updated value"),
        "body: {}",
        response.body
    );
    let requests = server.join();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request_line, "PUT /items/1 HTTP/1.1");
    assert_eq!(requests[0].body, "updated value");
}

#[test]
fn an_empty_url_is_rejected_before_dispatch() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().url = TextEdit::new("   ");
    });
    rt.frame(0.0);
    rt.click("send");
    rt.frame(0.05);

    let draft = rt.state.active_draft().unwrap();
    let error = draft.error.clone().expect("validation error stored");
    assert!(error.contains("Enter a URL"), "error: {error}");
    assert!(!draft.in_flight);
    assert!(rt.find("request-error").is_some());
}

#[test]
fn environment_variables_substitute_in_url_and_headers() {
    let server = TestServer::start(1);
    let mut rt = runtime();
    let env_id = rt.state.active_environment_id.expect("Local env");
    rt.update(|s, _| {
        let env = s
            .active_workspace_mut()
            .environments
            .iter_mut()
            .find(|e| e.id == env_id)
            .unwrap();
        env.vars = vec![
            EnvVarRow::new("base_url", server.base.clone()),
            EnvVarRow::new("token", "secret"),
        ];
        let draft = s.active_draft_mut().unwrap();
        draft.url = TextEdit::new("{{base_url}}/env");
        draft.set_headers(&[("X-Test", "{{token}}")]);
    });
    rt.frame(0.0);
    rt.click("send");
    wait_for_reply(&mut rt);

    let response = rt
        .state
        .active_draft()
        .unwrap()
        .response
        .clone()
        .expect("response");
    assert!(
        response.body.contains("path=/env"),
        "body: {}",
        response.body
    );
    assert!(
        response.body.contains("x-test=secret"),
        "body: {}",
        response.body
    );
    let requests = server.join();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request_line, "GET /env HTTP/1.1");
    assert_eq!(
        header(&requests[0].headers, "x-test").as_deref(),
        Some("secret")
    );
}

#[test]
fn sending_a_request_adds_an_entry_to_sidebar_history() {
    let server = TestServer::start(1);
    let mut rt = runtime();
    let url = server.url("/history-check");
    rt.update(|s, _| {
        let draft = s.active_draft_mut().expect("draft");
        draft.method = MethodChoice::Get;
        draft.url = TextEdit::new(url.clone());
    });
    rt.frame(0.0);
    rt.click("send");
    wait_for_reply(&mut rt);

    assert_eq!(
        rt.state.history.len(),
        1,
        "history records the sent request"
    );
    assert_eq!(rt.state.history[0].url, url);
    assert_eq!(rt.state.history[0].status_code, 200);

    rt.update(|s, _| s.sidebar_tab = SidebarTab::History);
    rt.frame(0.0);
    assert!(
        rt.find("history-row-0").is_some(),
        "history tab lists the entry"
    );
    assert!(rt.find("history-empty").is_none());

    let _ = server.join();
}

#[test]
fn query_params_and_form_body_are_separate_and_substitute_variables() {
    let server = TestServer::start(1);
    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Post;
        draft.url = TextEdit::new(server.url("/submit"));
        draft.body_type = BodyType::UrlEncoded;
        draft.query_params = vec![HeaderRow::new("api_key", "abc")];
        draft.params = vec![
            HeaderRow::new("token", "{{secret}}"),
            HeaderRow::new("city", "New York"),
        ];
        draft
            .extracted_variables
            .push(("secret".to_owned(), "s3cr3t".to_owned()));
    });
    rt.click("send");
    wait_for_reply(&mut rt);

    let captured = server.join().pop().expect("captured request");
    assert!(
        captured
            .request_line
            .starts_with("POST /submit?api_key=abc "),
        "query params come only from the Params tab: {}",
        captured.request_line
    );
    assert_eq!(captured.body, "token=s3cr3t&city=New%20York");
}
