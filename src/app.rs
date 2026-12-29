//! Application assembly: scenes, lifecycle hooks and root view.

use anomaly_rune_ui::{DensityProfile, Paint};
use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, row};

use crate::state::{MethodChoice, PostmanState, RequestTab, ResponseView};
use crate::ui::{
    app_bar::app_bar,
    dialog::dialog_overlay,
    request::{request_bar, request_tab_panel, request_tab_strip, request_tabs},
    response::response_panel,
    sidebar::sidebar,
};

pub(crate) const WINDOW_SIZE: (f32, f32) = (1280.0, 860.0);
type Scene = (&'static str, fn(&mut PostmanState));

const SCENES: &[Scene] = &[
    ("idle", |_| {}),
    ("ready", |s| {
        if let Some(id) = s.request_id_named("Post echo") {
            s.open_request(id);
        }
    }),
    ("script-output", |s| {
        if let Some(id) = s.request_id_named("Post echo") {
            s.open_request(id);
        }
        if let Some(draft) = s.active_draft_mut() {
            draft.active_tab = RequestTab::Script;
            draft.script_enabled = true;
            draft.script_output = TextEdit::new(
                "setHeader X-Client: apicraft\nsetQuery source=rune\n[Info] script ready",
            );
        }
    }),
    ("body-tab", |s| {
        if let Some(id) = s.request_id_named("Post echo") {
            s.open_request(id);
        }
        if let Some(draft) = s.active_draft_mut() {
            draft.active_tab = RequestTab::Body;
            draft.url = TextEdit::new("{{base_url}}/echo");
        }
    }),
    ("response", |s| {
        if let Some(draft) = s.active_draft_mut() {
            let body = "Hello from Rune!\n\nThis response arrived through hyper on tokio, dispatched from a Rune Latest closure.";
            draft.response = Some(ResponseView {
                status: 200,
                reason: "OK".to_owned(),
                body: body.to_owned(),
                raw_body: Vec::new(),
                bytes_received: body.len() as u64,
                body_file: None,
                headers: vec![],
                duration_ms: 0,
                test_results: vec![],
                final_url: None,
            });
            draft.response_body = TextEdit::new(body);
        }
    }),
    ("long-response", |s| {
        if let Some(draft) = s.active_draft_mut() {
            let body = (1..=80)
                .map(|line| {
                    format!("line {line:02}: the response panel scrolls inside its own viewport")
                })
                .collect::<Vec<_>>()
                .join("\n");
            draft.response = Some(ResponseView {
                status: 200,
                reason: "OK".to_owned(),
                body: body.clone(),
                raw_body: Vec::new(),
                bytes_received: body.len() as u64,
                body_file: None,
                headers: vec![],
                duration_ms: 0,
                test_results: vec![],
                final_url: None,
            });
            draft.response_body = TextEdit::new(body);
        }
    }),
    ("error", |s| {
        if let Some(draft) = s.active_draft_mut() {
            draft.error =
                Some("TCP connect failed: connection refused (os error 10061)".to_owned());
        }
    }),
    ("method-menu", |s| {
        let options = MethodChoice::picker_options();
        if let Some(draft) = s.active_draft_mut() {
            draft
                .method_picker
                .open_from_keyboard(&options, Some(draft.method.id()));
        }
    }),
    ("environment-dialog", |s| {
        let id = s.active_environment_id;
        s.open_environment_dialog(id);
    }),
    ("workspace-dialog", |s| {
        s.open_workspace_dialog(None);
    }),
    ("context-menu", |s| {
        let id = s.active_request_id;
        let entries = crate::ui::context_menu::entries();
        s.open_context_menu(id, 120.0, 240.0, &entries);
    }),
    ("settings-dialog", |s| {
        s.open_settings_dialog();
    }),
    ("import-dialog", |s| {
        s.open_import_dialog();
    }),
    ("streamed-response", |s| {
        let size = 3 * 1024 * 1024;
        let path = std::env::temp_dir().join("apicraft-scene-streamed.bin");
        if let Ok(mut file) = std::fs::File::create(&path) {
            use std::io::Write as _;
            let chunk = vec![b'x'; 64 * 1024];
            for _ in 0..(size / chunk.len()) {
                let _ = file.write_all(&chunk);
            }
        }
        let body = (0..64)
            .map(|i| format!("preview line {i:02}: streamed response body"))
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(draft) = s.active_draft_mut() {
            draft.response = Some(ResponseView {
                status: 200,
                reason: "OK".to_owned(),
                body: body.clone(),
                raw_body: Vec::new(),
                bytes_received: size as u64,
                body_file: Some(path),
                headers: vec![],
                duration_ms: 0,
                test_results: vec![],
                final_url: None,
            });
            draft.response_body = TextEdit::new(body);
        }
    }),
];

fn setup(s: &mut PostmanState, waker: rune::Waker) {
    s.install_waker(waker);
    if let Some(dir) = s.data_dir.clone()
        && let Err(err) = s.load_from_disk(&crate::store::state_file(&dir))
    {
        s.storage_error = Some(err);
    }
}

fn poll(s: &mut PostmanState, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.poll_all(tx);
    s.maybe_auto_save(now);
    // Sync theme setting to PostmanState.dark for Paint.
    if s.dark != s.settings.dark_mode {
        s.dark = s.settings.dark_mode;
        changed = true;
    }
    changed
}

/// The primary modifier plus Return sends the current request, matching the empty-state hint.
fn on_key(s: &mut PostmanState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Enter && ev.mods.primary() && !ev.mods.alt && !ev.mods.shift {
        s.send_active(tx);
        return true;
    }
    if ev.is_command('n') && !ev.mods.shift && !ev.mods.alt {
        let parent = s.selected_folder_id();
        s.new_request(parent);
        tx.instant();
        return true;
    }
    if ev.is_command('w') && !ev.mods.shift && !ev.mods.alt {
        let id = s.active_request_id;
        s.close_tab(id);
        tx.instant();
        return true;
    }
    false
}

pub(crate) fn spec() -> rune::AppSpec<PostmanState> {
    rune::AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        min_size: Some((1040.0, 680.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: SCENES,
        ..rune::AppSpec::new("APICraft", WINDOW_SIZE, PostmanState::default, view)
    }
}

pub(crate) fn view(s: &PostmanState, cx: &mut Cx<PostmanState>) -> El {
    let p = Paint::from_cx(cx, s.dark, DensityProfile::Utility);
    let mut layer = Vec::new();

    let request_editor = col()
        .key("request-editor")
        .w_full()
        .shrink()
        .gap(8.0)
        .child(request_tabs(s, p))
        .child(request_tab_panel(s, p, &mut layer));
    let main = col()
        .key("apicraft-main")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .px(20.0)
        .pt(12.0)
        .pb(16.0)
        .gap(10.0)
        .child(request_tab_strip(s, p))
        .child(request_bar(s, p, &mut layer))
        .child(request_editor)
        .child(response_panel(s, p, &mut layer));
    let shell = row()
        .key("apicraft-shell")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_stretch()
        .children(s.sidebar_open.then(|| sidebar(s, p, &mut layer)))
        .child(main);
    let base = col()
        .key("apicraft-root")
        .w_full()
        .h_full()
        .fill(p.k.c.page)
        .child(app_bar(s, p, &mut layer))
        .child(shell);
    crate::ui::context_menu::mount(s, p, &mut layer);
    dialog_overlay(s, p, &mut layer);
    rune_kit::root(base, layer)
}

pub fn run() {
    rune::run(spec());
}
