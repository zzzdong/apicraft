use super::*;

fn wait_for_runner(rt: &mut Runtime<PostmanState>) -> crate::runner::RunSummary {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        rt.frame(0.05);
        if let Some(summary) = &rt.state.runner_summary
            && !rt.state.runner_running
        {
            return summary.clone();
        }
        assert!(Instant::now() < deadline, "timed out waiting for runner");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn run_folder_executes_requests_in_order_and_shows_results() {
    let server = TestServer::start(2);
    let mut rt = runtime();
    let base = server.url("");
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(base);
        }
    });
    // Make the second request fail its assertion so pass/fail aggregation is exercised.
    rt.update(|s, _| {
        let post_id = s.request_id_named("Post echo").unwrap();
        // Mutate through the active draft after opening the request tab.
        s.open_request(post_id);
        let draft = s.active_draft_mut().unwrap();
        draft.tests_enabled = true;
        draft.tests =
            TextEdit::new("pm.assert(pm_response_status_code == \"201\", \"Status code is 201\");");
        draft.url = TextEdit::new("{{base_url}}/echo");
    });
    let folder_id = rt.state.active_workspace().tree[0].id();
    rt.update(|s, tx| {
        let entries = crate::ui::context_menu::entries_for(true);
        s.open_context_menu(folder_id, 120.0, 220.0, &entries);
        tx.instant();
    });
    rt.frame(0.0);
    assert!(
        rt.find("tree-context-item-8").is_some(),
        "Run collection menu item"
    );
    rt.click("tree-context-item-8");
    rt.frame(0.0);
    assert!(
        rt.find("runner-dialog").is_some(),
        "runner dialog opens immediately"
    );

    let summary = wait_for_runner(&mut rt);
    assert_eq!(summary.results.len(), 2);
    assert_eq!(summary.passed(), 1, "{summary:?}");
    assert_eq!(summary.failed(), 1, "{summary:?}");
    assert_eq!(summary.results[0].name, "Get hello");
    assert_eq!(summary.results[0].status, Some(200));
    assert!(summary.results[0].passed());
    assert_eq!(summary.results[1].name, "Post echo");
    assert_eq!(summary.results[1].status, Some(200));
    assert!(
        !summary.results[1].tests.is_empty(),
        "post-response tests ran"
    );
    assert!(
        !summary.results[1].passed(),
        "failing test marks request failed"
    );
    rt.frame(0.0);
    assert!(rt.find("runner-result-0").is_some());
    assert!(rt.find("runner-result-1").is_some());
    assert!(rt.find("runner-summary").is_some());

    let captured = server.join();
    assert_eq!(captured.len(), 2);
    assert!(
        captured[0].request_line.starts_with("GET /hello "),
        "{}",
        captured[0].request_line
    );
    assert!(
        captured[1].request_line.starts_with("POST /echo"),
        "{}",
        captured[1].request_line
    );
    assert!(
        captured[1].request_line.contains("scene=ready"),
        "pre-request script query applied: {}",
        captured[1].request_line
    );
    assert_eq!(
        header(&captured[1].headers, "x-from-script").as_deref(),
        Some("ready")
    );
}

#[test]
fn runner_shares_extracted_variables_between_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind runner server");
    let addr = listener.local_addr().expect("addr");
    let (tx, rx) = mpsc::channel::<Captured>();
    let server = thread::spawn(move || {
        for index in 0..2 {
            let (mut stream, _) = listener.accept().expect("accept");
            let captured = read_request(&stream);
            tx.send(captured).ok();
            let body = if index == 0 {
                "{\"token\":\"runner-token\"}"
            } else {
                "ok"
            };
            let content_type = if index == 0 {
                "application/json"
            } else {
                "text/plain"
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).expect("reply");
        }
    });

    let mut rt = runtime();
    let base = format!("http://{addr}");
    let folder_id = rt.state.active_workspace().tree[0].id();
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(base);
        }
        let get_id = s.request_id_named("Get hello").unwrap();
        s.open_request(get_id);
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Get;
        draft.url = TextEdit::new("{{base_url}}/token");
        draft.response_variables = vec![crate::state::ResponseVariable::new(
            "token",
            crate::state::ResponseVariableSource::JsonPath,
            "$.token",
        )];
        draft.variable_pickers = vec![anomaly_rune_ui::PickerState::new()];
        let post_id = s.request_id_named("Post echo").unwrap();
        s.open_request(post_id);
        let draft = s.active_draft_mut().unwrap();
        draft.script_enabled = false;
        draft.url = TextEdit::new("{{base_url}}/echo?token={{token}}");
        draft.body_type = BodyType::None;
        draft.method = MethodChoice::Get;
    });
    rt.update(|s, tx| s.run_node(folder_id, tx));
    let summary = wait_for_runner(&mut rt);
    assert!(
        summary.results.iter().all(|result| result.passed()),
        "{summary:?}"
    );
    server.join().expect("runner server");
    let first = rx.recv().expect("first request");
    let second = rx.recv().expect("second request");
    assert!(
        first.request_line.starts_with("GET /token "),
        "{}",
        first.request_line
    );
    assert!(
        second.request_line.contains("token=runner-token"),
        "extracted variable substituted: {}",
        second.request_line
    );
}

#[test]
fn runner_can_be_cancelled_while_running() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind slow runner server");
    let addr = listener.local_addr().expect("addr");
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = read_request(&stream);
            thread::sleep(Duration::from_millis(500));
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        }
    });
    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(format!("http://{addr}"));
        }
    });
    rt.update(|s, tx| s.run_node(get_id, tx));
    rt.frame(0.0);
    assert!(rt.find("runner-dialog").is_some());
    assert!(
        rt.find("runner-cancel").is_some(),
        "running collection can be cancelled"
    );
    rt.click("runner-cancel");
    let summary = wait_for_runner(&mut rt);
    assert!(
        summary.cancelled,
        "summary marks the run as cancelled: {summary:?}"
    );
    assert!(!rt.state.runner_running);
    assert!(
        summary.results.is_empty() || summary.results.iter().all(|r| r.error.is_some()),
        "no request should have succeeded after cancel: {summary:?}"
    );
    rt.frame(0.0);
    assert!(rt.find("runner-summary").is_some());
}

#[test]
fn runner_cookies_merge_back_into_the_session() {
    use std::io::{BufRead, BufReader, Write as _};

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind cookie server");
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        let body = "ok";
        let response = format!(
            "HTTP/1.1 200 OK\r\nSet-Cookie: sid=runner123; Path=/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
    });

    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(format!("http://{addr}"));
        }
    });
    rt.update(|s, tx| s.run_node(get_id, tx));
    let summary = wait_for_runner(&mut rt);
    assert_eq!(summary.results.len(), 1);
    assert_eq!(summary.results[0].status, Some(200));
    assert!(
        summary.cookies.cookies.iter().any(|c| c.name == "sid"),
        "run summary carries set cookies"
    );
    assert!(
        rt.state
            .cookie_jar
            .cookies
            .iter()
            .any(|c| c.name == "sid" && c.value == "runner123"),
        "cookies set during a run must be merged into the session jar"
    );
    handle.join().unwrap();
}

#[test]
fn runner_deleted_cookies_are_removed_from_the_session_jar() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind delete-cookie server");
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = read_request(&stream);
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nSet-Cookie: old=; Max-Age=0; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
    });
    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    let base = format!("http://{addr}");
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(base.clone());
        }
        let base_url = format!("http://{addr}/");
        s.cookie_jar.set_cookie(
            crate::state::Cookie::parse("old=1; Path=/", &base_url).expect("seed cookie"),
        );
    });
    rt.update(|s, tx| s.run_node(get_id, tx));
    let summary = wait_for_runner(&mut rt);
    assert_eq!(summary.results.len(), 1);
    assert_eq!(summary.results[0].status, Some(200));
    assert!(
        rt.state
            .cookie_jar
            .cookies
            .iter()
            .all(|cookie| cookie.name != "old"),
        "cookies deleted during a run must be removed from the session jar"
    );
    handle.join().unwrap();
}

#[test]
fn runner_large_response_temp_files_are_removed_after_the_run() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind large-body server");
    let addr = listener.local_addr().unwrap();
    let body_size = 1_234_567usize;
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = read_request(&stream);
        let head =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {body_size}\r\nConnection: close\r\n\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        let chunk = vec![b'x'; 64 * 1024];
        let mut sent = 0;
        while sent < body_size {
            let take = (body_size - sent).min(chunk.len());
            stream.write_all(&chunk[..take]).unwrap();
            sent += take;
        }
    });
    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    rt.update(|s, _| {
        s.settings.memory_limit_mb = 1;
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(format!("http://{addr}"));
        }
    });
    rt.update(|s, tx| s.run_node(get_id, tx));
    let summary = wait_for_runner(&mut rt);
    assert_eq!(summary.results.len(), 1);
    assert_eq!(summary.results[0].status, Some(200));
    assert_eq!(summary.results[0].bytes_received, body_size as u64);
    handle.join().unwrap();
    let dir = std::env::temp_dir().join("apicraft-responses");
    let leaked: Vec<_> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok().map(|meta| (entry.path(), meta)))
        .filter(|(_, meta)| meta.len() == body_size as u64)
        .map(|(path, _)| path)
        .collect();
    assert!(
        leaked.is_empty(),
        "runner must clean up streamed response files: {leaked:?}"
    );
}

#[test]
fn runner_runs_data_file_iterations_with_local_variables() {
    let server = TestServer::start(2);
    let base = server.url("");
    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    let data_path =
        std::env::temp_dir().join(format!("apicraft-runner-data-{}.csv", std::process::id()));
    std::fs::write(&data_path, "slug,label\nalpha,A\nbeta,B\n").unwrap();
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(base.clone());
        }
        s.open_request(get_id);
        let draft = s.active_draft_mut().unwrap();
        draft.method = MethodChoice::Get;
        draft.url = TextEdit::new("{{base_url}}/items/{{slug}}");
        draft.script_enabled = false;
        draft.tests_enabled = false;
        s.runner_config.data_file = data_path.to_string_lossy().to_string();
        s.runner_config.iterations = 1;
        s.runner_config.fail_fast = false;
        s.runner_config.retries = 0;
    });
    rt.update(|s, tx| s.run_node(get_id, tx));
    let summary = wait_for_runner(&mut rt);
    assert!(summary.error.is_none(), "{summary:?}");
    assert_eq!(summary.iterations, 2);
    assert_eq!(summary.results.len(), 2);
    assert_eq!(summary.results[0].iteration, 1);
    assert_eq!(summary.results[1].iteration, 2);
    assert!(
        summary
            .results
            .iter()
            .all(|result| result.status == Some(200))
    );
    assert_eq!(rt.state.runner_progress.lock().unwrap().completed, 2);
    let captured = server.join();
    assert!(
        captured[0].request_line.contains("/items/alpha"),
        "{}",
        captured[0].request_line
    );
    assert!(
        captured[1].request_line.contains("/items/beta"),
        "{}",
        captured[1].request_line
    );
    let _ = std::fs::remove_file(&data_path);
}

#[test]
fn runner_fail_fast_and_retry_options() {
    // Fail-fast stops after the first failing request.
    let server = TestServer::start(1);
    let base = server.url("");
    let mut rt = runtime();
    let folder_id = rt.state.active_workspace().tree[0].id();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(base.clone());
        }
        s.open_request(get_id);
        let draft = s.active_draft_mut().unwrap();
        draft.url = TextEdit::new("{{base_url}}/fail");
        draft.tests_enabled = true;
        draft.tests = TextEdit::new(
            "pm.test(\"fails\", function() { pm.expect(pm.response.code).to.equal(201); });",
        );
        s.runner_config.fail_fast = true;
    });
    rt.update(|s, tx| s.run_node(folder_id, tx));
    let summary = wait_for_runner(&mut rt);
    assert_eq!(
        summary.results.len(),
        1,
        "fail-fast stops after first failure: {summary:?}"
    );
    assert!(!summary.results[0].passed());
    let _ = server.join();

    // Retry on a dropped connection succeeds on the second attempt.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind retry server");
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (first, _) = listener.accept().expect("accept first attempt");
        let _ = read_request(&first);
        drop(first);
        let (mut second, _) = listener.accept().expect("accept retry attempt");
        let captured = read_request(&second);
        second
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
        captured
    });
    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    rt.update(|s, _| {
        if let Some(workspace) = s
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == s.active_workspace_id)
        {
            workspace.environments[0].vars[0].value = TextEdit::new(format!("http://{addr}"));
        }
        s.open_request(get_id);
        let draft = s.active_draft_mut().unwrap();
        draft.url = TextEdit::new("{{base_url}}/retry");
        draft.script_enabled = false;
        draft.tests_enabled = false;
        s.runner_config.fail_fast = false;
        s.runner_config.retries = 1;
    });
    rt.update(|s, tx| s.run_node(get_id, tx));
    let summary = wait_for_runner(&mut rt);
    assert_eq!(summary.results.len(), 1);
    assert_eq!(summary.results[0].status, Some(200), "{summary:?}");
    assert!(summary.results[0].error.is_none(), "{summary:?}");
    let captured = handle.join().unwrap();
    assert!(captured.request_line.contains("/retry"));
}

#[test]
fn runner_report_formats_include_results_and_failures() {
    let summary = crate::runner::RunSummary {
        iterations: 1,
        duration_ms: 25,
        results: vec![
            crate::runner::RunResult {
                name: "Failing".to_owned(),
                method: "GET".to_owned(),
                url: "http://api.test/fail".to_owned(),
                status: Some(500),
                tests: vec![TestResult {
                    name: "status is 200".to_owned(),
                    passed: false,
                    error: Some("assertion failed".to_owned()),
                }],
                ..Default::default()
            },
            crate::runner::RunResult {
                name: "Passing".to_owned(),
                method: "POST".to_owned(),
                url: "http://api.test/pass".to_owned(),
                status: Some(200),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let junit = crate::runner::report_junit(&summary);
    assert!(junit.contains("<testsuites tests=\"2\" failures=\"1\""));
    assert!(
        junit.contains("<failure message=\"status is 200: assertion failed\">"),
        "{junit}"
    );
    let json: serde_json::Value =
        serde_json::from_str(&crate::runner::report_json(&summary)).unwrap();
    assert_eq!(json["passed"], 1);
    assert_eq!(json["failed"], 1);
    assert_eq!(json["results"][0]["name"], "Failing");
    let html = crate::runner::report_html(&summary);
    assert!(html.contains("APICraft Collection Run"));
    assert!(html.contains("Failing"));
    assert!(html.contains("Passing"));
}
