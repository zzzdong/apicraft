use super::http::{append_query, run_pre_request_script, substitute_variables};
use ::http::Method;

use super::*;

fn collect_headers(rows: &[HeaderRow]) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|row| {
            let name = row.name.text.trim();
            if name.is_empty() {
                return None;
            }
            Some((name.to_owned(), row.value.text.trim().to_owned()))
        })
        .collect()
}

#[test]
fn method_list_covers_all_standard_http_methods() {
    assert_eq!(MethodChoice::ALL.len(), 9);
    for choice in MethodChoice::ALL {
        assert_eq!(MethodChoice::from_id(choice.id()), choice);
        assert_eq!(MethodChoice::from_label(choice.label()), Some(choice));
    }
    assert_eq!(MethodChoice::Put.http(), Method::PUT);
    assert_eq!(MethodChoice::Patch.http(), Method::PATCH);
    assert_eq!(MethodChoice::Options.http(), Method::OPTIONS);
    assert_eq!(MethodChoice::Trace.http(), Method::TRACE);
}

#[test]
fn header_rows_collect_named_pairs_and_skip_blank_rows() {
    let rows = vec![
        HeaderRow::new("X-One", "1"),
        HeaderRow::new("  ", "ignored"),
        HeaderRow::new("Accept", "text/plain"),
        HeaderRow::new("X-Two", "a:b"),
    ];
    assert_eq!(
        collect_headers(&rows),
        vec![
            ("X-One".to_owned(), "1".to_owned()),
            ("Accept".to_owned(), "text/plain".to_owned()),
            ("X-Two".to_owned(), "a:b".to_owned()),
        ]
    );
}

#[test]
fn header_rows_can_be_added_and_removed_while_keeping_one_row() {
    let mut draft = RequestDraft::new("Untitled", None);
    assert_eq!(draft.headers.len(), 1);
    draft.add_header();
    assert_eq!(draft.headers.len(), 2);
    draft.headers[0].name = TextEdit::new("X-One");
    draft.headers[0].value = TextEdit::new("1");
    draft.headers[1].name = TextEdit::new("X-Two");
    draft.remove_header(0);
    assert_eq!(draft.headers.len(), 1);
    assert_eq!(draft.headers[0].name.text, "X-Two");
    draft.remove_header(0);
    assert_eq!(draft.headers.len(), 1);
    assert_eq!(draft.headers[0].name.text, "");
}

#[test]
fn query_appends_with_the_right_separator_and_encoding() {
    assert_eq!(append_query("http://x/a", &[]), "http://x/a");
    assert_eq!(
        append_query("http://x/a", &[("q".to_owned(), "hello world".to_owned())]),
        "http://x/a?q=hello%20world"
    );
    assert_eq!(
        append_query("http://x/a?x=1", &[("y".to_owned(), "a&b".to_owned())]),
        "http://x/a?x=1&y=a%26b"
    );
}

#[test]
fn environment_variables_substitute_placeholders_once() {
    let vars = vec![
        ("base_url".to_owned(), "http://localhost:8787".to_owned()),
        ("token".to_owned(), "abc".to_owned()),
    ];
    assert_eq!(
        substitute_variables("{{base_url}}/hello?t={{token}}&x={{missing}}", &vars),
        "http://localhost:8787/hello?t=abc&x={{missing}}"
    );
}

#[test]
fn pre_request_script_collects_headers_query_and_reads_env() {
    let vars = vec![("token".to_owned(), "secret".to_owned())];
    let effects = run_pre_request_script(
        r#"
        setHeader("Authorization", "Bearer " + getEnv("token"));
        setHeader("X-N", 42);
        setQuery("page", "2");
        console.log("ready");
        "#,
        &vars,
    )
    .expect("script runs");
    assert_eq!(
        effects.headers,
        vec![
            ("Authorization".to_owned(), "Bearer secret".to_owned()),
            ("X-N".to_owned(), "42".to_owned()),
        ]
    );
    assert_eq!(effects.query, vec![("page".to_owned(), "2".to_owned())]);
    assert!(
        effects.logs.iter().any(|line| line.contains("ready")),
        "logs: {:?}",
        effects.logs
    );
}

#[test]
fn pre_request_script_error_is_reported() {
    let error =
        run_pre_request_script(r#"throw new Error("boom");"#, &[]).expect_err("script throws");
    assert!(error.contains("boom"), "error: {error}");
}

#[test]
fn workspace_tree_and_request_tabs_support_crud() {
    let mut state = PostmanState::default();
    assert_eq!(state.open_tabs.len(), 2);
    let initial_ws = state.active_workspace_id;
    let folder_id = state
        .active_workspace()
        .tree
        .iter()
        .find_map(|node| match node {
            TreeNode::Folder { id, .. } => Some(*id),
            _ => None,
        })
        .expect("starter folder");

    state.new_request(Some(folder_id));
    assert_eq!(state.open_tabs.len(), 3);
    let created = state.active_request_id;
    assert_eq!(
        state.active_draft().map(|d| d.name.as_str()),
        Some("Untitled request")
    );

    state.rename_node(created, "Create item".to_owned());
    assert_eq!(
        state.active_draft().map(|d| d.name.as_str()),
        Some("Create item")
    );

    state.new_folder(None);
    let new_folder = state.selected_node.expect("folder selected");
    assert!(
        find_node(&state.active_workspace().tree, new_folder)
            .unwrap()
            .is_folder()
    );

    state.delete_node(new_folder);
    assert!(find_node(&state.active_workspace().tree, new_folder).is_none());
    state.delete_node(created);
    assert_eq!(state.open_tabs.len(), 2);
    assert_ne!(state.active_request_id, created);

    state.new_workspace("Team API".to_owned());
    assert_ne!(state.active_workspace_id, initial_ws);
    assert_eq!(state.active_workspace().name, "Team API");
    assert_eq!(state.open_tabs.len(), 1);

    state.switch_workspace(initial_ws);
    assert_eq!(state.active_workspace().id, initial_ws);
    assert_eq!(
        state.open_tabs.len(),
        1,
        "switching workspaces opens that workspace's first request"
    );
}

#[test]
fn clone_node_copies_requests_and_folders_with_new_ids() {
    let mut state = PostmanState::default();
    let get_id = state
        .request_id_named("Get hello")
        .expect("starter request");
    let folder_id = state.active_workspace().tree[0].id();
    {
        let draft = state.active_draft_mut().expect("source draft");
        draft.tests_enabled = true;
        draft.tests = TextEdit::new("expect(response.status).to.equal(200);");
        draft
            .response_variables
            .push(crate::state::ResponseVariable::new(
                "token",
                crate::state::ResponseVariableSource::JsonPath,
                "$.token",
            ));
        draft
            .variable_pickers
            .push(anomaly_rune_ui::PickerState::new());
    }

    let cloned_request = state.clone_node(get_id).expect("clone request");
    assert_ne!(cloned_request, get_id);
    assert_eq!(state.active_request_id, cloned_request);
    assert_eq!(state.active_draft().unwrap().name, "Get hello copy");
    assert_eq!(state.active_draft().unwrap().url.text, "{{base_url}}/hello");
    assert!(state.active_draft().unwrap().tests_enabled);
    assert_eq!(
        state.active_draft().unwrap().tests.text,
        "expect(response.status).to.equal(200);"
    );
    assert_eq!(state.active_draft().unwrap().response_variables.len(), 1);
    assert_eq!(state.active_draft().unwrap().variable_pickers.len(), 1);
    assert_eq!(state.open_tabs.len(), 3);

    let cloned_folder = state.clone_node(folder_id).expect("clone folder");
    assert_ne!(cloned_folder, folder_id);
    assert_eq!(
        state.active_workspace().tree.len(),
        2,
        "folder copy is a sibling"
    );
    let folder = state
        .active_workspace()
        .tree
        .iter()
        .find(|node| node.id() == cloned_folder)
        .unwrap();
    let TreeNode::Folder { name, children, .. } = folder else {
        panic!("cloned node should be a folder");
    };
    assert_eq!(name, "Getting started copy");
    assert_eq!(children.len(), 3, "cloned folder keeps cloned descendants");
    assert!(
        children
            .iter()
            .all(|child| child.id() != get_id && child.id() != cloned_request)
    );
}

#[test]
fn deleting_the_only_workspace_replaces_it_without_panicking() {
    let mut state = PostmanState::default();
    let only = state.active_workspace_id;
    assert!(
        state.active_environment_id.is_some(),
        "starter workspace has an active environment"
    );
    state.delete_workspace(only);
    assert_eq!(state.workspaces.len(), 1);
    assert_eq!(state.active_workspace().name, "Default");
    assert!(!state.open_tabs.is_empty());
    assert!(state.active_draft().is_some());
}

#[test]
fn deleting_an_active_workspace_with_environment_switches_to_another() {
    let mut state = PostmanState::default();
    let first = state.active_workspace_id;
    state.new_workspace("Second".to_owned());
    let second = state.active_workspace_id;
    assert_ne!(second, first);
    state.new_environment("Prod".to_owned());
    assert_eq!(state.active_workspace_id, second);
    state.delete_workspace(second);
    assert_eq!(state.workspaces.len(), 1);
    assert_eq!(state.active_workspace_id, first);
    assert!(state.active_draft().is_some());
}

#[test]
fn containing_folder_finds_the_immediate_parent() {
    let state = PostmanState::default();
    let folder_id = state.active_workspace().tree[0].id();
    let request_id = state.request_id_named("Get hello").unwrap();
    assert_eq!(
        crate::state::tree::containing_folder(&state.active_workspace().tree, request_id),
        Some(folder_id)
    );
    assert_eq!(
        crate::state::tree::containing_folder(&state.active_workspace().tree, folder_id),
        None
    );
}

#[test]
fn cookie_path_domain_and_secure_rules() {
    let parsed = Cookie::parse(
        "theme=dark; Path=/api; Domain=Example.COM",
        "https://example.com/api/login",
    )
    .expect("domain attribute is case-insensitive");
    assert_eq!(parsed.domain, "example.com");
    let mut jar = CookieJar::default();
    jar.set_cookie(parsed);
    assert_eq!(
        jar.cookie_header("example.com", "/api", true),
        Some("theme=dark".to_owned()),
        "cookie path matches the exact request path"
    );
    assert_eq!(
        jar.cookie_header("example.com", "/api/", true),
        Some("theme=dark".to_owned())
    );
    assert_eq!(jar.cookie_header("example.com", "/apix", true), None);

    assert!(
        Cookie::parse("sid=1; Secure", "http://example.com/").is_none(),
        "Secure cookies from insecure origins are rejected"
    );
    assert!(Cookie::parse("sid=1; Secure", "https://example.com/").is_some());

    jar.set_cookie(Cookie::parse("old=1; Max-Age=3600", "https://example.com/").unwrap());
    jar.set_cookie(Cookie::parse("old=1; Max-Age=0", "https://example.com/").unwrap());
    assert!(
        jar.cookies.iter().all(|cookie| cookie.name != "old"),
        "expired cookies are evicted"
    );
}

#[test]
fn replay_history_restores_auth_tests_description_and_variables() {
    let mut state = PostmanState::default();
    let mut entry = RequestHistoryEntry::new(
        1,
        "POST".to_owned(),
        "https://api.test/x".to_owned(),
        200,
        "OK".to_owned(),
        1,
        String::new(),
        Vec::new(),
    );
    entry.request = Some(HistoryRequest {
        method: "POST".to_owned(),
        url: "https://api.test/x".to_owned(),
        headers: Vec::new(),
        query_params: Vec::new(),
        body_type: BodyType::Json,
        body: "{}".to_owned(),
        params: Vec::new(),
        auth: Some(AuthSpec {
            auth_type: AuthType::BearerToken,
            token: "tok".to_owned(),
            ..AuthSpec::default()
        }),
        description: Some("Docs".to_owned()),
        tags: Some(vec!["billing".to_owned()]),
        tests_enabled: Some(true),
        tests: Some("pm.assert(true, \"ok\");".to_owned()),
        response_variables: Some(vec![ResponseVariableSpec {
            name: "id".to_owned(),
            source: ResponseVariableSource::JsonPath,
            expression: "$.id".to_owned(),
        }]),
    });
    state.history.push(entry);
    state.replay_history_entry(1);
    let draft = state.active_draft().expect("active draft");
    assert_eq!(draft.auth.auth_type, AuthType::BearerToken);
    assert_eq!(draft.auth.token.text, "tok");
    assert_eq!(draft.description.text, "Docs");
    assert_eq!(draft.tags.len(), 1);
    assert_eq!(draft.tags[0].text, "billing");
    assert!(draft.tests_enabled);
    assert_eq!(draft.tests.text, "pm.assert(true, \"ok\");");
    assert_eq!(draft.response_variables.len(), 1);
    assert_eq!(draft.variable_pickers.len(), 1);
}

#[test]
fn deleting_a_request_cancels_its_in_flight_token() {
    let mut state = PostmanState::default();
    let post_id = state.request_id_named("Post echo").expect("post request");
    let token = state.draft_by_id(post_id).unwrap().cancel.clone();
    assert!(!token.is_cancelled());
    state.delete_node(post_id);
    assert!(
        token.is_cancelled(),
        "deleting a node must cancel its in-flight transport token"
    );
}
