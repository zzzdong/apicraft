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
            bytes_received: long.len() as u64,
            body_file: None,
            headers: vec![],
            duration_ms: 0,
            test_results: vec![],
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
        .find(|element| element.key.as_deref() == Some("response-body-text"))
        .expect("response body text")
        .scrolled;
    let (x, y) = rt.find("response-body").expect("visible body viewport");
    rt.wheel(x, y, -300.0);
    rt.frame(0.05);
    let after = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("response-body-text"))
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
        find("request-body").is_some() && find("body-line-no-1").is_some(),
        "editable body text and line numbers are rendered"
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
        });
        draft.response_body = TextEdit::new(body);
        s.response_body_view = "json".to_string();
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
    assert!(
        find("response-body-text").is_some(),
        "code line text is rendered"
    );
    assert!(
        find("response-line-no-0").is_some(),
        "line number gutter is rendered"
    );
    assert!(
        find("response-tab-json").is_some()
            && find("response-tab-raw").is_some()
            && find("response-tab-headers").is_some()
            && find("response-tab-tests").is_some(),
        "all response tabs are available"
    );
    assert!(
        elements
            .iter()
            .any(|e| e.key.as_deref() == Some("tab-badge-text") && e.text.as_deref() == Some("2")),
        "headers tab shows the response header count"
    );

    for tab in [
        "response-tab-json",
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
    assert!(rt.find("response-body-text").is_some());
    assert!(rt.find("response-headers-panel").is_none());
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
