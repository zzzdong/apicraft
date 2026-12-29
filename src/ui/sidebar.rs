//! Left sidebar: workspace selector, collection tree, history and environments.

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;

use anomaly_rune_ui::{Paint, SurfaceLevel, Tone, surface};
use rune::{
    Color, DragPayload, El, FileDialogOptions, PayloadHover, PayloadHoverPhase, PointerEvent,
    ScrollSpec, Tx, col, el, icon, row, text,
};
use rune_kit::{IconButtonVariant, TextInput};
use rune_theme_opencode::icons;

use crate::state::{Dialog, DragItem, DragTarget, PostmanState, SidebarTab, TreeNode};
use crate::ui::{hairline, icon_btn, method_color, pickers::workspace_picker};

pub(crate) fn tree_row_fill(p: Paint, selected: bool, active: bool, is_drag_target: bool) -> Color {
    if active {
        p.k.c.bg_accent.alpha(0.14)
    } else if selected {
        p.k.c.hover
    } else if is_drag_target {
        p.k.c.bg_accent.alpha(0.35)
    } else {
        Color::WHITE.alpha(0.0)
    }
}

fn collect_all_ids(node: &TreeNode, out: &mut HashSet<u64>) {
    out.insert(node.id());
    if let TreeNode::Folder { children, .. } = node {
        for child in children {
            collect_all_ids(child, out);
        }
    }
}

fn region_contains(haystack_lower: &str, query_lower: &str) -> bool {
    haystack_lower.contains(query_lower)
}

fn node_matches(node: &TreeNode, query_lower: &str) -> bool {
    match node {
        TreeNode::Folder { name, .. } => region_contains(&name.to_ascii_lowercase(), query_lower),
        TreeNode::Request { name, draft, .. } => {
            let mut haystack = format!(
                "{} {} {} {}",
                name,
                draft.method.label(),
                draft.url.text,
                draft.description.text
            );
            for tag in &draft.tags {
                haystack.push(' ');
                haystack.push_str(&tag.text);
            }
            region_contains(&haystack.to_ascii_lowercase(), query_lower)
        }
    }
}

fn filter_visible(nodes: &[TreeNode], query_lower: &str, out: &mut HashSet<u64>) -> bool {
    let mut any = false;
    for node in nodes {
        if node_matches(node, query_lower) {
            collect_all_ids(node, out);
            any = true;
            continue;
        }
        if let TreeNode::Folder { id, children, .. } = node
            && filter_visible(children, query_lower, out)
        {
            out.insert(*id);
            any = true;
        }
    }
    any
}

pub(crate) fn tree_rows(
    nodes: &[TreeNode],
    depth: usize,
    s: &PostmanState,
    p: Paint,
    visible: Option<&HashSet<u64>>,
) -> Vec<El> {
    let mut out = Vec::new();
    let searching = visible.is_some();
    for node in nodes {
        let id = node.id();
        if let Some(visible) = visible
            && !visible.contains(&id)
        {
            continue;
        }
        let selected = s.selected_node == Some(id);
        let indent = 10.0 + depth as f32 * 14.0;
        match node {
            TreeNode::Folder {
                name,
                expanded,
                children,
                ..
            } => {
                let is_drag_target = s.drag_target == Some(DragTarget::IntoFolder(id));
                let caret = icon(p.k.glyph.caret_right, 12.0)
                    .key("caret")
                    .color(p.k.c.icon_muted)
                    .rotate(if *expanded { FRAC_PI_2 } else { 0.0 })
                    .a11y_hidden();
                let folder = icon(&icons::FOLDER, 14.0)
                    .key("folder-icon")
                    .color(p.k.c.icon_muted)
                    .a11y_hidden();
                out.push(
                    row()
                        .key(format!("tree-node-{id}"))
                        .w_full()
                        .pl(indent)
                        .pr(10.0)
                        .py(6.0)
                        .gap(6.0)
                        .center_y()
                        .fill(tree_row_fill(p, selected, false, is_drag_target))
                        .child(caret)
                        .child(folder)
                        .child(
                            text(name.clone())
                                .key("name")
                                .font(p.row_title())
                                .color(if selected { p.text() } else { p.muted() })
                                .grow(1.0)
                                .shrink()
                                .truncate(),
                        )
                        .on_press(move |s: &mut PostmanState| {
                            s.selected_node = Some(id);
                            s.toggle_folder(id);
                        })
                        .on_secondary_press(move |s: &mut PostmanState, ev, tx| {
                            let entries = crate::ui::context_menu::entries_for(true);
                            s.open_context_menu(id, ev.x, ev.y, &entries);
                            tx.instant();
                        })
                        // Drag-and-drop: this folder can be dragged as a source.
                        .drag_payload(DragItem::Folder(id))
                        // Accept requests or other folders into this folder.
                        .accepts_payload(move |_s: &PostmanState, p: &DragPayload| {
                            if let Some(item) = p.downcast_ref::<DragItem>() {
                                match item {
                                    DragItem::Request(_) => true,
                                    DragItem::Folder(src_id) => *src_id != id,
                                }
                            } else {
                                false
                            }
                        })
                        // Hover feedback: highlight this folder as the drop target.
                        .on_payload_hover(
                            move |s: &mut PostmanState, hover: &PayloadHover, _tx: &mut Tx| {
                                match hover.phase() {
                                    PayloadHoverPhase::Enter | PayloadHoverPhase::Over => {
                                        s.set_drag_target(Some(DragTarget::IntoFolder(id)));
                                    }
                                    PayloadHoverPhase::Leave => {
                                        if s.drag_target == Some(DragTarget::IntoFolder(id)) {
                                            s.clear_drag_target();
                                        }
                                    }
                                }
                            },
                        )
                        // Drop: move the dragged request or folder into this folder.
                        .on_payload_drop(
                            move |s: &mut PostmanState,
                                  p: &DragPayload,
                                  _point: PointerEvent,
                                  tx: &mut Tx| {
                                if let Some(item) = p.downcast_ref::<DragItem>() {
                                    s.move_node(
                                        match item {
                                            DragItem::Request(src_id) => *src_id,
                                            DragItem::Folder(src_id) => *src_id,
                                        },
                                        DragTarget::IntoFolder(id),
                                    );
                                }
                                s.clear_drag_target();
                                tx.instant();
                            },
                        ),
                );
                if *expanded || searching {
                    out.extend(tree_rows(children, depth + 1, s, p, visible));
                }
            }
            TreeNode::Request { name, draft, .. } => {
                let active = s.active_request_id == id;
                let is_drag_target = s.drag_target == Some(DragTarget::Before(id));
                out.push(
                    row()
                        .key(format!("tree-node-{id}"))
                        .w_full()
                        .pl(indent)
                        .pr(10.0)
                        .py(6.0)
                        .gap(8.0)
                        .center_y()
                        .fill(tree_row_fill(p, selected, active, is_drag_target))
                        .child(
                            text(draft.method.label())
                                .key("method")
                                .font(p.meta())
                                .color(method_color(p, draft.method)),
                        )
                        .child(
                            text(name.clone())
                                .key("name")
                                .font(if active { p.strong() } else { p.row_title() })
                                .color(if active || selected {
                                    p.text()
                                } else {
                                    p.muted()
                                })
                                .grow(1.0)
                                .shrink()
                                .truncate(),
                        )
                        .on_press(move |s: &mut PostmanState| s.open_request(id))
                        .on_secondary_press(move |s: &mut PostmanState, ev, tx| {
                            let entries = crate::ui::context_menu::entries_for(false);
                            s.open_context_menu(id, ev.x, ev.y, &entries);
                            tx.instant();
                        })
                        // Drag-and-drop: this request can be dragged as a source.
                        .drag_payload(DragItem::Request(id))
                        // Accept folders or other requests before this request (same parent level).
                        .accepts_payload(move |_s: &PostmanState, p: &DragPayload| {
                            if let Some(item) = p.downcast_ref::<DragItem>() {
                                match item {
                                    DragItem::Request(src_id) => *src_id != id,
                                    DragItem::Folder(_) => true,
                                }
                            } else {
                                false
                            }
                        })
                        // Hover feedback: highlight the slot just before this request.
                        .on_payload_hover(
                            move |s: &mut PostmanState, hover: &PayloadHover, _tx: &mut Tx| {
                                match hover.phase() {
                                    PayloadHoverPhase::Enter | PayloadHoverPhase::Over => {
                                        s.set_drag_target(Some(DragTarget::Before(id)));
                                    }
                                    PayloadHoverPhase::Leave => {
                                        if s.drag_target == Some(DragTarget::Before(id)) {
                                            s.clear_drag_target();
                                        }
                                    }
                                }
                            },
                        )
                        // Drop: move the dragged item to just before this request.
                        .on_payload_drop(
                            move |s: &mut PostmanState,
                                  p: &DragPayload,
                                  _point: PointerEvent,
                                  tx: &mut Tx| {
                                if let Some(item) = p.downcast_ref::<DragItem>() {
                                    s.move_node(
                                        match item {
                                            DragItem::Request(src_id) => *src_id,
                                            DragItem::Folder(src_id) => *src_id,
                                        },
                                        DragTarget::Before(id),
                                    );
                                }
                                s.clear_drag_target();
                                tx.instant();
                            },
                        ),
                );
            }
        }
    }
    out
}

/// Maps an optional file dialog result through a fallible operation.
fn map_file_result<T, E: std::fmt::Display>(
    result: Result<Option<std::path::PathBuf>, E>,
    f: impl FnOnce(std::path::PathBuf) -> Result<T, String>,
) -> Result<Option<T>, String> {
    match result.map_err(|err| err.to_string())? {
        Some(path) => f(path).map(Some),
        None => Ok(None),
    }
}

/// Presents the outcome of a file dialog as a message modal.
fn show_file_result(
    s: &mut PostmanState,
    result: Result<Option<(String, String)>, String>,
    tx: &mut Tx,
) {
    match result {
        Ok(Some((title, body))) => s.dialog = Some(Dialog::Message { title, body }),
        Ok(None) => {}
        Err(err) => {
            s.dialog = Some(Dialog::Message {
                title: "File operation failed".to_owned(),
                body: err,
            });
        }
    }
    tx.instant();
}

fn import_workspace(_s: &mut PostmanState, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Import workspace".to_owned(),
        ..FileDialogOptions::default()
    }
    .filter("APICraft workspace", &["json"]);
    tx.open_file(options, |s: &mut PostmanState, result, tx| {
        let outcome = map_file_result(result, |path| {
            std::fs::read_to_string(&path)
                .map_err(|err| err.to_string())
                .and_then(|text| s.import_workspace_json(&text))
                .map(|name| {
                    (
                        "Workspace imported".to_owned(),
                        format!("Imported '{name}'."),
                    )
                })
        });
        show_file_result(s, outcome, tx);
    });
}

fn export_workspace(s: &mut PostmanState, tx: &mut Tx) {
    let json = match s.export_workspace_json() {
        Ok(json) => json,
        Err(err) => {
            s.dialog = Some(Dialog::Message {
                title: "Export failed".to_owned(),
                body: err,
            });
            tx.instant();
            return;
        }
    };
    let name = s.active_workspace().name.clone();
    let file_name = format!(
        "{}.json",
        name.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            })
            .collect::<String>()
    );
    let options = FileDialogOptions {
        title: "Export workspace".to_owned(),
        file_name: Some(file_name),
        ..FileDialogOptions::default()
    }
    .filter("APICraft workspace", &["json"])
    .confirm_label("Export");
    tx.save_file(options, move |s: &mut PostmanState, result, tx| {
        let outcome = map_file_result(result, |path| {
            std::fs::write(&path, &json)
                .map(|()| {
                    (
                        "Workspace exported".to_owned(),
                        format!("Saved to {}", path.display()),
                    )
                })
                .map_err(|err| err.to_string())
        });
        show_file_result(s, outcome, tx);
    });
}

fn export_postman_collection(s: &mut PostmanState, tx: &mut Tx) {
    let json = match crate::postman::export_workspace_collection(s.active_workspace()) {
        Ok(json) => json,
        Err(err) => {
            s.dialog = Some(Dialog::Message {
                title: "Export failed".to_owned(),
                body: err,
            });
            tx.instant();
            return;
        }
    };
    let name = s.active_workspace().name.clone();
    let file_name = format!(
        "{}.postman_collection.json",
        name.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            })
            .collect::<String>()
    );
    let options = FileDialogOptions {
        title: "Export as Postman Collection".to_owned(),
        file_name: Some(file_name),
        ..FileDialogOptions::default()
    }
    .filter("Postman Collection", &["json"])
    .confirm_label("Export");
    tx.save_file(options, move |s: &mut PostmanState, result, tx| {
        let outcome = map_file_result(result, |path| {
            std::fs::write(&path, &json)
                .map(|()| {
                    (
                        "Postman collection exported".to_owned(),
                        format!("Saved to {}", path.display()),
                    )
                })
                .map_err(|err| err.to_string())
        });
        show_file_result(s, outcome, tx);
    });
}

/// Collection tree actions: new request / folder / rename / delete.
fn tree_actions(s: &PostmanState, p: Paint) -> El {
    row()
        .key("tree-actions")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            icon_btn(&icons::PLUS, "New request", IconButtonVariant::Ghost)
                .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                    let parent = s.selected_folder_id();
                    s.new_request(parent);
                    tx.instant();
                })
                .build(p.k)
                .key("new-request"),
        )
        .child(
            icon_btn(
                &icons::FOLDER_ADD_LEFT,
                "New folder",
                IconButtonVariant::Ghost,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                let parent = s.selected_folder_id();
                s.new_folder(parent);
                tx.instant();
            })
            .build(p.k)
            .key("new-folder"),
        )
        .child(
            icon_btn(
                &icons::OPEN_FILE,
                "Import cURL, Postman or OpenAPI",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                s.open_import_dialog();
                tx.instant();
            })
            .build(p.k)
            .key("open-import"),
        )
        .child(
            icon_btn(
                &icons::SETTINGS_GEAR,
                "Collection settings (variables, scripts, auth)",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                s.open_collection_settings();
                tx.instant();
            })
            .build(p.k)
            .key("collection-settings"),
        )
        .child(el().key("tree-actions-spacer").grow(1.0))
        .child(
            icon_btn(
                &icons::PENCIL_LINE,
                "Rename selected request or folder",
                IconButtonVariant::GhostMuted,
            )
            .disabled(s.selected_node.is_none())
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                if let Some(id) = s.selected_node {
                    s.open_rename_node_dialog(id);
                    tx.instant();
                }
            })
            .build(p.k)
            .key("rename-node"),
        )
        .child(
            icon_btn(
                &icons::TRASH,
                "Delete selected request or folder",
                IconButtonVariant::GhostDanger,
            )
            .disabled(s.selected_node.is_none())
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                if let Some(id) = s.selected_node {
                    s.delete_node(id);
                    tx.instant();
                }
            })
            .build(p.k)
            .key("delete-node"),
        )
}

/// Workspace import/export actions.
fn workspace_io(p: Paint) -> El {
    row()
        .key("workspace-io")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text("Workspace file")
                .key("workspace-io-label")
                .font(p.meta())
                .color(p.faint())
                .grow(1.0),
        )
        .child(
            icon_btn(
                &icons::OPEN_FILE,
                "Import workspace from JSON",
                IconButtonVariant::GhostMuted,
            )
            .on_press(import_workspace)
            .build(p.k)
            .key("import-workspace"),
        )
        .child(
            icon_btn(
                &icons::DOWNLOAD,
                "Export workspace to JSON",
                IconButtonVariant::GhostMuted,
            )
            .on_press(export_workspace)
            .build(p.k)
            .key("export-workspace"),
        )
        .child(
            icon_btn(
                &icons::CLOUD_UPLOAD,
                "Export workspace as Postman Collection",
                IconButtonVariant::GhostMuted,
            )
            .on_press(export_postman_collection)
            .build(p.k)
            .key("export-postman"),
        )
}

/// History tab actions.
fn history_actions(p: Paint) -> El {
    row().key("history-actions").gap(6.0).center_y().child(
        icon_btn(
            &icons::TRASH,
            "Clear history",
            IconButtonVariant::GhostDanger,
        )
        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
            s.history.clear();
            tx.instant();
        })
        .build(p.k)
        .key("clear-history"),
    )
}

/// History list panel for sidebar tab.
fn history_panel(s: &PostmanState, p: Paint) -> El {
    let header = row()
        .key("history-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text("Request History")
                .key("history-title")
                .font(p.row_title())
                .color(p.text())
                .grow(1.0),
        )
        .child(history_actions(p));

    let search = TextInput::new(&s.history_search)
        .placeholder("Filter history…")
        .label("Filter history")
        .width(None)
        .on_edit(|s: &mut PostmanState| &mut s.history_search)
        .build(p.k)
        .key("history-search");
    let body = col()
        .key("history-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .px(12.0)
        .py(10.0)
        .child(header)
        .child(search)
        .child(crate::ui::history_list(s, p, false, None));

    surface::apply(body, p, SurfaceLevel::Card, p.m.radii.lg)
}

/// Environment tab panel with actions.
fn environment_panel(s: &PostmanState, p: Paint) -> El {
    let none_active = s.active_environment_id.is_none();
    let mut env_rows: Vec<El> = vec![
        row()
            .key("env-row-none")
            .w_full()
            .px(14.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .fill(if none_active {
                p.k.c.bg_accent.alpha(0.14)
            } else {
                Color::WHITE.alpha(0.0)
            })
            .child(
                text("No environment")
                    .key("name")
                    .font(if none_active {
                        p.strong()
                    } else {
                        p.row_title()
                    })
                    .color(if none_active { p.text() } else { p.muted() })
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .on_press(|s: &mut PostmanState| s.select_environment(None)),
    ];
    env_rows.extend(
        s.active_workspace()
            .environments
            .iter()
            .map(|env| {
                let id = env.id;
                let active = s.active_environment_id == Some(id);
                let label = row()
                    .key(format!("env-select-{id}"))
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .center_y()
                    .child(
                        text(env.name.clone())
                            .key("name")
                            .font(if active { p.strong() } else { p.row_title() })
                            .color(if active { p.text() } else { p.muted() })
                            .grow(1.0)
                            .shrink()
                            .truncate(),
                    )
                    .children(active.then(|| {
                        text("active")
                            .key("env-active")
                            .font(p.meta())
                            .color(p.tone(Tone::Success))
                    }))
                    .on_press(move |s: &mut PostmanState| s.select_environment(Some(id)));
                let edit = icon_btn(
                    &icons::PENCIL_LINE,
                    "Edit environment",
                    IconButtonVariant::GhostMuted,
                )
                .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                    s.open_environment_dialog(Some(id));
                    tx.instant();
                })
                .build(p.k)
                .key(format!("env-edit-{id}"));
                let delete = icon_btn(
                    &icons::TRASH,
                    "Delete environment",
                    IconButtonVariant::GhostDanger,
                )
                .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                    s.delete_environment(id);
                    tx.instant();
                })
                .build(p.k)
                .key(format!("env-delete-{id}"));
                row()
                    .key(format!("env-row-{id}"))
                    .w_full()
                    .px(14.0)
                    .py(6.0)
                    .gap(4.0)
                    .center_y()
                    .fill(if active {
                        p.k.c.bg_accent.alpha(0.14)
                    } else {
                        Color::WHITE.alpha(0.0)
                    })
                    .child(label)
                    .child(edit)
                    .child(delete)
            })
            .collect::<Vec<_>>(),
    );

    let env_header_actions = row()
        .key("env-header-actions")
        .gap(2.0)
        .center_y()
        .child(
            icon_btn(
                &icons::SETTINGS_GEAR,
                "Edit global variables",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                s.open_variables_dialog(crate::state::VariableDialogTarget::Globals);
                tx.instant();
            })
            .build(p.k)
            .key("edit-globals"),
        )
        .child(
            icon_btn(
                &icons::OPEN_FILE,
                "Import environment from JSON",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|_s: &mut PostmanState, tx: &mut Tx| {
                let options = FileDialogOptions {
                    title: "Import environment".to_owned(),
                    ..FileDialogOptions::default()
                }
                .filter("Postman environment", &["json"]);
                tx.open_file(options, |s: &mut PostmanState, result, tx| {
                    let outcome = map_file_result(result, |path| {
                        let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                        let name = s.import_environment_json(&text)?;
                        Ok((
                            "Environment imported".to_owned(),
                            format!("Imported '{name}'."),
                        ))
                    });
                    show_file_result(s, outcome, tx);
                });
            })
            .build(p.k)
            .key("import-environment"),
        )
        .child(
            icon_btn(
                &icons::OPEN_FILE,
                "Import globals from JSON",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|_s: &mut PostmanState, tx: &mut Tx| {
                let options = FileDialogOptions {
                    title: "Import globals".to_owned(),
                    ..FileDialogOptions::default()
                }
                .filter("Globals", &["json"]);
                tx.open_file(options, |s: &mut PostmanState, result, tx| {
                    let outcome = map_file_result(result, |path| {
                        let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                        let name = s.import_globals_json(&text)?;
                        Ok(("Globals imported".to_owned(), format!("Imported '{name}'.")))
                    });
                    show_file_result(s, outcome, tx);
                });
            })
            .build(p.k)
            .key("import-globals"),
        )
        .child(
            icon_btn(
                &icons::DOWNLOAD,
                "Export active environment",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                match s.export_active_environment_json() {
                    Ok(json) => {
                        let name = s
                            .active_environment()
                            .map(|env| env.name.clone())
                            .unwrap_or_else(|| "environment".to_owned());
                        let options = FileDialogOptions {
                            title: "Export environment".to_owned(),
                            file_name: Some(format!("{name}.postman_environment.json")),
                            ..FileDialogOptions::default()
                        }
                        .filter("Postman environment", &["json"])
                        .confirm_label("Export");
                        tx.save_file(options, move |s: &mut PostmanState, result, tx| {
                            let outcome = map_file_result(result, |path| {
                                std::fs::write(&path, &json)
                                    .map(|()| {
                                        (
                                            "Environment exported".to_owned(),
                                            format!("Saved to {}", path.display()),
                                        )
                                    })
                                    .map_err(|err| err.to_string())
                            });
                            show_file_result(s, outcome, tx);
                        });
                    }
                    Err(error) => {
                        s.dialog = Some(Dialog::Message {
                            title: "Export failed".to_owned(),
                            body: error,
                        });
                        tx.instant();
                    }
                }
            })
            .build(p.k)
            .key("export-environment"),
        )
        .child(
            icon_btn(
                &icons::DOWNLOAD,
                "Export globals",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                let json = s.export_globals_json();
                let options = FileDialogOptions {
                    title: "Export globals".to_owned(),
                    file_name: Some("globals.json".to_owned()),
                    ..FileDialogOptions::default()
                }
                .filter("Globals", &["json"])
                .confirm_label("Export");
                tx.save_file(options, move |s: &mut PostmanState, result, tx| {
                    let outcome = map_file_result(result, |path| {
                        std::fs::write(&path, &json)
                            .map(|()| {
                                (
                                    "Globals exported".to_owned(),
                                    format!("Saved to {}", path.display()),
                                )
                            })
                            .map_err(|err| err.to_string())
                    });
                    show_file_result(s, outcome, tx);
                });
            })
            .build(p.k)
            .key("export-globals"),
        )
        .child(
            icon_btn(
                &icons::PLUS,
                "New environment",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState| s.open_environment_dialog(None))
            .build(p.k)
            .key("new-environment"),
        );

    let env_list = col()
        .key("env-list")
        .w_full()
        .gap(2.0)
        .py(8.0)
        .children(env_rows);
    let viewport = col()
        .key("env-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(env_list);
    let env_area = rune_kit::scroll_bar(p.k, "env-area", "env-viewport", viewport)
        .w_full()
        .grow(1.0)
        .min_h(0.0);

    let panel = col()
        .key("environments-panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(0.0)
        .child(
            col()
                .key("env-header-container")
                .w_full()
                .gap(6.0)
                .pt(8.0)
                .child(
                    row()
                        .key("env-header")
                        .w_full()
                        .px(14.0)
                        .pb(2.0)
                        .center_y()
                        .justify_between()
                        .child(
                            text("Environments")
                                .key("env-label")
                                .font(p.meta())
                                .color(p.muted()),
                        )
                        .child(env_header_actions),
                )
                .child(hairline(p, "sidebar-env-divider")),
        )
        .child(env_area);

    surface::apply(panel, p, SurfaceLevel::Card, p.m.radii.lg)
}

pub(crate) fn sidebar(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let workspace_row = row()
        .key("workspace-row")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            col()
                .key("workspace-picker-wrap")
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .child(workspace_picker(s, p, layer)),
        )
        .child(
            icon_btn(&icons::PLUS, "New workspace", IconButtonVariant::GhostMuted)
                .on_press(|s: &mut PostmanState| s.open_workspace_dialog(None))
                .build(p.k)
                .key("new-workspace"),
        )
        .child(
            icon_btn(
                &icons::PENCIL_LINE,
                "Rename workspace",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState| {
                let id = s.active_workspace_id;
                s.open_workspace_dialog(Some(id));
            })
            .build(p.k)
            .key("rename-workspace"),
        )
        .child(
            icon_btn(
                &icons::TRASH,
                "Delete workspace",
                IconButtonVariant::GhostDanger,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                let id = s.active_workspace_id;
                s.delete_workspace(id);
                tx.instant();
            })
            .build(p.k)
            .key("delete-workspace"),
        );

    let top = col()
        .key("sidebar-top")
        .w_full()
        .gap(6.0)
        .px(12.0)
        .pt(12.0)
        .child(
            text("Workspace")
                .key("sidebar-workspace-label")
                .font(p.meta())
                .color(p.muted()),
        )
        .child(workspace_row)
        .child(workspace_io(p))
        .child(hairline(p, "sidebar-top-divider"));

    // Sidebar tab selector: Collection / History / Environment (underline tabs, matching the request editor).
    let tab_buttons: Vec<El> = SidebarTab::ALL
        .iter()
        .map(|tab| {
            let active = s.sidebar_tab == *tab;
            let item = col()
                .key(format!("sidebar-tab-{}", tab.key()))
                .px(6.0)
                .pt(6.0)
                .pb(7.0)
                .gap(0.0)
                .radius(p.m.radii.sm)
                .continuous_corners()
                .child(
                    text(tab.label())
                        .key(format!("sidebar-tab-label-{}", tab.key()))
                        .font(if active { p.strong() } else { p.row_title() })
                        .color(if active { p.text() } else { p.muted() }),
                )
                .child(
                    el().key(format!("sidebar-tab-underline-{}", tab.key()))
                        .mt(5.0)
                        .w_full()
                        .h(2.0)
                        .radius(1.0)
                        .fill(if active {
                            p.k.c.text_accent
                        } else {
                            Color::WHITE.alpha(0.0)
                        })
                        .a11y_hidden(),
                );
            p.k.interactive(item)
                .role("tab")
                .label(tab.label())
                .checked(active)
                .focusable(true)
                .focus_ring(2.0, 2.0, p.k.c.border_focus)
                .on_press(move |s: &mut PostmanState| {
                    s.sidebar_tab = *tab;
                })
        })
        .collect();

    let tab_row = col()
        .key("sidebar-tab-row")
        .w_full()
        .gap(0.0)
        .child(
            row()
                .key("sidebar-tab-items")
                .w_full()
                .gap(2.0)
                .px(12.0)
                .children(tab_buttons),
        )
        .child(hairline(p, "sidebar-tabs-divider"));

    // Content area based on active tab.
    let content = match s.sidebar_tab {
        SidebarTab::Collection => {
            let query = s.collection_search.text.trim().to_ascii_lowercase();
            let visible = if query.is_empty() {
                None
            } else {
                let mut set = HashSet::new();
                filter_visible(&s.active_workspace().tree, &query, &mut set);
                Some(set)
            };
            let search = TextInput::new(&s.collection_search)
                .placeholder("Filter requests…")
                .label("Filter requests")
                .width(None)
                .on_edit(|s: &mut PostmanState| &mut s.collection_search)
                .build(p.k)
                .key("tree-search");
            let rows = tree_rows(&s.active_workspace().tree, 0, s, p, visible.as_ref());
            let tree_children: Vec<El> = if rows.is_empty() && visible.is_some() {
                vec![
                    text("No matching requests")
                        .key("tree-search-empty")
                        .font(p.description())
                        .color(p.muted()),
                ]
            } else {
                rows
            };
            col()
                .key("collection-content")
                .w_full()
                .grow(1.0)
                .gap(6.0)
                .px(12.0)
                .py(8.0)
                .child(search)
                .child(tree_actions(s, p))
                .child(hairline(p, "collection-actions-divider"))
                .child(
                    col()
                        .key("sidebar-tree")
                        .w_full()
                        .grow(1.0)
                        .shrink()
                        .min_h(0.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(
                            col()
                                .key("tree-items")
                                .w_full()
                                .gap(1.0)
                                .py(8.0)
                                // Accept drops onto the empty tree area to move items to root level.
                                .accepts_payload(move |_s: &PostmanState, p: &DragPayload| {
                                    p.is::<DragItem>()
                                })
                                // Hover feedback: highlight the root level as the drop target.
                                .on_payload_hover(
                                    move |s: &mut PostmanState,
                                          hover: &PayloadHover,
                                          _tx: &mut Tx| {
                                        match hover.phase() {
                                            PayloadHoverPhase::Enter | PayloadHoverPhase::Over => {
                                                s.set_drag_target(Some(DragTarget::Root));
                                            }
                                            PayloadHoverPhase::Leave => {
                                                if s.drag_target == Some(DragTarget::Root) {
                                                    s.clear_drag_target();
                                                }
                                            }
                                        }
                                    },
                                )
                                // Drop on the empty tree area: move the item to the root level.
                                .on_payload_drop(
                                    move |s: &mut PostmanState,
                                          p: &DragPayload,
                                          _point: PointerEvent,
                                          tx: &mut Tx| {
                                        if let Some(item) = p.downcast_ref::<DragItem>() {
                                            s.move_node(
                                                match item {
                                                    DragItem::Request(src_id) => *src_id,
                                                    DragItem::Folder(src_id) => *src_id,
                                                },
                                                DragTarget::Root,
                                            );
                                        }
                                        s.clear_drag_target();
                                        tx.instant();
                                    },
                                )
                                .children(tree_children),
                        ),
                )
        }
        SidebarTab::History => history_panel(s, p),
        SidebarTab::Environment => environment_panel(s, p),
    };

    col()
        .key("sidebar")
        .w(crate::ui::SIDEBAR_WIDTH)
        .shrink()
        .h_full()
        .min_h(0.0)
        .gap(0.0)
        .fill(p.k.c.bg_base)
        .child(top)
        .child(tab_row)
        .child(
            col()
                .key("sidebar-content")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(content),
        )
}
