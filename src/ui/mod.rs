//! Rune UI components for APICraft.

use anomaly_rune_ui::{Paint, Tone};
use rune::{Color, El, Icon, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use crate::state::{MethodChoice, PostmanState};

pub(crate) mod app_bar;
pub(crate) mod context_menu;
pub(crate) mod dialog;
pub(crate) mod pickers;
pub(crate) mod request;
pub(crate) mod request_extras;
pub(crate) mod response;
pub(crate) mod sidebar;

pub(crate) const SIDEBAR_WIDTH: f32 = 260.0;
pub(crate) const REQUEST_PANEL_H: f32 = 280.0;
pub(crate) const PRIMARY_KEY: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl"
};

pub(crate) fn status_tone(status: u16) -> Tone {
    match status {
        200..=299 => Tone::Success,
        300..=399 => Tone::Accent,
        400..=499 => Tone::Warning,
        _ => Tone::Danger,
    }
}

pub(crate) fn method_color(p: Paint, method: MethodChoice) -> Color {
    match method {
        MethodChoice::Get => p.tone(Tone::Success),
        MethodChoice::Post => p.k.c.text_accent,
        MethodChoice::Put => p.tone(Tone::Warning),
        MethodChoice::Delete => p.tone(Tone::Danger),
        MethodChoice::Head => p.tone(Tone::Accent),
        _ => p.muted(),
    }
}

pub(crate) fn hairline(p: Paint, key: &str) -> El {
    let ink = if p.dark() {
        Color::WHITE.alpha(0.06)
    } else {
        Color::BLACK.alpha(0.06)
    };
    el().key(key)
        .w_full()
        .h(p.hair.max(0.5))
        .fill(ink)
        .a11y_hidden()
}

/// A compact icon-only action with a tooltip and accessible name, replacing toolbar text buttons.
pub(crate) fn icon_btn(glyph: &'static Icon, help: &str, variant: IconButtonVariant) -> IconButton {
    IconButton::new(glyph)
        .control_size(ControlSize::Small)
        .variant(variant)
        .help(help)
}

/// Shared request-history empty state for the sidebar and the history dialog.
pub(crate) fn history_empty_state(p: Paint, grow: bool) -> El {
    let mut empty = col()
        .key("history-empty")
        .w_full()
        .items_center()
        .justify_center()
        .gap(8.0)
        .px(24.0)
        .py(32.0)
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
        );
    if grow {
        empty = empty.grow(1.0).min_h(0.0);
    }
    empty
}

/// Shared request-history list for the sidebar and the history dialog.
pub(crate) fn history_list(
    s: &PostmanState,
    p: Paint,
    show_replay_label: bool,
    fixed_height: Option<f32>,
) -> El {
    if s.history.is_empty() {
        return history_empty_state(p, fixed_height.is_none());
    }
    let query = s.history_search.text.trim().to_ascii_lowercase();
    let matching: Vec<&crate::state::draft::RequestHistoryEntry> = s
        .history
        .iter()
        .rev() // newest first
        .filter(|entry| {
            query.is_empty()
                || format!(
                    "{} {} {} {}",
                    entry.method, entry.url, entry.status_code, entry.status_reason
                )
                .to_ascii_lowercase()
                .contains(&query)
        })
        .collect();
    if matching.is_empty() {
        let empty = col()
            .key("history-no-match")
            .w_full()
            .items_center()
            .justify_center()
            .gap(8.0)
            .px(24.0)
            .py(32.0)
            .child(
                text("No matching history")
                    .key("history-no-match-text")
                    .font(p.row_title())
                    .color(p.muted()),
            )
            .child(
                text("Try a different method, status or URL filter.")
                    .key("history-no-match-desc")
                    .font(p.description())
                    .color(p.faint()),
            );
        return if let Some(height) = fixed_height {
            col()
                .key("history-no-match-wrap")
                .w_full()
                .h(height)
                .child(empty)
        } else {
            empty.grow(1.0).min_h(0.0)
        };
    }
    let entries: Vec<El> = matching
        .iter()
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
            let method_view = text(method.clone())
                .key("history-method")
                .font(p.meta())
                .color(method_color(
                    p,
                    MethodChoice::from_label(&method).unwrap_or_default(),
                ));
            let status_view = text(status)
                .key("history-status")
                .font(p.meta())
                .color(p.tone(tone));
            let main = if show_replay_label {
                row()
                    .key("history-row-main")
                    .w_full()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .center_y()
                    .child(method_view)
                    .child(
                        text(url)
                            .key("history-url")
                            .font(p.row_title())
                            .color(p.text())
                            .grow(1.0)
                            .shrink()
                            .truncate(),
                    )
                    .child(status_view)
                    .child(
                        text("Replay")
                            .key("history-replay-label")
                            .font(p.meta())
                            .color(p.tone(tone)),
                    )
            } else {
                row()
                    .key("history-row-main")
                    .w_full()
                    .grow(1.0)
                    .min_w(0.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .fill(Color::WHITE.alpha(0.0))
                    .radius(p.m.radii.sm)
                    .continuous_corners()
                    .child(
                        col()
                            .key("history-row-details")
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                row()
                                    .key("history-row-meta")
                                    .gap(8.0)
                                    .center_y()
                                    .child(method_view)
                                    .child(status_view),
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
            };
            let clickable = main.key(format!("history-row-main-{index}")).on_press(
                move |s: &mut PostmanState, tx: &mut Tx| {
                    s.replay_history_entry(id);
                    tx.instant();
                },
            );
            let delete = icon_btn(
                &rune_theme_opencode::icons::TRASH,
                "Delete history entry",
                rune_kit::IconButtonVariant::GhostDanger,
            )
            .on_press(move |s: &mut PostmanState, tx: &mut Tx| {
                s.delete_history_entry(id);
                tx.instant();
            })
            .build(p.k)
            .key(format!("history-delete-{index}"));
            row()
                .key(format!("history-row-{index}"))
                .w_full()
                .gap(6.0)
                .center_y()
                .child(clickable)
                .child(delete)
        })
        .collect();

    let list = col()
        .key("history-list")
        .w_full()
        .gap(2.0)
        .pb(6.0)
        .children(entries);
    let mut viewport = col()
        .key("history-viewport")
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list);
    if let Some(height) = fixed_height {
        viewport = viewport.h(height);
    } else {
        viewport = viewport.grow(1.0).min_h(0.0);
    }
    let mut area = rune_kit::scroll_bar(p.k, "history-area", "history-viewport", viewport).w_full();
    if fixed_height.is_none() {
        area = area.grow(1.0).min_h(0.0);
    }
    area
}
