use super::*;

#[test]
fn request_tabs_switch_the_editor_panels() {
    let mut rt = runtime();
    assert!(rt.find("headers-panel").is_some());
    assert!(rt.find("request-body").is_none());
    assert!(rt.find("script-panel").is_none());

    rt.click("tab-body");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().active_tab,
        RequestTab::Body
    );
    assert!(rt.find("body-panel").is_some());
    assert!(rt.find("request-body").is_some());
    assert!(rt.find("headers-panel").is_none());

    rt.click("tab-script");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().active_tab,
        RequestTab::Script
    );
    assert!(rt.find("script-panel").is_some());
    assert!(rt.find("script").is_some());
    assert!(rt.find("script-enabled-row").is_some());
    assert!(rt.find("request-body").is_none());

    rt.click("tab-headers");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().active_tab,
        RequestTab::Headers
    );
    assert!(rt.find("headers-panel").is_some());
}

#[test]
fn header_rows_can_be_added_and_removed_from_the_form() {
    let mut rt = runtime();
    assert!(rt.find("header-name-0").is_some());
    assert!(rt.find("header-value-0").is_some());
    rt.click("add-header");
    rt.frame(0.0);
    assert_eq!(rt.state.active_draft().unwrap().headers.len(), 2);
    assert!(rt.find("header-name-1").is_some());
    assert!(rt.find("header-remove-1").is_some());
    rt.click("header-remove-1");
    rt.frame(0.0);
    assert_eq!(rt.state.active_draft().unwrap().headers.len(), 1);
    assert!(rt.find("header-name-1").is_none());
    assert!(rt.find("header-name-0").is_some());
}

#[test]
fn long_response_body_scrolls_inside_its_panel() {
    let mut rt = runtime();
    let long = (1..=120)
        .map(|line| format!("line {line}: internal scroll check"))
        .collect::<Vec<_>>()
        .join("\n");
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: long.clone(),
            raw_body: Vec::new(),
            bytes_received: long.len() as u64,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new(long);
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let body = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("response-body"))
        .expect("response body viewport");
    assert_eq!(
        body.scroll_axes,
        [false, true],
        "response body scrolls vertically"
    );
    assert!(
        body.rect[1] + body.rect[3] <= WINDOW_SIZE.1,
        "response viewport stays inside the window: {:?}",
        body.rect
    );
    let root = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("apicraft-root"))
        .expect("root element");
    assert_eq!(
        root.scroll_axes,
        [false, false],
        "the page itself does not scroll"
    );

    let before = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("code"))
        .expect("response body text")
        .scrolled;
    let (x, y) = rt.find("response-body").expect("visible body viewport");
    rt.wheel(x, y, -300.0);
    rt.frame(0.05);
    let after = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("code"))
        .expect("response body text after wheel")
        .scrolled;
    assert!(
        after[1] != before[1],
        "wheel scrolls inside the response viewport: before {before:?}, after {after:?}"
    );
}

#[test]
fn body_editor_fits_inside_the_request_panel() {
    let mut rt = runtime();
    rt.click("tab-body");
    rt.update(|s, _| {
        let body = (1..=14)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        s.active_draft_mut().unwrap().body = TextEdit::new(body);
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let panel = find("body-panel").expect("body panel");
    let editor = find("body-editor-viewport").expect("body editor viewport");
    assert!(
        find("request-body").is_some() && find("gutter-numbers").is_some(),
        "CodeEditor and line number gutter are rendered"
    );
    assert!(
        editor.rect[1] + editor.rect[3] <= panel.rect[1] + panel.rect[3] + 1.0,
        "editor stays inside the body panel: editor {:?}, panel {:?}",
        editor.rect,
        panel.rect
    );
    assert!(
        panel.rect[1] + panel.rect[3] <= WINDOW_SIZE.1,
        "body panel stays inside the window: {:?}",
        panel.rect
    );
    assert_eq!(editor.scroll_axes, [false, true]);
}

#[test]
fn request_body_code_editor_scrolls_long_content() {
    let mut rt = runtime();
    rt.click("tab-body");
    rt.update(|s, _| {
        let body = (1..=80)
            .map(|i| format!("line {i:02}: {}", "x".repeat(60)))
            .collect::<Vec<_>>()
            .join("\n");
        let draft = s.active_draft_mut().unwrap();
        draft.body_type = BodyType::Json;
        draft.body = TextEdit::new(body);
    });
    rt.frame(0.0);

    let before = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("gutter-numbers"))
        .expect("gutter numbers")
        .scrolled;
    let (x, y) = rt.find("body-editor-viewport").expect("visible viewport");
    rt.wheel(x, y, -300.0);
    rt.frame(0.05);
    let after = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("gutter-numbers"))
        .expect("gutter numbers after wheel")
        .scrolled;
    assert!(
        after[1] != before[1],
        "wheel scrolls inside the body editor: {before:?} -> {after:?}"
    );
}

#[test]
fn response_tabs_render_status_body_headers_and_test_results() {
    let mut rt = runtime();
    let body = "{\n  \"method\": \"GET\",\n  \"headers\": {\n    \"accept\": \"application/json, text/plain, */*, image/webp\"\n  },\n  \"ok\": true,\n  \"count\": 42\n}";
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: body.to_owned(),
            raw_body: Vec::new(),
            bytes_received: body.len() as u64,
            body_file: None,
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("server".to_owned(), "test".to_owned()),
            ],
            duration_ms: 2164,
            test_results: vec![TestResult {
                name: "Status code is 200".to_owned(),
                passed: true,
                error: None,
            }],
            final_url: None,
        });
        draft.response_body = TextEdit::new(body);
        s.response_body_view = ResponseTab::Formatted;
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let status = find("status").expect("status line");
    let tabs = find("response-tabs").expect("response tabs");
    let subheader = find("response-subheader").expect("response body subheader");
    let viewport = find("response-body").expect("response body viewport");
    assert!(
        status.rect[1] < tabs.rect[1]
            && tabs.rect[1] < subheader.rect[1]
            && subheader.rect[1] < viewport.rect[1],
        "status, tabs, subheader and body stack top-to-bottom"
    );
    assert!(find("code").is_some(), "code line text is rendered");
    assert!(
        find("gutter-numbers").is_some(),
        "line number gutter is rendered"
    );
    assert!(
        find("response-tab-formatted").is_some()
            && find("response-tab-raw").is_some()
            && find("response-tab-headers").is_some()
            && find("response-tab-tests").is_some(),
        "all response tabs are available"
    );
    assert!(
        elements.iter().any(|e| {
            e.key.as_deref() == Some("response-tab-headers-badge-text")
                && e.text.as_deref() == Some("2")
        }),
        "headers tab shows the response header count"
    );
    assert!(
        elements.iter().any(|e| {
            e.key.as_deref() == Some("response-tab-tests-badge-text")
                && e.text.as_deref() == Some("1")
        }),
        "test results tab shows the assertion count"
    );

    for tab in [
        "response-tab-formatted",
        "response-tab-raw",
        "response-tab-headers",
        "response-tab-tests",
    ] {
        rt.click(tab);
        rt.frame(0.0);
        let copy_buttons = rt
            .elements()
            .iter()
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("copy-") && k != "copy-body")
            })
            .count();
        assert_eq!(copy_buttons, 1, "one response copy button on {tab}");
    }

    rt.click("response-tab-headers");
    rt.frame(0.0);
    assert!(rt.find("response-headers-panel").is_some());
    assert!(rt.find("response-body").is_none());

    rt.click("response-tab-tests");
    rt.frame(0.0);
    assert!(rt.find("response-test-result-0").is_some());

    rt.click("response-tab-raw");
    rt.frame(0.0);
    assert!(rt.find("code").is_some());
    assert!(rt.find("response-headers-panel").is_none());
}

#[test]
fn first_response_tab_label_and_body_follow_the_response_format() {
    let mut rt = runtime();
    let body = "<root><item id=\"1\"><name>Alice</name></item></root>";
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: body.to_owned(),
            raw_body: Vec::new(),
            bytes_received: body.len() as u64,
            body_file: None,
            headers: vec![("content-type".to_owned(), "application/xml".to_owned())],
            duration_ms: 12,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new(body);
        s.response_body_view = ResponseTab::Formatted;
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    assert_eq!(
        find("response-tab-formatted").and_then(|e| e.label.as_deref()),
        Some("XML")
    );
    assert_eq!(
        find("response-body-code").and_then(|e| e.label.as_deref()),
        Some("Response body (XML)")
    );
    assert_eq!(
        find("code").and_then(|e| e.text.as_deref()),
        Some("<root>\n  <item id=\"1\">\n    <name>Alice</name>\n  </item>\n</root>")
    );
    assert_eq!(
        find("gutter-numbers").and_then(|e| e.text.as_deref()),
        Some("1\n2\n3\n4\n5")
    );
}

#[test]
fn sidebar_history_tab_fills_height_and_lists_entries() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.history.push(RequestHistoryEntry::new(
            1,
            "GET".to_owned(),
            "https://httpbin.org/get".to_owned(),
            200,
            "OK".to_owned(),
            42,
            "{}".to_owned(),
            vec![],
        ));
        s.sidebar_tab = SidebarTab::History;
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let sidebar = find("sidebar").expect("sidebar");
    let body = find("history-body").expect("history body");
    let viewport = find("history-viewport").expect("history viewport");
    let row = find("history-row-0").expect("history entry row");
    assert!(
        body.rect[3] > sidebar.rect[3] * 0.5,
        "history panel fills the sidebar height: body {:?}, sidebar {:?}",
        body.rect,
        sidebar.rect
    );
    assert!(
        viewport.rect[3] > 40.0,
        "history viewport has room for entries: {:?}",
        viewport.rect
    );
    assert!(
        row.rect[1] >= viewport.rect[1] - 1.0
            && row.rect[1] + row.rect[3] <= sidebar.rect[1] + sidebar.rect[3],
        "history row stays in the sidebar: row {:?}, viewport {:?}",
        row.rect,
        viewport.rect
    );
}

#[test]
fn icon_buttons_expose_tooltips_and_accessible_names() {
    let rt = runtime();
    let elements = rt.elements();
    let find = |key: &str| {
        elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key))
    };
    for (key, tip) in [
        ("toggle-sidebar", "Toggle sidebar"),
        ("manage-env-appbar", "Manage environments"),
        ("new-workspace", "New workspace"),
        ("rename-workspace", "Rename workspace"),
        ("delete-workspace", "Delete workspace"),
        ("new-request", "New request"),
        ("new-folder", "New folder"),
        ("rename-node", "Rename selected request or folder"),
        ("delete-node", "Delete selected request or folder"),
        ("new-environment", "New environment"),
        ("new-tab", "New request tab"),
        ("add-header", "Add header"),
        ("header-remove-0", "Remove header"),
    ] {
        if let Some(element) = find(key) {
            assert_eq!(element.help.as_deref(), Some(tip), "tooltip for {key}");
            assert_eq!(
                element.label.as_deref(),
                Some(tip),
                "accessible name for {key}"
            );
        }
    }
    let first_tab = rt.state.open_tabs[0];
    assert!(
        rt.find(&format!("close-tab-{first_tab}")).is_some(),
        "request tabs keep their close icon buttons"
    );
}

#[test]
fn response_headers_panel_fills_height_and_scrolls() {
    let mut rt = runtime();
    let headers = (0..30)
        .map(|i| (format!("x-header-{i:02}"), format!("value-{i:02}")))
        .collect::<Vec<_>>();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "{}".to_owned(),
            raw_body: Vec::new(),
            bytes_received: 2,
            body_file: None,
            headers: headers.clone(),
            duration_ms: 12,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new("{}");
        s.response_body_view = ResponseTab::Headers;
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let panel = find("response-headers-panel").expect("headers panel");
    let viewport = find("response-headers-viewport").expect("headers viewport");
    let response = find("response").expect("response card");
    assert!(
        viewport.rect[3] > 100.0,
        "headers viewport fills the remaining response height: {:?}",
        viewport.rect
    );
    assert_eq!(viewport.scroll_axes, [false, true]);
    assert!(
        panel.rect[1] + panel.rect[3] <= response.rect[1] + response.rect[3] + 1.0,
        "headers panel stays inside the response card"
    );
    let before = find("response-header-row-0")
        .expect("first header row")
        .scrolled;
    let (x, y) = rt
        .find("response-headers-viewport")
        .expect("visible viewport");
    rt.wheel(x, y, -300.0);
    rt.frame(0.05);
    let after = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("response-header-row-0"))
        .expect("first header row after wheel")
        .scrolled;
    assert!(
        after[1] != before[1],
        "wheel scrolls inside the headers viewport: {before:?} -> {after:?}"
    );
}

#[test]
fn response_headers_wrap_long_names_and_values() {
    let mut rt = runtime();
    let long_name = "x-long-header-name-that-is-quite-long";
    let long_value = "a-very-long-value-".repeat(20);
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "{}".to_owned(),
            raw_body: Vec::new(),
            bytes_received: 2,
            body_file: None,
            headers: vec![(long_name.to_owned(), long_value.clone())],
            duration_ms: 12,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new("{}");
        s.response_body_view = ResponseTab::Headers;
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    assert_eq!(
        find("response-header-name-0").and_then(|e| e.text.as_deref()),
        Some(long_name)
    );
    assert_eq!(
        find("response-header-value-0").and_then(|e| e.text.as_deref()),
        Some(long_value.as_str())
    );
    assert!(
        find("response-header-row-0").expect("header row").rect[3] > 24.0,
        "long header content wraps instead of being truncated"
    );
}

#[test]
fn response_headers_empty_state_is_shown() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: "{}".to_owned(),
            raw_body: Vec::new(),
            bytes_received: 2,
            body_file: None,
            headers: vec![],
            duration_ms: 12,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new("{}");
        s.response_body_view = ResponseTab::Headers;
    });
    rt.frame(0.0);
    assert!(
        rt.find("response-headers-empty").is_some(),
        "empty headers show a message"
    );
}

#[test]
fn script_panel_uses_code_editor_and_keeps_output_inside() {
    let mut rt = runtime();
    rt.click("tab-script");
    let script = (1..=20)
        .map(|i| format!("setHeader(\"X-{i}\", \"{i}\");"))
        .collect::<Vec<_>>()
        .join("\n");
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.script = TextEdit::new(script);
        draft.script_output = TextEdit::new("script ready");
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    assert!(
        find("script").is_some_and(|e| e.role == "textbox"),
        "script editor is a CodeEditor"
    );
    assert!(
        find("gutter-numbers").is_some(),
        "script editor shows line numbers"
    );
    let panel = find("script-panel").expect("script panel");
    let output = find("script-output").expect("script output");
    assert!(
        output.rect[1] + output.rect[3] <= panel.rect[1] + panel.rect[3] + 1.0,
        "script output stays inside the script panel"
    );
}

#[test]
fn auth_variants_stay_inside_auth_panel() {
    let mut rt = runtime();
    for auth in [
        AuthType::BasicAuth,
        AuthType::BearerToken,
        AuthType::ApiKey,
        AuthType::None,
        AuthType::DigestAuth,
    ] {
        rt.update(|s, _| {
            let draft = s.active_draft_mut().unwrap();
            draft.active_tab = RequestTab::Auth;
            draft.auth.auth_type = auth;
        });
        rt.frame(0.0);
        let elements = rt.elements();
        let panel = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("auth-panel"))
            .expect("auth panel");
        let body_key = match auth {
            AuthType::BasicAuth => "auth-basic",
            AuthType::BearerToken => "auth-bearer",
            AuthType::ApiKey => "auth-api-key",
            AuthType::None => "auth-none",
            AuthType::DigestAuth => "auth-basic",
            AuthType::OAuth2 | AuthType::AwsSigV4 => "auth-basic",
        };
        let body = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(body_key))
            .expect("auth body");
        assert!(
            body.rect[1] + body.rect[3] <= panel.rect[1] + panel.rect[3] + 1.0,
            "{body_key} stays inside auth panel: {:?} vs {:?}",
            body.rect,
            panel.rect
        );
    }
}

#[test]
fn settings_dialog_labels_timeout_and_limit_fields() {
    let mut rt = runtime();
    rt.update(|s, _| s.open_settings_dialog());
    rt.frame(0.0);
    let elements = rt.elements();
    for key in [
        "settings-connect-timeout-label",
        "settings-request-timeout-label",
        "settings-memory-limit-label",
        "settings-max-response-label",
    ] {
        assert!(
            elements
                .iter()
                .any(|e| e.key.as_deref() == Some(key) && e.text.is_some()),
            "visible label {key} is rendered"
        );
    }
}

#[test]
fn history_dialog_handles_empty_and_populated_states() {
    let mut rt = runtime();
    rt.update(|s, _| s.dialog = Some(Dialog::History));
    rt.frame(0.0);
    assert!(rt.find("history-empty").is_some());
    assert!(rt.find("history-viewport").is_none());

    rt.update(|s, _| {
        s.history
            .push(crate::state::draft::RequestHistoryEntry::new(
                1,
                "GET".to_owned(),
                "https://httpbin.org/get".to_owned(),
                200,
                "OK".to_owned(),
                42,
                "{}".to_owned(),
                vec![],
            ));
    });
    rt.frame(0.0);
    let viewport = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("history-viewport"))
        .expect("history scroll viewport");
    assert!(viewport.rect[3] > 100.0, "history list has a usable height");
    assert_eq!(viewport.scroll_axes, [false, true]);
}

#[test]
fn sidebar_tabs_and_environments_fit_inside_sidebar() {
    let mut rt = runtime();
    rt.update(|s, _| s.sidebar_tab = SidebarTab::Environment);
    rt.frame(0.0);
    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let sidebar = find("sidebar").expect("sidebar");
    let last_tab = find("sidebar-tab-sidebar-tab-environment").expect("environment tab");
    assert!(
        last_tab.rect[0] + last_tab.rect[2] <= sidebar.rect[0] + sidebar.rect[2],
        "sidebar tabs stay inside the sidebar"
    );
    let panel = find("environments-panel").expect("environments panel");
    assert!(
        panel.rect[3] > 300.0
            && panel.rect[1] + panel.rect[3] <= sidebar.rect[1] + sidebar.rect[3] + 1.0,
        "environments panel fills the remaining sidebar height"
    );
}

#[test]
fn tests_panel_uses_javascript_code_editor() {
    let mut rt = runtime();
    rt.click("tab-tests");
    rt.frame(0.0);
    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    assert!(
        find("tests").is_some_and(|e| e.role == "textbox"),
        "tests panel uses CodeEditor"
    );
    assert!(find("gutter-numbers").is_some(), "line numbers are shown");
}

#[test]
fn auth_type_and_api_key_location_pickers_are_independent() {
    let mut rt = runtime();
    rt.click("tab-auth");
    rt.frame(0.0);

    rt.click("auth-type-picker-trigger");
    rt.frame(0.0);
    assert!(rt.state.active_draft().unwrap().auth_picker.is_open());
    assert!(
        !rt.state
            .active_draft()
            .unwrap()
            .auth_key_location_picker
            .is_open()
    );
    assert!(rt.find("auth-type-picker-listbox").is_some());
    assert!(rt.find("auth-api-key-location-picker-listbox").is_none());

    rt.click("auth-type-picker-option-1");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().auth.auth_type,
        AuthType::BasicAuth
    );
    assert!(rt.find("auth-basic").is_some());
    assert!(rt.find("auth-username").is_some());

    rt.click("auth-type-picker-trigger");
    rt.frame(0.0);
    rt.click("auth-type-picker-option-3");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().auth.auth_type,
        AuthType::ApiKey
    );
    assert!(!rt.state.active_draft().unwrap().auth_picker.is_open());

    rt.click("auth-api-key-location-picker-trigger");
    rt.frame(0.0);
    assert!(
        rt.state
            .active_draft()
            .unwrap()
            .auth_key_location_picker
            .is_open()
    );
    assert!(!rt.state.active_draft().unwrap().auth_picker.is_open());
    rt.click("auth-api-key-location-picker-option-1");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().auth.api_key_location,
        ApiKeyLocation::Query
    );
}

#[test]
fn response_status_bar_has_a_status_badge_and_metrics() {
    let mut rt = runtime();
    let body = "{\"a\":1}";
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".to_owned(),
            body: body.to_owned(),
            raw_body: Vec::new(),
            bytes_received: body.len() as u64,
            body_file: None,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            duration_ms: 145,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new(body);
    });
    rt.frame(0.0);
    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let status = find("status").expect("status bar");
    let badge = find("status-code").expect("status badge");
    assert!(
        status.rect[3] >= 40.0,
        "status bar has comfortable height: {:?}",
        status.rect
    );
    assert_eq!(
        find("status-code-text").and_then(|e| e.text.as_deref()),
        Some("200 OK")
    );
    assert!(
        badge.rect[1] >= status.rect[1]
            && badge.rect[1] + badge.rect[3] <= status.rect[1] + status.rect[3]
    );
    assert_eq!(
        find("status-time").and_then(|e| e.text.as_deref()),
        Some("Time: 145 ms")
    );
    assert_eq!(
        find("status-size").and_then(|e| e.text.as_deref()),
        Some("Size: 7 B")
    );
}

#[test]
fn multipart_file_toggle_is_visible_and_switches_both_ways() {
    let mut rt = runtime();
    rt.click("tab-body");
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().body_type = BodyType::MultipartForm;
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let value = find("body-kv-value-0").expect("multipart value field");
    let toggle = find("body-kv-toggle-file-0").expect("file mode toggle");
    assert!(
        toggle.rect[0] >= value.rect[0]
            && toggle.rect[0] + toggle.rect[2] <= value.rect[0] + value.rect[2] + 1.0,
        "file toggle sits inside the value field: {:?} vs {:?}",
        toggle.rect,
        value.rect
    );

    rt.click("body-kv-toggle-file-0");
    rt.frame(0.0);
    assert!(rt.state.active_draft().unwrap().params[0].is_file);
    assert!(rt.find("body-kv-browse-0").is_some());
    assert!(rt.find("body-kv-toggle-text-0").is_some());

    rt.click("body-kv-toggle-text-0");
    rt.frame(0.0);
    assert!(!rt.state.active_draft().unwrap().params[0].is_file);
    assert!(rt.find("body-kv-toggle-file-0").is_some());
}

#[test]
fn variables_rows_and_sidebar_headers_stay_inside_their_containers() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let d = s.active_draft_mut().unwrap();
        for i in 0..6 {
            d.response_variables
                .push(crate::state::ResponseVariable::new(
                    format!("v{i}"),
                    crate::state::ResponseVariableSource::JsonPath,
                    "$.a".to_owned(),
                ));
            d.variable_pickers.push(anomaly_rune_ui::PickerState::new());
        }
    });
    rt.click("tab-variables");
    rt.frame(0.0);

    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let panel = find("variables-panel").expect("variables panel");
    let right = panel.rect[0] + panel.rect[2];
    for key in [
        "var-name-0",
        "var-source-0",
        "var-expression-0",
        "var-remove-0",
        "var-remove-5",
    ] {
        let element = find(key).unwrap_or_else(|| panic!("missing {key}"));
        assert!(
            element.rect[0] >= panel.rect[0] && element.rect[0] + element.rect[2] <= right + 1.0,
            "{key} stays inside panel: {:?} vs {:?}",
            element.rect,
            panel.rect
        );
    }
    let viewport = find("variables-viewport").expect("variables viewport");
    assert_eq!(
        viewport.scroll_axes,
        [false, true],
        "variables list scrolls"
    );

    rt.update(|s, _| s.sidebar_tab = SidebarTab::History);
    rt.frame(0.0);
    let elements = rt.elements();
    let header = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("history-header"))
        .expect("history header");
    let actions = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("history-actions"))
        .expect("history actions");
    assert!(
        actions.rect[0] + actions.rect[2] <= header.rect[0] + header.rect[2] + 1.0,
        "history actions stay inside header: {:?} vs {:?}",
        actions.rect,
        header.rect
    );

    rt.update(|s, _| s.sidebar_tab = SidebarTab::Environment);
    rt.frame(0.0);
    let elements = rt.elements();
    let header = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("env-header"))
        .expect("env header");
    let actions = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("env-header-actions"))
        .expect("env actions");
    assert!(
        actions.rect[0] + actions.rect[2] <= header.rect[0] + header.rect[2] + 1.0,
        "env actions stay inside header: {:?} vs {:?}",
        actions.rect,
        header.rect
    );
}

#[test]
fn description_tab_edits_docs_and_tags_and_feeds_search() {
    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    rt.click("tab-description");
    rt.frame(0.0);
    assert_eq!(
        rt.state.active_draft().unwrap().active_tab,
        RequestTab::Description
    );
    assert!(rt.find("description-panel").is_some());
    assert!(rt.find("request-description").is_some());
    assert!(rt.find("tags-empty").is_some());
    assert!(rt.find("add-tag").is_some());

    rt.click("add-tag");
    rt.frame(0.0);
    assert_eq!(rt.state.active_draft().unwrap().tags.len(), 1);
    assert!(rt.find("tag-input-0").is_some());
    assert!(rt.find("tag-remove-0").is_some());

    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.tags[0] = TextEdit::new("billing");
        draft.description = TextEdit::new("Fetches the invoice summary");
    });
    rt.frame(0.0);

    rt.update(|s, _| s.collection_search = TextEdit::new("billing"));
    rt.frame(0.0);
    assert!(
        rt.find(&format!("tree-node-{get_id}")).is_some(),
        "tag text matches sidebar filter"
    );
    rt.update(|s, _| s.collection_search = TextEdit::new("invoice"));
    rt.frame(0.0);
    assert!(
        rt.find(&format!("tree-node-{get_id}")).is_some(),
        "description text matches sidebar filter"
    );

    rt.update(|s, _| {
        s.collection_search = TextEdit::new("");
        s.active_draft_mut().unwrap().active_tab = RequestTab::Description;
    });
    rt.frame(0.0);
    rt.click("tag-remove-0");
    rt.frame(0.0);
    assert!(rt.state.active_draft().unwrap().tags.is_empty());
    assert!(rt.find("tags-empty").is_some());
}

#[test]
fn history_search_filters_and_delete_removes_single_entry() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.history.push(RequestHistoryEntry::new(
            1,
            "GET".to_owned(),
            "https://httpbin.org/get".to_owned(),
            200,
            "OK".to_owned(),
            12,
            "{}".to_owned(),
            vec![],
        ));
        s.history.push(RequestHistoryEntry::new(
            2,
            "POST".to_owned(),
            "http://127.0.0.1:8787/echo".to_owned(),
            201,
            "Created".to_owned(),
            20,
            "{}".to_owned(),
            vec![],
        ));
        s.next_history_id = 3;
        s.sidebar_tab = SidebarTab::History;
    });
    rt.frame(0.0);
    assert!(rt.find("history-search").is_some());
    assert!(rt.find("history-row-0").is_some());
    assert!(rt.find("history-row-1").is_some());
    assert!(rt.find("history-delete-0").is_some());

    rt.update(|s, _| s.history_search = TextEdit::new("httpbin"));
    rt.frame(0.0);
    assert!(rt.find("history-row-0").is_some());
    assert!(rt.find("history-row-1").is_none());

    rt.click("history-delete-0");
    rt.frame(0.0);
    assert_eq!(rt.state.history.len(), 1);
    assert_eq!(rt.state.history[0].id, 2);
    assert!(rt.find("history-no-match").is_some());

    rt.update(|s, _| s.history_search = TextEdit::new("created"));
    rt.frame(0.0);
    assert!(
        rt.find("history-row-0").is_some(),
        "status reason is searchable"
    );
    assert!(rt.find("history-no-match").is_none());
}

#[test]
fn sidebar_tabs_match_the_request_editor_underline_style() {
    let mut rt = runtime();
    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let collection = find("sidebar-tab-sidebar-tab-collection").expect("collection tab");
    let history = find("sidebar-tab-sidebar-tab-history").expect("history tab");
    assert_eq!(collection.role, "tab");
    assert_eq!(history.role, "tab");
    assert!(collection.focusable);

    let sidebar_underline =
        find("sidebar-tab-underline-sidebar-tab-collection").expect("active sidebar underline");
    let editor_underline = find("tab-headers-underline").expect("active editor underline");
    assert_eq!(sidebar_underline.rect[3], editor_underline.rect[3]);
    assert_eq!(sidebar_underline.fill, editor_underline.fill);
    assert!(sidebar_underline.fill.a > 0.0);
    let inactive_underline =
        find("sidebar-tab-underline-sidebar-tab-history").expect("inactive sidebar underline");
    assert_eq!(inactive_underline.fill.a, 0.0);

    rt.click("sidebar-tab-sidebar-tab-history");
    rt.frame(0.0);
    assert_eq!(rt.state.sidebar_tab, SidebarTab::History);
    assert!(
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("sidebar-tab-underline-sidebar-tab-history"))
            .is_some_and(|e| e.fill.a > 0.0),
        "active sidebar tab shows the underline"
    );
}

#[test]
fn request_tab_context_menu_closes_duplicates_and_switches_tabs() {
    let mut rt = runtime();
    let initial = rt.state.open_tabs.clone();
    let target = initial[0];

    let open_menu = |rt: &mut Runtime<PostmanState>, target: u64| {
        let (x, y) = rt
            .find(&format!("request-tab-{target}"))
            .expect("request tab");
        rt.button_down(x, y, rune::PointerButton::Secondary);
        rt.button_up(x, y, rune::PointerButton::Secondary);
        rt.frame(0.0);
        assert!(rt.state.context_menu.is_open());
        assert_eq!(rt.state.context_kind, ContextKind::RequestTab);
        assert_eq!(rt.state.context_target, Some(target));
        assert!(rt.find("request-tab-context-menu").is_some());
        assert!(rt.find("tree-context-menu").is_none());
    };

    open_menu(&mut rt, target);
    rt.click("request-tab-context-item-7"); // Duplicate tab
    rt.frame(0.0);
    assert_eq!(rt.state.open_tabs.len(), initial.len() + 1);
    assert!(!rt.state.context_menu.is_open());
    let duplicate = rt.state.active_request_id;
    assert!(!initial.contains(&duplicate));
    assert_eq!(rt.state.selected_node, Some(duplicate));

    open_menu(&mut rt, target);
    rt.click("request-tab-context-item-4"); // Close other tabs
    rt.frame(0.0);
    assert_eq!(rt.state.open_tabs, vec![target]);
    assert_eq!(rt.state.active_request_id, target);

    open_menu(&mut rt, target);
    rt.click("request-tab-context-item-3"); // Close tab
    rt.frame(0.0);
    assert!(!rt.state.open_tabs.contains(&target));
    assert!(!rt.state.context_menu.is_open());

    rt.update(|s, _| s.new_request(None));
    rt.frame(0.0);
    let last = rt.state.active_request_id;
    open_menu(&mut rt, last);
    rt.click("request-tab-context-item-5"); // Close all tabs
    rt.frame(0.0);
    assert!(!rt.state.open_tabs.contains(&target));
    assert!(!rt.state.open_tabs.contains(&last));
    assert_eq!(rt.state.open_tabs.len(), 1); // a blank tab stays open
}

#[test]
fn request_tab_context_menu_save_and_save_as() {
    let mut rt = runtime();
    let initial = rt.state.open_tabs.clone();
    let target = initial[0];
    let source = rt.state.draft_by_id(target).unwrap().to_spec();
    let dir = std::env::temp_dir().join(format!("apicraft-tab-save-{}", std::process::id()));
    rt.state.data_dir = Some(dir.clone());

    let open_menu = |rt: &mut Runtime<PostmanState>, target: u64| {
        let (x, y) = rt
            .find(&format!("request-tab-{target}"))
            .expect("request tab");
        rt.button_down(x, y, rune::PointerButton::Secondary);
        rt.button_up(x, y, rune::PointerButton::Secondary);
        rt.frame(0.0);
        assert!(rt.find("request-tab-context-menu").is_some());
    };

    // Save writes the workspace state immediately.
    open_menu(&mut rt, target);
    rt.click("request-tab-context-item-0"); // Save
    rt.frame(0.0);
    assert!(!rt.state.context_menu.is_open());
    assert!(rt.state.storage_error.is_none());
    assert!(std::fs::read(crate::store::state_file(&dir)).is_ok());
    assert!(!rt.state.last_saved.is_empty());

    // Save as opens a name dialog and clones the request with the chosen name.
    open_menu(&mut rt, target);
    rt.click("request-tab-context-item-1"); // Save as…
    rt.frame(0.0);
    assert!(matches!(
        rt.state.dialog,
        Some(Dialog::SaveAsRequest { source_id, .. }) if source_id == target
    ));
    assert!(rt.find("save-as-dialog").is_some());
    assert!(rt.find("dialog-name").is_some());

    rt.update(|s, _| {
        if let Some(Dialog::SaveAsRequest { name, .. }) = &mut s.dialog {
            *name = TextEdit::new("Saved copy");
        }
    });
    rt.click("dialog-save");
    rt.frame(0.0);
    assert!(rt.state.dialog.is_none());
    assert_eq!(rt.state.open_tabs.len(), initial.len() + 1);
    let copy_id = rt.state.active_request_id;
    assert!(!initial.contains(&copy_id));
    let copy = rt.state.draft_by_id(copy_id).unwrap().to_spec();
    assert_eq!(copy.name, "Saved copy");
    assert_eq!(copy.method, source.method);
    assert_eq!(copy.url, source.url);

    // Clean up the temporary auto-save directory.
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn codegen_dialog_renders_syntax_highlighted_scrollable_view() {
    let mut rt = runtime();
    rt.click("generate-code");
    rt.frame(0.0);
    let elements = rt.elements();
    let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key));
    let output = find("codegen-output").expect("code view");
    assert_ne!(
        output.role, "textbox",
        "generated code uses a syntax-highlighted CodeView, not a plain TextArea"
    );
    let viewport = find("codegen-viewport").expect("codegen viewport");
    assert_eq!(viewport.scroll_axes, [false, true]);
    assert!(viewport.rect[3] > 100.0);
}

#[test]
fn editor_tab_add_row_buttons_share_the_top_right_position() {
    let mut rt = runtime();
    type RowCount = fn(&PostmanState) -> usize;
    let cases: [(&str, &str, &str, RowCount); 4] = [
        ("tab-headers", "headers-panel", "add-header", |s| {
            s.active_draft().unwrap().headers.len()
        }),
        ("tab-params", "params-panel", "add-param-row", |s| {
            s.active_draft().unwrap().query_params.len()
        }),
        ("tab-body", "body-panel", "add-body-kv", |s| {
            s.active_draft().unwrap().params.len()
        }),
        ("tab-variables", "variables-panel", "add-variable", |s| {
            s.active_draft().unwrap().response_variables.len()
        }),
    ];
    for (tab, panel_key, add_key, count) in cases {
        rt.click(tab);
        if tab == "tab-body" {
            rt.update(|s, _| {
                s.active_draft_mut().unwrap().body_type = BodyType::UrlEncoded;
            });
        }
        rt.frame(0.0);
        let elements = rt.elements();
        let find = |key: &str| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
        };
        let panel = find(panel_key).rect;
        let add = find(add_key).rect;
        assert!(
            add[1] >= panel[1] && add[1] + add[3] <= panel[1] + 80.0,
            "{add_key} sits in the panel top toolbar: {:?} vs {:?}",
            add,
            panel
        );
        assert!(
            add[0] + add[2] >= panel[0] + panel[2] - 40.0,
            "{add_key} is right aligned: {:?} vs {:?}",
            add,
            panel
        );
        let before = count(&rt.state);
        rt.click(add_key);
        rt.frame(0.0);
        assert_eq!(count(&rt.state), before + 1, "{add_key} appends a row");
    }
}

#[test]
fn new_request_tabs_expose_settings_bulk_edit_auth_and_body_controls() {
    let mut rt = runtime();
    rt.click("tab-settings");
    rt.frame(0.0);
    assert!(rt.find("request-settings-scroll").is_some());
    assert!(rt.find("request-setting-timeout").is_some());
    assert!(rt.find("request-setting-follow").is_some());

    rt.click("tab-headers");
    rt.frame(0.0);
    assert!(rt.find("bulk-edit-headers").is_some());
    rt.click("bulk-edit-headers");
    rt.frame(0.0);
    assert!(rt.find("bulk-edit-text").is_some());
    rt.update(|s, _| {
        if let Some(Dialog::BulkEdit { text, .. }) = &mut s.dialog {
            **text = TextEdit::new("X-A: 1\nX-B: 2");
        }
    });
    rt.click("dialog-save");
    rt.frame(0.0);
    let draft = rt.state.active_draft().unwrap();
    assert!(
        draft
            .headers
            .iter()
            .any(|row| row.name.text == "X-A" && row.value.text == "1")
    );
    assert!(
        draft
            .headers
            .iter()
            .any(|row| row.name.text == "X-B" && row.value.text == "2")
    );

    rt.click("tab-body");
    rt.frame(0.0);
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.body_type = BodyType::Graphql;
        draft.body = TextEdit::new("query Ping { ping }");
    });
    rt.frame(0.0);
    assert!(rt.find("graphql-variables").is_some());
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().body_type = BodyType::Binary;
    });
    rt.frame(0.0);
    assert!(rt.find("binary-choose-file").is_some());
    assert!(rt.find("binary-content-type").is_some());
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().body_type = BodyType::RawText;
    });
    rt.frame(0.0);
    assert!(rt.find("raw-content-type").is_some());

    rt.click("tab-auth");
    rt.frame(0.0);
    assert!(rt.find("auth-inherit-row").is_some());
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().auth.auth_type = AuthType::OAuth2;
    });
    rt.frame(0.0);
    assert!(rt.find("auth-oauth-scroll").is_some());
    assert!(rt.find("oauth-client-id").is_some());
    assert!(rt.find("oauth-get-token").is_some());
    rt.update(|s, _| {
        s.active_draft_mut().unwrap().auth.auth_type = AuthType::AwsSigV4;
    });
    rt.frame(0.0);
    assert!(rt.find("auth-aws-access-key").is_some());
    assert!(rt.find("auth-aws-service").is_some());
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.auth.auth_type = AuthType::BearerToken;
        draft.auth.token = TextEdit::new(format!(
            "{}.{}.signature",
            crate::state::auth::base64_url_encode(br#"{"alg":"HS256"}"#),
            crate::state::auth::base64_url_encode(br#"{"sub":"alice"}"#)
        ));
    });
    rt.frame(0.0);
    assert!(rt.find("auth-jwt-summary").is_some());
}

#[test]
fn collection_folder_globals_and_runner_setup_dialogs_open() {
    let mut rt = runtime();
    assert!(rt.find("collection-settings").is_some());
    rt.click("collection-settings");
    rt.frame(0.0);
    assert!(rt.find("collection-settings-dialog").is_some());
    assert!(rt.find("settings-pre-script").is_some());
    rt.click("dialog-cancel");
    rt.frame(0.0);

    rt.click("sidebar-tab-sidebar-tab-environment");
    rt.frame(0.0);
    assert!(rt.find("edit-globals").is_some());
    assert!(rt.find("import-environment").is_some());
    assert!(rt.find("export-environment").is_some());
    assert!(rt.find("export-globals").is_some());
    rt.click("edit-globals");
    rt.frame(0.0);
    assert!(rt.find("variables-dialog").is_some());
    assert!(rt.find("variables-add-var").is_some());
    rt.click("dialog-cancel");
    rt.frame(0.0);

    let folder_id = rt.state.active_workspace().tree[0].id();
    rt.update(|s, tx| {
        let entries = crate::ui::context_menu::entries_for(true);
        s.open_context_menu(folder_id, 120.0, 220.0, &entries);
        tx.instant();
    });
    rt.frame(0.0);
    assert!(rt.find("tree-context-item-10").is_some());
    rt.click("tree-context-item-10");
    rt.frame(0.0);
    assert!(rt.find("folder-settings-dialog").is_some());
    rt.click("dialog-cancel");
    rt.frame(0.0);

    rt.update(|s, tx| {
        let entries = crate::ui::context_menu::entries_for(true);
        s.open_context_menu(folder_id, 120.0, 220.0, &entries);
        tx.instant();
    });
    rt.frame(0.0);
    rt.click("tree-context-item-9");
    rt.frame(0.0);
    assert!(rt.find("runner-setup-dialog").is_some());
    assert!(rt.find("runner-setup-iterations").is_some());
    assert!(rt.find("runner-setup-data-file").is_some());
}

#[test]
fn response_viewer_supports_search_compare_and_image_preview() {
    let mut rt = runtime();
    let png = {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        cursor.into_inner()
    };
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        let body = "hello alpha\nbeta alpha";
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".into(),
            body: body.into(),
            raw_body: body.as_bytes().to_vec(),
            bytes_received: body.len() as u64,
            body_file: None,
            headers: vec![("content-type".into(), "text/plain".into())],
            duration_ms: 1,
            test_results: vec![],
            final_url: None,
        });
        draft.response_body = TextEdit::new(body);
        draft.previous_response = Some(ResponseView {
            status: 200,
            reason: "OK".into(),
            body: "hello alpha\nold".into(),
            raw_body: b"hello alpha\nold".to_vec(),
            bytes_received: 17,
            body_file: None,
            headers: vec![("content-type".into(), "text/plain".into())],
            duration_ms: 1,
            test_results: vec![],
            final_url: None,
        });
        s.response_search = TextEdit::new("alpha");
        s.response_body_view = ResponseTab::Formatted;
    });
    rt.frame(0.0);
    assert!(rt.find("response-search").is_some());
    assert!(rt.find("response-search-count").is_some());

    rt.update(|s, _| s.response_search = TextEdit::new(""));
    rt.frame(0.0);
    rt.click("save-example");
    rt.frame(0.0);
    assert_eq!(rt.state.active_draft().unwrap().saved_examples.len(), 1);
    rt.click("response-tab-examples");
    rt.frame(0.0);
    assert!(rt.find("example-row-0").is_some());
    rt.click("response-tab-compare");
    rt.frame(0.0);
    assert!(rt.find("response-compare").is_some());

    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.response = Some(ResponseView {
            status: 200,
            reason: "OK".into(),
            body: String::new(),
            raw_body: png.clone(),
            bytes_received: png.len() as u64,
            body_file: None,
            headers: vec![("content-type".into(), "image/png".into())],
            duration_ms: 1,
            test_results: vec![],
            final_url: None,
        });
        s.response_body_view = ResponseTab::Formatted;
    });
    rt.frame(0.0);
    assert!(rt.find("response-image").is_some());
}

#[test]
fn variable_status_strip_reports_resolved_and_unresolved_variables() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let draft = s.active_draft_mut().unwrap();
        draft.url = TextEdit::new("{{base_url}}/items/{{missing_var}}");
    });
    rt.frame(0.0);
    assert!(rt.find("variable-status-row").is_some());
    assert!(rt.find("variable-chip-base_url").is_some());
    assert!(rt.find("variable-chip-missing_var").is_some());
    assert!(rt.find("unresolved-variables").is_some());
}
