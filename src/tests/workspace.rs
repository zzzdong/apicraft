use super::*;

#[test]
fn sidebar_tree_creates_requests_folders_and_request_tabs() {
    let mut rt = runtime();
    let initial = rt.state.open_tabs.len();
    assert_eq!(initial, 2);
    assert!(rt.find("sidebar-tree").is_some());

    rt.click("new-request");
    rt.frame(0.0);
    assert_eq!(rt.state.open_tabs.len(), initial + 1);
    let created = rt.state.active_request_id;
    assert!(rt.find(&format!("request-tab-{created}")).is_some());
    assert!(rt.find(&format!("tree-node-{created}")).is_some());

    rt.click("new-folder");
    rt.frame(0.0);
    let folder = rt.state.selected_node.expect("new folder selected");
    assert!(rt.find(&format!("tree-node-{folder}")).is_some());

    rt.click(&format!("close-tab-{created}"));
    rt.frame(0.0);
    assert_eq!(rt.state.open_tabs.len(), initial);
    assert_ne!(rt.state.active_request_id, created);

    let post_id = rt
        .state
        .request_id_named("Post echo")
        .expect("starter request");
    rt.click(&format!("tree-node-{post_id}"));
    rt.frame(0.0);
    assert_eq!(rt.state.active_request_id, post_id);
    assert!(rt.find(&format!("request-tab-{post_id}")).is_some());
}

#[test]
fn environment_manager_dialog_adds_variables() {
    let mut rt = runtime();
    let env_id = rt.state.active_environment_id.expect("Local env");
    let before = rt
        .state
        .active_workspace()
        .environments
        .iter()
        .find(|e| e.id == env_id)
        .unwrap()
        .vars
        .len();
    rt.click("manage-env-appbar");
    rt.frame(0.0);
    assert!(rt.find("environment-dialog").is_some());
    assert!(rt.find("dialog-save").is_some());
    rt.click("dialog-add-var");
    rt.frame(0.0);
    match &rt.state.dialog {
        Some(Dialog::Environment { vars, .. }) => {
            assert_eq!(vars.len(), before + 1, "dialog holds the new variable");
        }
        _ => panic!("environment dialog is open"),
    }
    rt.click("dialog-save");
    rt.frame(0.0);
    assert!(rt.state.dialog.is_none());
    assert!(rt.find("environment-dialog").is_none());
    assert_eq!(
        rt.state
            .active_workspace()
            .environments
            .iter()
            .find(|e| e.id == env_id)
            .unwrap()
            .vars
            .len(),
        before + 1,
        "saved environment keeps the new variable"
    );
}

#[test]
fn workspace_manager_creates_and_switches_workspaces() {
    let mut rt = runtime();
    let before = rt.state.workspaces.len();
    rt.click("new-workspace");
    rt.frame(0.0);
    assert!(rt.find("workspace-dialog").is_some());
    rt.click("dialog-save");
    rt.frame(0.0);

    assert_eq!(rt.state.workspaces.len(), before + 1);
    assert_eq!(rt.state.active_workspace().name, "New workspace");
    assert_eq!(rt.state.open_tabs.len(), 1);
    assert!(
        rt.find("tree-node-1").is_none(),
        "tabs belong to the active workspace"
    );
    assert!(
        rt.find(&format!("request-tab-{}", rt.state.active_request_id))
            .is_some()
    );
}

#[test]
fn context_menu_renames_clones_and_deletes_requests() {
    let mut rt = runtime();
    let get_id = rt
        .state
        .request_id_named("Get hello")
        .expect("starter request");

    // Rename via context menu.
    rt.update(|s, _| {
        let entries = crate::ui::context_menu::entries();
        s.open_context_menu(get_id, 120.0, 220.0, &entries);
    });
    rt.frame(0.0);
    assert!(
        rt.find("tree-context-menu").is_some(),
        "context menu is mounted"
    );
    assert!(rt.find("tree-context-item-0").is_some(), "Rename item");
    assert!(rt.find("tree-context-item-1").is_some(), "Clone item");
    assert!(rt.find("tree-context-item-6").is_some(), "Delete item");
    rt.click("tree-context-item-0");
    rt.frame(0.0);
    assert!(matches!(rt.state.dialog, Some(Dialog::RenameNode { id, .. }) if id == get_id));
    rt.click("dialog-cancel");
    rt.frame(0.0);

    // Clone via context menu.
    rt.update(|s, _| {
        let entries = crate::ui::context_menu::entries();
        s.open_context_menu(get_id, 120.0, 220.0, &entries);
    });
    rt.frame(0.0);
    rt.click("tree-context-item-1");
    rt.frame(0.0);
    assert!(
        !rt.state.context_menu.is_open(),
        "menu closes after choosing"
    );
    let clone_id = rt
        .state
        .request_id_named("Get hello copy")
        .expect("cloned request");
    assert_ne!(clone_id, get_id);
    assert_eq!(rt.state.active_request_id, clone_id);
    assert!(rt.find(&format!("tree-node-{clone_id}")).is_some());
    assert!(rt.find(&format!("request-tab-{clone_id}")).is_some());

    // Delete the clone via context menu.
    rt.update(|s, _| {
        let entries = crate::ui::context_menu::entries();
        s.open_context_menu(clone_id, 120.0, 260.0, &entries);
    });
    rt.frame(0.0);
    rt.click("tree-context-item-6");
    rt.frame(0.0);
    assert!(rt.state.request_id_named("Get hello copy").is_none());
    assert!(rt.find(&format!("tree-node-{clone_id}")).is_none());
    assert_eq!(rt.state.active_request_id, get_id);
}

#[test]
fn sidebar_search_filters_the_collection_tree() {
    let mut rt = runtime();
    let get_id = rt.state.request_id_named("Get hello").unwrap();
    let post_id = rt.state.request_id_named("Post echo").unwrap();
    assert!(rt.find("tree-search").is_some());

    rt.update(|s, _| s.collection_search = TextEdit::new("post"));
    rt.frame(0.0);
    assert!(rt.find(&format!("tree-node-{post_id}")).is_some());
    assert!(
        rt.find(&format!("tree-node-{get_id}")).is_none(),
        "non-matching requests are hidden"
    );

    // Folders stay visible while searching even if collapsed.
    let folder_id = rt.state.active_workspace().tree[0].id();
    rt.update(|s, _| {
        s.toggle_folder(folder_id);
        s.collection_search = TextEdit::new("echo");
    });
    rt.frame(0.0);
    assert!(rt.find(&format!("tree-node-{post_id}")).is_some());
    assert!(rt.find(&format!("tree-node-{folder_id}")).is_some());

    rt.update(|s, _| s.collection_search = TextEdit::new("no-such-request"));
    rt.frame(0.0);
    assert!(rt.find("tree-search-empty").is_some());
    assert!(rt.find(&format!("tree-node-{post_id}")).is_none());
}

#[test]
fn environment_tab_edits_deletes_and_clears_active_environment() {
    let mut rt = runtime();
    let env_id = rt.state.active_environment_id.expect("starter env");
    rt.update(|s, _| s.sidebar_tab = SidebarTab::Environment);
    rt.frame(0.0);
    assert!(rt.find("env-row-none").is_some());
    assert!(rt.find(&format!("env-edit-{env_id}")).is_some());
    assert!(rt.find(&format!("env-delete-{env_id}")).is_some());

    rt.click(&format!("env-edit-{env_id}"));
    rt.frame(0.0);
    assert!(
        matches!(rt.state.dialog, Some(Dialog::Environment { editing_id: Some(id), .. }) if id == env_id)
    );
    rt.click("dialog-cancel");
    rt.frame(0.0);

    rt.click("env-row-none");
    rt.frame(0.0);
    assert_eq!(rt.state.active_environment_id, None);

    rt.click(&format!("env-delete-{env_id}"));
    rt.frame(0.0);
    assert!(rt.state.active_workspace().environments.is_empty());
    assert_eq!(rt.state.active_environment_id, None);
    assert!(rt.find(&format!("env-row-{env_id}")).is_none());
}
