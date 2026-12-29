//! Right-click context menus for sidebar tree items and open request tabs.

use anomaly_rune_ui::{ActionMenu, MenuEntry, MenuItem, Paint};
use rune::{El, Tx, el};
use rune_theme_opencode::icons;

use crate::state::{ContextKind, Dialog, PostmanState};

pub(crate) const RENAME: &str = "tree-rename";
pub(crate) const CLONE: &str = "tree-clone";
pub(crate) const NEW_REQUEST: &str = "tree-new-request";
pub(crate) const NEW_FOLDER: &str = "tree-new-folder";
pub(crate) const DELETE: &str = "tree-delete";
pub(crate) const RUN: &str = "tree-run";
pub(crate) const RUN_OPTIONS: &str = "tree-run-options";
pub(crate) const FOLDER_SETTINGS: &str = "tree-folder-settings";

pub(crate) const TAB_SAVE: &str = "request-tab-save";
pub(crate) const TAB_SAVE_AS: &str = "request-tab-save-as";
pub(crate) const TAB_CLOSE: &str = "request-tab-close";
pub(crate) const TAB_CLOSE_OTHERS: &str = "request-tab-close-others";
pub(crate) const TAB_CLOSE_ALL: &str = "request-tab-close-all";
pub(crate) const TAB_DUPLICATE: &str = "request-tab-duplicate";

pub(crate) fn entries() -> Vec<MenuEntry> {
    entries_for(false)
}

/// Context-menu entries for the target item; folders also offer "Run collection".
pub(crate) fn entries_for(is_folder: bool) -> Vec<MenuEntry> {
    let mut items: Vec<MenuEntry> = vec![
        MenuItem::new(RENAME, "Rename…")
            .icon(&icons::PENCIL_LINE)
            .into(),
        MenuItem::new(CLONE, "Clone").icon(&icons::COPY).into(),
        MenuEntry::Separator,
        MenuItem::new(NEW_REQUEST, "New request")
            .icon(&icons::PLUS)
            .into(),
        MenuItem::new(NEW_FOLDER, "New folder")
            .icon(&icons::FOLDER_ADD_LEFT)
            .into(),
        MenuEntry::Separator,
        MenuItem::new(DELETE, "Delete")
            .icon(&icons::TRASH)
            .danger(true)
            .into(),
    ];
    if is_folder {
        items.push(MenuEntry::Separator);
        items.push(
            MenuItem::new(RUN, "Run collection")
                .icon(&icons::TASK)
                .into(),
        );
        items.push(
            MenuItem::new(RUN_OPTIONS, "Run with options…")
                .icon(&icons::TASK)
                .into(),
        );
        items.push(
            MenuItem::new(FOLDER_SETTINGS, "Folder settings…")
                .icon(&icons::SETTINGS_GEAR)
                .into(),
        );
    }
    items
}

/// Context-menu entries for an open request tab in the top tab strip.
pub(crate) fn tab_entries() -> Vec<MenuEntry> {
    vec![
        MenuItem::new(TAB_SAVE, "Save")
            .icon(&icons::DOWNLOAD)
            .into(),
        MenuItem::new(TAB_SAVE_AS, "Save as…")
            .icon(&icons::COPY)
            .into(),
        MenuEntry::Separator,
        MenuItem::new(TAB_CLOSE, "Close tab")
            .icon(&icons::CLOSE_SMALL)
            .into(),
        MenuItem::new(TAB_CLOSE_OTHERS, "Close other tabs")
            .icon(&icons::CLOSE_SMALL)
            .into(),
        MenuItem::new(TAB_CLOSE_ALL, "Close all tabs")
            .icon(&icons::CLOSE_SMALL)
            .into(),
        MenuEntry::Separator,
        MenuItem::new(TAB_DUPLICATE, "Duplicate tab")
            .icon(&icons::COPY)
            .into(),
    ]
}

fn run_tab(s: &mut PostmanState, id: &str, target: Option<u64>) {
    let Some(request_id) = target else {
        return;
    };
    match id {
        TAB_SAVE => {
            if let Err(err) = s.save_now() {
                s.dialog = Some(Dialog::Message {
                    title: "Save failed".to_owned(),
                    body: err,
                });
            }
        }
        TAB_SAVE_AS => s.open_save_as_dialog(request_id),
        TAB_CLOSE => s.close_tab(request_id),
        TAB_CLOSE_OTHERS => {
            let others: Vec<u64> = s
                .open_tabs
                .iter()
                .copied()
                .filter(|&open| open != request_id)
                .collect();
            for other in others {
                s.close_tab(other);
            }
            s.open_request(request_id);
        }
        TAB_CLOSE_ALL => {
            let all = s.open_tabs.clone();
            for open in all {
                s.close_tab(open);
            }
        }
        TAB_DUPLICATE => {
            s.clone_node(request_id);
        }
        _ => {}
    }
}

pub(crate) fn run(s: &mut PostmanState, id: &str, tx: &mut Tx) {
    let kind = s.context_kind;
    let target = s.context_target;
    s.close_context_menu();
    if kind == ContextKind::RequestTab {
        run_tab(s, id, target);
        tx.instant();
        return;
    }
    match id {
        RENAME => {
            if let Some(id) = target {
                s.open_rename_node_dialog(id);
            }
        }
        CLONE => {
            if let Some(id) = target {
                s.clone_node(id);
            }
        }
        NEW_REQUEST => {
            let parent = target.and_then(|id| {
                if s.is_folder(id) {
                    Some(id)
                } else {
                    crate::state::tree::containing_folder(&s.active_workspace().tree, id)
                }
            });
            s.new_request(parent);
        }
        NEW_FOLDER => {
            let parent = target.and_then(|id| {
                if s.is_folder(id) {
                    Some(id)
                } else {
                    crate::state::tree::containing_folder(&s.active_workspace().tree, id)
                }
            });
            s.new_folder(parent);
        }
        DELETE => {
            if let Some(id) = target {
                s.delete_node(id);
            }
        }
        RUN => {
            if let Some(id) = target {
                s.run_node(id, tx);
            }
        }
        RUN_OPTIONS => {
            if let Some(id) = target {
                s.open_runner_setup(id);
            }
        }
        FOLDER_SETTINGS => {
            if let Some(id) = target {
                s.open_folder_settings(id);
            }
        }
        _ => {}
    }
    tx.instant();
}

/// Mounts the menu anchored to an invisible 1×1 element at the right-click point.
pub(crate) fn mount(s: &PostmanState, p: Paint, layer: &mut Vec<El>) {
    if !s.context_menu.is_open() {
        return;
    }
    let Some([x, y]) = s.context_point else {
        return;
    };
    layer.push(
        el().key("context-anchor")
            .absolute(x, y)
            .size(1.0, 1.0)
            .a11y_hidden(),
    );
    let is_tab = s.context_kind == ContextKind::RequestTab;
    let entries = if is_tab {
        tab_entries()
    } else {
        entries_for(s.context_target.is_some_and(|id| s.is_folder(id)))
    };
    let (key, label) = if is_tab {
        ("request-tab-context", "Request tab actions")
    } else {
        ("tree-context", "Tree actions")
    };
    let menu = ActionMenu::new(key, &entries, &s.context_menu, |s: &mut PostmanState| {
        &mut s.context_menu
    })
    .label(label)
    .min_width(196.0)
    .on_choose(run);
    menu.mount(p, "context-anchor", layer);
}
