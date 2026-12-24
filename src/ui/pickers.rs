//! Workspace and environment dropdown pickers.

use anomaly_rune_ui::{Paint, Picker, PickerStyle};
use rune::El;

use crate::state::PostmanState;

pub(crate) fn workspace_picker(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let options = s.workspace_options();
    let current = s.active_workspace_id.to_string();
    Picker::new(
        "workspace-picker",
        &options,
        Some(&current),
        &s.workspace_picker,
        |s: &mut PostmanState| &mut s.workspace_picker,
    )
    .style(PickerStyle::Field)
    .label("Workspace")
    .on_choose(|s: &mut PostmanState, id, _| {
        if let Ok(id) = id.parse::<u64>() {
            s.switch_workspace(id);
        }
    })
    .build(p, layer)
}

pub(crate) fn environment_picker(s: &PostmanState, p: Paint, layer: &mut Vec<El>) -> El {
    let options = s.environment_options();
    let current = s
        .active_environment_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| "none".to_owned());
    Picker::new(
        "environment-picker",
        &options,
        Some(&current),
        &s.environment_picker,
        |s: &mut PostmanState| &mut s.environment_picker,
    )
    .style(PickerStyle::Field)
    .label("Environment")
    .width(180.0)
    .on_choose(|s: &mut PostmanState, id, _| {
        if id == "none" {
            s.select_environment(None);
        } else if let Ok(id) = id.parse::<u64>() {
            s.select_environment(Some(id));
        }
    })
    .build(p, layer)
}
