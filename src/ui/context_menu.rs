//! Right-click context menu for sidebar tree items.

use anomaly_rune_ui::{ActionMenu, MenuEntry, MenuItem, Paint};
use rune::{El, Tx, el};
use rune_theme_opencode::icons;

use crate::state::PostmanState;

pub(crate) const RENAME: &str = "tree-rename";
pub(crate) const CLONE: &str = "tree-clone";
pub(crate) const NEW_REQUEST: &str = "tree-new-request";
pub(crate) const NEW_FOLDER: &str = "tree-new-folder";
pub(crate) const DELETE: &str = "tree-delete";
pub(crate) const RUN: &str = "tree-run";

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
    }
    items
}

pub(crate) fn run(s: &mut PostmanState, id: &str, tx: &mut Tx) {
    let target = s.context_target;
    s.close_context_menu();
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
            let parent = target
                .filter(|&id| s.is_folder(id))
                .or_else(|| s.selected_folder_id());
            s.new_request(parent);
        }
        NEW_FOLDER => {
            let parent = target
                .filter(|&id| s.is_folder(id))
                .or_else(|| s.selected_folder_id());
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
    let entries = entries_for(s.context_target.is_some_and(|id| s.is_folder(id)));
    let menu = ActionMenu::new(
        "tree-context",
        &entries,
        &s.context_menu,
        |s: &mut PostmanState| &mut s.context_menu,
    )
    .label("Tree actions")
    .min_width(196.0)
    .on_choose(run);
    menu.mount(p, "context-anchor", layer);
}
