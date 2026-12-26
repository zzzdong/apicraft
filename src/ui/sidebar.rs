//! Left sidebar: workspace selector, collection tree, history and environments.

use std::f32::consts::FRAC_PI_2;

use anomaly_rune_ui::{surface, Paint, SurfaceLevel, Tone};
use rune::{
    Color, DragPayload, El, FileDialogOptions, PointerEvent, PayloadHover, PayloadHoverPhase,
    ScrollSpec, Tx, col, el, icon, row, text,
};
use rune_kit::IconButtonVariant;
use rune_theme_opencode::icons;

use crate::state::{Dialog, DragItem, DragTarget, MethodChoice, PostmanState, SidebarTab, TreeNode};
use crate::ui::{hairline, icon_btn, method_color, pickers::workspace_picker, status_tone};
use crate::openapi;
use crate::postman;

pub(crate) fn tree_row_fill(
    p: Paint,
    selected: bool,
    active: bool,
    is_drag_target: bool,
) -> Color {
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

pub(crate) fn tree_rows(nodes: &[TreeNode], depth: usize, s: &PostmanState, p: Paint) -> Vec<El> {
    let mut out = Vec::new();
    for node in nodes {
        let id = node.id();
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
                            let entries = crate::ui::context_menu::entries();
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
                        .on_payload_hover(move |s: &mut PostmanState, hover: &PayloadHover, _tx: &mut Tx| {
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
                        })
                        // Drop: move the dragged request or folder into this folder.
                        .on_payload_drop(
                            move |s: &mut PostmanState, p: &DragPayload, _point: PointerEvent, tx: &mut Tx| {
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
                if *expanded {
                    out.extend(tree_rows(children, depth + 1, s, p));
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
                            let entries = crate::ui::context_menu::entries();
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
                        .on_payload_hover(move |s: &mut PostmanState, hover: &PayloadHover, _tx: &mut Tx| {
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
                        })
                        // Drop: move the dragged item to just before this request.
                        .on_payload_drop(
                            move |s: &mut PostmanState, p: &DragPayload, _point: PointerEvent, tx: &mut Tx| {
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

fn import_workspace(_s: &mut PostmanState, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Import workspace".to_owned(),
        ..FileDialogOptions::default()
    }
    .filter("APICraft workspace", &["json"]);
    tx.open_file(options, |s: &mut PostmanState, result, tx| {
        let message = match result {
            Ok(Some(path)) => match std::fs::read_to_string(&path) {
                Ok(text) => match s.import_workspace_json(&text) {
                    Ok(name) => Some((
                        "Workspace imported".to_owned(),
                        format!("Imported '{name}'."),
                    )),
                    Err(err) => Some(("Import failed".to_owned(), err)),
                },
                Err(err) => Some(("Import failed".to_owned(), err.to_string())),
            },
            Ok(None) => None,
            Err(err) => Some(("Import failed".to_owned(), err.to_string())),
        };
        if let Some((title, body)) = message {
            s.dialog = Some(Dialog::Message { title, body });
        }
        tx.instant();
    });
}

fn import_openapi(_s: &mut PostmanState, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Import OpenAPI / Swagger".to_owned(),
        ..FileDialogOptions::default()
    }
    .filter("OpenAPI / Swagger", &["json", "yaml", "yml"]);
    tx.open_file(options, move |s: &mut PostmanState, result, tx| {
        let message = match result {
            Ok(Some(path)) => match openapi::import_openapi_file(s, &path) {
                Ok(folder_id) => {
                    let folder = s
                        .active_workspace()
                        .tree
                        .iter()
                        .find(|node| node.id() == folder_id)
                        .map(|node| node.name().to_owned())
                        .unwrap_or_else(|| "Imported from OpenAPI".to_owned());
                    Some((
                        "OpenAPI imported".to_owned(),
                        format!("Imported into folder '{folder}'."),
                    ))
                }
                Err(err) => Some(("Import failed".to_owned(), err)),
            },
            Ok(None) => None,
            Err(err) => Some(("Import failed".to_owned(), err.to_string())),
        };
        if let Some((title, body)) = message {
            s.dialog = Some(Dialog::Message { title, body });
        }
        tx.instant();
    });
}

fn import_postman(_s: &mut PostmanState, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Import Postman Collection".to_owned(),
        ..FileDialogOptions::default()
    }
    .filter("Postman Collection", &["json"]);
    tx.open_file(options, move |s: &mut PostmanState, result, tx| {
        let message = match result {
            Ok(Some(path)) => match postman::import_postman_file(s, &path) {
                Ok((folder_id, name)) => {
                    let folder = s
                        .active_workspace()
                        .tree
                        .iter()
                        .find(|node| node.id() == folder_id)
                        .map(|node| node.name().to_owned())
                        .unwrap_or_else(|| name.clone());
                    Some((
                        "Postman collection imported".to_owned(),
                        format!("Imported into folder '{folder}'."),
                    ))
                }
                Err(err) => Some(("Import failed".to_owned(), err)),
            },
            Ok(None) => None,
            Err(err) => Some(("Import failed".to_owned(), err.to_string())),
        };
        if let Some((title, body)) = message {
            s.dialog = Some(Dialog::Message { title, body });
        }
        tx.instant();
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
        let message = match result {
            Ok(Some(path)) => match std::fs::write(&path, &json) {
                Ok(()) => Some((
                    "Workspace exported".to_owned(),
                    format!("Saved to {}", path.display()),
                )),
                Err(err) => Some(("Export failed".to_owned(), err.to_string())),
            },
            Ok(None) => None,
            Err(err) => Some(("Export failed".to_owned(), err.to_string())),
        };
        if let Some((title, body)) = message {
            s.dialog = Some(Dialog::Message { title, body });
        }
        tx.instant();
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
                "Import OpenAPI / Swagger",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                import_openapi(s, tx);
            })
            .build(p.k)
            .key("import-openapi"),
        )
        .child(
            icon_btn(
                &icons::OPEN_FILE,
                "Import Postman Collection",
                IconButtonVariant::GhostMuted,
            )
            .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                import_postman(s, tx);
            })
            .build(p.k)
            .key("import-postman"),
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
}

/// History tab actions.
fn history_actions(p: Paint) -> El {
    row()
        .key("history-actions")
        .gap(6.0)
        .center_y()
        .child(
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

    let content: El = if s.history.is_empty() {
        col()
            .key("history-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .justify_center()
            .gap(8.0)
            .px(24.0)
            .child(
                text("No request history yet")
                    .key("history-empty-text")
                    .font(p.row_title())
                    .color(p.muted()),
            )
            .child(
                text("Send requests to see them here.")
                    .key("history-empty-desc")
                    .font(p.description())
                    .color(p.faint()),
            )
    } else {
        let entries: Vec<El> = s
            .history
            .iter()
            .rev() // newest first
            .enumerate()
            .map(|(index, entry)| {
                let tone = status_tone(entry.status_code);
                let id = entry.id;
                let url = entry.url.clone();
                let method = entry.method.clone();
                let status = if entry.status_code == 0 {
                    "Failed".to_owned()
                } else {
                    format!("{} {}", entry.status_code, entry.status_reason)
                };
                row()
                    .key(format!("history-row-{index}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .fill(Color::WHITE.alpha(0.0))
                    .radius(p.m.radii.sm)
                    .continuous_corners()
                    .child(
                        col()
                            .key("history-row-main")
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                row()
                                    .key("history-row-meta")
                                    .gap(8.0)
                                    .center_y()
                                    .child(
                                        text(method.clone())
                                            .key("history-method")
                                            .font(p.meta())
                                            .color(method_color(
                                                p,
                                                MethodChoice::from_label(&method)
                                                    .unwrap_or_default(),
                                            )),
                                    )
                                    .child(
                                        text(status)
                                            .key("history-status")
                                            .font(p.meta())
                                            .color(p.tone(tone)),
                                    ),
                            )
                            .child(
                                text(url)
                                    .key("history-url")
                                    .font(p.row_title())
                                    .color(p.text())
                                    .w_full()
                                    .truncate(),
                            ),
                    )
                    .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                        s.replay_history_entry(id);
                        tx.instant();
                    })
            })
            .collect();

        let list = col()
            .key("history-list")
            .w_full()
            .gap(2.0)
            .pb(6.0)
            .children(entries);
        let viewport = col()
            .key("history-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list);
        rune_kit::scroll_bar(p.k, "history-area", "history-viewport", viewport)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
    };

    let body = col()
        .key("history-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .px(12.0)
        .py(10.0)
        .child(header)
        .child(content);

    surface::apply(body, p, SurfaceLevel::Card, p.m.radii.lg)
}

/// Environment tab panel with actions.
fn environment_panel(s: &PostmanState, p: Paint) -> El {
    let env_rows: Vec<El> = s
        .active_workspace()
        .environments
        .iter()
        .map(|env| {
            let id = env.id;
            let active = s.active_environment_id == Some(id);
            row()
                .key(format!("env-row-{id}"))
                .w_full()
                .px(14.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .fill(if active {
                    p.k.c.bg_accent.alpha(0.14)
                } else {
                    Color::WHITE.alpha(0.0)
                })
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
                .on_press(move |s: &mut PostmanState| s.select_environment(Some(id)))
        })
        .collect();

    let env_header_actions = row()
        .key("env-header-actions")
        .gap(6.0)
        .center_y()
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

    // Sidebar tab selector: Collection / History / Environment.
    let tab_buttons: Vec<El> = SidebarTab::ALL
        .iter()
        .map(|tab| {
            let active = s.sidebar_tab == *tab;
            let ink = if active { p.text() } else { p.muted() };
            el().key(format!("sidebar-tab-{}", tab.key()))
                .h(32.0)
                .px(6.0)
                .gap(6.0)
                .center_y()
                .radius(p.m.radii.sm)
                .continuous_corners()
                .fill(if active {
                    p.k.c.bg_accent.alpha(0.14)
                } else {
                    Color::WHITE.alpha(0.0)
                })
                .child(
                    text(tab.label())
                        .key(format!("sidebar-tab-label-{}", tab.key()))
                        .font(if active { p.strong() } else { p.row_title() })
                        .color(ink),
                )
                .on_press(move |s: &mut PostmanState| {
                    s.sidebar_tab = *tab;
                })
        })
        .collect();

    let tab_row = row()
        .key("sidebar-tab-row")
        .w_full()
        .gap(4.0)
        .px(12.0)
        .child(
            el().key("sidebar-tab-items")
                .w_full()
                .gap(4.0)
                .children(tab_buttons),
        );

    // Content area based on active tab.
    let content = match s.sidebar_tab {
        SidebarTab::Collection => col()
            .key("collection-content")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .px(12.0)
            .py(8.0)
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
                            .on_payload_hover(move |s: &mut PostmanState, hover: &PayloadHover, _tx: &mut Tx| {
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
                            })
                            // Drop on the empty tree area: move the item to the root level.
                            .on_payload_drop(move |s: &mut PostmanState, p: &DragPayload, _point: PointerEvent, tx: &mut Tx| {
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
                            })
                            .children(tree_rows(&s.active_workspace().tree, 0, s, p)),
                    ),
            ),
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
