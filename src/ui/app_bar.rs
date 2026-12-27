//! Top application bar and environment selector.

use anomaly_rune_ui::{Paint, Picker, PickerStyle};
use rune::{El, Tx, col, el, icon, row, text};
use rune_kit::IconButtonVariant;
use rune_theme_opencode::icons;

use crate::codegen::{CodeGenTarget, generate_code};
use crate::state::{Dialog, PostmanState};
use crate::ui::{hairline, icon_btn, pickers::environment_picker};

pub(crate) fn app_bar(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    col()
        .key("apicraft-appbar")
        .w_full()
        .shrink()
        .child(
            row()
                .key("appbar-row")
                .w_full()
                .h(44.0)
                .px(16.0)
                .gap(10.0)
                .center_y()
                .fill(p.k.c.bg_base)
                .child(
                    icon_btn(
                        &icons::LAYOUT_LEFT_PARTIAL,
                        "Toggle sidebar",
                        IconButtonVariant::GhostMuted,
                    )
                    .pressed(s.sidebar_open)
                    .on_press(|s: &mut PostmanState| s.sidebar_open = !s.sidebar_open)
                    .build(p.k)
                    .key("toggle-sidebar"),
                )
                .child(
                    icon(&icons::GLOBE, 16.0)
                        .key("app-mark")
                        .color(p.k.c.text_accent)
                        .a11y_hidden(),
                )
                .child(
                    text("APICraft")
                        .key("app-title")
                        .font(p.strong())
                        .color(p.text()),
                )
                .child(el().key("appbar-spacer").grow(1.0))
                .child(
                    Picker::new(
                        "codegen-target-picker",
                        &CodeGenTarget::options(),
                        Some(s.codegen_target.id()),
                        &s.codegen_picker,
                        |s: &mut PostmanState| &mut s.codegen_picker,
                    )
                    .style(PickerStyle::Field)
                    .label("Generate code for")
                    .width(150.0)
                    .on_choose(|s: &mut PostmanState, id, _: &mut Tx| {
                        s.codegen_target = CodeGenTarget::from_id(id);
                    })
                    .build(p, layer),
                )
                .child(environment_picker(s, p, layer))
                .child(
                    icon_btn(
                        &icons::SLIDERS,
                        "Manage environments",
                        IconButtonVariant::GhostMuted,
                    )
                    .on_press(|s: &mut PostmanState| {
                        s.open_environment_dialog(s.active_environment_id);
                    })
                    .build(p.k)
                    .key("manage-env-appbar"),
                )
                .child(
                    icon_btn(
                        &icons::OUTLINE_COOKIE,
                        "Manage cookies",
                        IconButtonVariant::GhostMuted,
                    )
                    .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                        s.dialog = Some(Dialog::Cookies);
                        tx.instant();
                    })
                    .build(p.k)
                    .key("open-cookies"),
                )
                .child(
                    icon_btn(
                        &icons::SETTINGS_GEAR,
                        "Settings (proxy / SSL)",
                        IconButtonVariant::GhostMuted,
                    )
                    .on_press(|s: &mut PostmanState| s.open_settings_dialog())
                    .build(p.k)
                    .key("open-settings"),
                )
                .child(
                    icon_btn(&icons::CODE, "Generate code", IconButtonVariant::GhostMuted)
                        .on_press(|s: &mut PostmanState, tx: &mut Tx| {
                            let target = s.codegen_target;
                            let code = generate_code(s, target);
                            s.dialog = Some(Dialog::CodeGen { target, code });
                            tx.instant();
                        })
                        .build(p.k)
                        .key("generate-code"),
                ),
        )
        .child(hairline(p, "appbar-hairline"))
}
