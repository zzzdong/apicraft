//! Application state: workspaces, collections, request tabs, environments and actions.

use std::path::PathBuf;
use std::time::Duration;

use anomaly_rune_ui::{MenuEntry, MenuState, PickerOption, PickerState};
use rune::{TextEdit, Tx, Waker};

/// Largest response prefix kept in memory for display (64 KiB); larger bodies stream to a file.
pub const MAX_PREVIEW_BYTES: usize = 64 * 1024;
/// Per-entry CPU budget for a pre-request script.
pub const SCRIPT_TIME_LIMIT: Duration = Duration::from_millis(250);
/// Reachable heap budget for a pre-request script (64 MiB).
pub const SCRIPT_MEMORY_LIMIT: usize = 64 << 20;

pub mod auth;
pub mod draft;
pub mod http;
pub mod method;
pub mod settings;
pub mod spec;
#[cfg(test)]
mod tests;
pub mod tree;
pub mod variables;

pub use draft::*;
pub use method::MethodChoice;
pub use settings::{AppSettings, ProxyMode, SettingsDraft};
pub use spec::{
    AuthSpec, CompiledRequest, KvPair, OAuthGrant, RequestSettings, RequestSpec,
    ResponseVariableSpec,
};
pub use tree::{DragItem, DragTarget, TreeNode};
use tree::{
    clone_tree_node, collect_request_ids, find_draft, find_draft_mut, find_node, find_node_mut,
    first_request_id, for_each_draft_mut, insert_after, insert_node, insert_node_before,
    is_descendant, remove_node,
};
pub use variables::{VariableMutation, VariableScope, VariableScopes};

/// One environment with its key/value variables.
pub struct Environment {
    pub id: u64,
    pub name: String,
    pub vars: Vec<EnvVarRow>,
}

impl Environment {
    pub fn variables(&self) -> Vec<(String, String)> {
        self.vars
            .iter()
            .filter_map(|row| {
                let name = row.name.text.trim();
                if name.is_empty() {
                    return None;
                }
                Some((name.to_owned(), row.value.text.clone()))
            })
            .collect()
    }
}

pub struct Workspace {
    pub id: u64,
    pub name: String,
    pub tree: Vec<TreeNode>,
    pub environments: Vec<Environment>,
    /// Collection-level variables (below environment, above globals).
    pub variables: Vec<EnvVarRow>,
    pub pre_script: TextEdit,
    pub test_script: TextEdit,
    /// Collection-level default auth inherited by requests without explicit auth.
    pub auth: AuthConfig,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableDialogTarget {
    Globals,
    Collection,
    Folder(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkTarget {
    Headers,
    QueryParams,
    BodyParams,
}

pub enum Dialog {
    Variables {
        title: String,
        target: VariableDialogTarget,
        vars: Vec<EnvVarRow>,
    },
    FolderSettings {
        id: u64,
        name: String,
        vars: Vec<EnvVarRow>,
        pre_script: Box<TextEdit>,
        test_script: Box<TextEdit>,
        auth: AuthConfig,
        auth_picker: PickerState,
        api_key_picker: PickerState,
    },
    CollectionSettings {
        vars: Vec<EnvVarRow>,
        pre_script: Box<TextEdit>,
        test_script: Box<TextEdit>,
        auth: AuthConfig,
        auth_picker: PickerState,
        api_key_picker: PickerState,
    },
    BulkEdit {
        title: String,
        target: BulkTarget,
        text: Box<TextEdit>,
    },
    RunnerSetup {
        node_id: u64,
        title: String,
        iterations: TextEdit,
        data_file: TextEdit,
        delay_ms: TextEdit,
        retries: TextEdit,
        fail_fast: bool,
    },
    WorkspaceName {
        editing_id: Option<u64>,
        name: TextEdit,
    },
    RenameNode {
        id: u64,
        name: TextEdit,
    },
    SaveAsRequest {
        source_id: u64,
        name: TextEdit,
    },
    Environment {
        editing_id: Option<u64>,
        name: TextEdit,
        vars: Vec<EnvVarRow>,
    },
    Settings(Box<SettingsDraft>),
    Import {
        source: ImportSource,
        curl: Box<TextEdit>,
        postman: Box<TextEdit>,
        openapi: Box<TextEdit>,
        error: Option<String>,
    },
    Message {
        title: String,
        body: String,
    },
    History,
    CodeGen {
        target: crate::codegen::CodeGenTarget,
        code: String,
    },
    Cookies,
    Runner {
        title: String,
    },
}

pub struct PostmanState {
    pub dark: Option<bool>,
    pub waker: Option<Waker>,
    pub settings: AppSettings,
    /// Directory holding the auto-saved state file; `None` disables auto-save (used by tests).
    pub data_dir: Option<PathBuf>,
    /// Last serialized snapshot written to disk, used to debounce auto-save.
    pub(crate) last_saved: String,
    pub(crate) last_save_check: f64,
    pub storage_error: Option<String>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace_id: u64,
    pub active_environment_id: Option<u64>,
    /// Global variables shared across workspaces.
    pub globals: Vec<EnvVarRow>,
    pub selected_node: Option<u64>,
    pub open_tabs: Vec<u64>,
    pub active_request_id: u64,
    pub workspace_picker: PickerState,
    pub environment_picker: PickerState,
    pub context_menu: MenuState,
    pub context_kind: ContextKind,
    pub context_target: Option<u64>,
    pub context_point: Option<[f32; 2]>,
    pub sidebar_open: bool,
    pub dialog: Option<Dialog>,
    pub next_id: u64,
    /// Sent request history, newest first.
    pub history: Vec<crate::state::draft::RequestHistoryEntry>,
    /// Next ID for a history entry.
    pub next_history_id: u64,
    /// Cookie jar shared across all requests.
    pub cookie_jar: crate::state::draft::CookieJar,
    /// Selected target for the code generation action.
    pub codegen_target: crate::codegen::CodeGenTarget,
    pub codegen_picker: PickerState,
    /// Currently selected response tab.
    pub response_body_view: ResponseTab,
    /// Pretty-print structured bodies (JSON / XML / HTML) in the response body view.
    pub response_pretty: bool,
    /// Active sidebar tab: Collection / History / Environment.
    pub sidebar_tab: SidebarTab,
    /// Current drag-over hover target in the collection tree (None when not dragging).
    pub drag_target: Option<DragTarget>,
    /// Sidebar collection filter text.
    pub collection_search: TextEdit,
    /// Request history filter text.
    pub history_search: TextEdit,
    /// Response body search text.
    pub response_search: TextEdit,
    /// Picker state for inserting variables into the request URL.
    pub variable_picker: PickerState,
    /// Latest-wins in-flight collection run.
    pub runner_latest: crate::runner::RunnerLatest,
    pub runner_running: bool,
    pub runner_summary: Option<crate::runner::RunSummary>,
    pub runner_config: crate::runner::RunnerConfig,
    pub runner_progress: std::sync::Arc<std::sync::Mutex<crate::runner::RunnerProgress>>,
    pub(crate) runner_cancel: Option<tokio_util::sync::CancellationToken>,
}

/// Active source tab in the unified Import dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImportSource {
    #[default]
    Curl,
    Postman,
    OpenApi,
}

/// Which command set a right-click context menu offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContextKind {
    #[default]
    Tree,
    RequestTab,
}

/// Response body panel tab selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResponseTab {
    #[default]
    Formatted,
    Raw,
    Compare,
    Headers,
    Tests,
    Examples,
}

/// Sidebar tab selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarTab {
    #[default]
    Collection,
    History,
    Environment,
}

impl SidebarTab {
    pub const ALL: [Self; 3] = [Self::Collection, Self::History, Self::Environment];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Collection => "sidebar-tab-collection",
            Self::History => "sidebar-tab-history",
            Self::Environment => "sidebar-tab-environment",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Collection => "Collection",
            Self::History => "History",
            Self::Environment => "Environment",
        }
    }
}

impl Default for PostmanState {
    fn default() -> Self {
        let mut state = Self {
            dark: None,
            waker: None,
            settings: AppSettings::default(),
            data_dir: if cfg!(test) {
                None
            } else {
                crate::store::default_data_dir()
            },
            last_saved: String::new(),
            last_save_check: 0.0,
            storage_error: None,
            workspaces: Vec::new(),
            active_workspace_id: 0,
            active_environment_id: None,
            globals: Vec::new(),
            selected_node: None,
            open_tabs: Vec::new(),
            active_request_id: 0,
            workspace_picker: PickerState::new(),
            environment_picker: PickerState::new(),
            context_menu: MenuState::new(),
            context_kind: ContextKind::default(),
            context_target: None,
            context_point: None,
            sidebar_open: true,
            dialog: None,
            next_id: 1,
            history: Vec::new(),
            next_history_id: 1,
            cookie_jar: CookieJar::default(),
            codegen_target: crate::codegen::CodeGenTarget::default(),
            codegen_picker: PickerState::new(),
            response_body_view: ResponseTab::Formatted,
            response_pretty: true,
            sidebar_tab: SidebarTab::Collection,
            drag_target: None,
            collection_search: TextEdit::new(""),
            history_search: TextEdit::new(""),
            response_search: TextEdit::new(""),
            variable_picker: PickerState::new(),
            runner_latest: rune::Latest::default(),
            runner_running: false,
            runner_summary: None,
            runner_config: crate::runner::RunnerConfig::default(),
            runner_progress: std::sync::Arc::new(std::sync::Mutex::new(
                crate::runner::RunnerProgress::default(),
            )),
            runner_cancel: None,
        };

        let ws_id = state.take_id();
        let folder_id = state.take_id();
        let get_id = state.take_id();
        let post_id = state.take_id();
        let env_id = state.take_id();

        let mut get = state.make_draft("Get hello");
        get.url = TextEdit::new("{{base_url}}/hello");
        get.set_headers(&[("Accept", "text/plain")]);

        let mut post = state.make_draft("Post echo");
        post.method = MethodChoice::Post;
        post.url = TextEdit::new("{{base_url}}/echo");
        post.set_headers(&[("X-Request-Id", "demo"), ("Accept", "text/plain")]);
        post.body = TextEdit::new("hello from APICraft\nsecond line");
        post.script_enabled = true;
        post.script = TextEdit::new(
            "setHeader(\"X-From-Script\", \"ready\");\nsetQuery(\"scene\", \"ready\");\nconsole.log(\"script ready\");",
        );

        let env = Environment {
            id: env_id,
            name: "Local".to_owned(),
            vars: vec![
                EnvVarRow::new("base_url", "http://127.0.0.1:8787"),
                EnvVarRow::new("token", "local-token"),
            ],
        };
        let mut getting_started = TreeNode::new_folder(folder_id, "Getting started", true);
        if let TreeNode::Folder { children, .. } = &mut getting_started {
            *children = vec![
                TreeNode::Request {
                    id: get_id,
                    name: "Get hello".to_owned(),
                    draft: Box::new(get),
                },
                TreeNode::Request {
                    id: post_id,
                    name: "Post echo".to_owned(),
                    draft: Box::new(post),
                },
            ];
        }
        let workspace = Workspace {
            id: ws_id,
            name: "Default".to_owned(),
            tree: vec![getting_started],
            environments: vec![env],
            variables: Vec::new(),
            pre_script: TextEdit::new(""),
            test_script: TextEdit::new(""),
            auth: AuthConfig::default(),
        };
        state.workspaces.push(workspace);
        state.active_workspace_id = ws_id;
        state.active_environment_id = Some(env_id);
        state.open_tabs = vec![get_id, post_id];
        state.active_request_id = get_id;
        state.selected_node = Some(get_id);
        state
    }
}

impl PostmanState {
    pub(crate) fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn make_draft(&self, name: impl Into<String>) -> RequestDraft {
        RequestDraft::new(name, self.waker.clone())
    }

    /// Attach the app's waker to every existing and future request's `Latest` slot.
    pub fn install_waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        self.runner_latest.set_waker(waker.clone());
        for workspace in &mut self.workspaces {
            for_each_draft_mut(&mut workspace.tree, &mut |draft| {
                draft.latest.set_waker(waker.clone());
            });
        }
    }

    pub fn active_workspace(&self) -> &Workspace {
        self.workspaces
            .iter()
            .find(|workspace| workspace.id == self.active_workspace_id)
            .expect("active workspace exists")
    }

    pub fn active_workspace_mut(&mut self) -> &mut Workspace {
        let id = self.active_workspace_id;
        self.workspaces
            .iter_mut()
            .find(|workspace| workspace.id == id)
            .expect("active workspace exists")
    }

    pub fn active_environment(&self) -> Option<&Environment> {
        let id = self.active_environment_id?;
        self.active_workspace()
            .environments
            .iter()
            .find(|env| env.id == id)
    }

    pub fn active_environment_vars(&self) -> Vec<(String, String)> {
        self.active_environment()
            .map(Environment::variables)
            .unwrap_or_default()
    }

    pub fn global_variables(&self) -> Vec<(String, String)> {
        crate::state::variables::rows_to_pairs(&self.globals)
    }

    pub fn collection_variables(&self) -> Vec<(String, String)> {
        crate::state::variables::rows_to_pairs(&self.active_workspace().variables)
    }

    /// Names of variables marked secret across all scopes (for UI masking).
    pub fn secret_variable_names(&self) -> Vec<String> {
        fn collect_rows(rows: &[EnvVarRow], out: &mut Vec<String>) {
            for row in rows {
                if row.is_secret {
                    let name = row.name.text.trim();
                    if !name.is_empty() && !out.iter().any(|seen| seen == name) {
                        out.push(name.to_owned());
                    }
                }
            }
        }
        fn collect_tree(nodes: &[TreeNode], out: &mut Vec<String>) {
            for node in nodes {
                if let TreeNode::Folder {
                    children,
                    variables,
                    ..
                } = node
                {
                    collect_rows(variables, out);
                    collect_tree(children, out);
                }
            }
        }
        let mut out = Vec::new();
        collect_rows(&self.globals, &mut out);
        collect_rows(&self.active_workspace().variables, &mut out);
        if let Some(env) = self.active_environment() {
            collect_rows(&env.vars, &mut out);
        }
        collect_tree(&self.active_workspace().tree, &mut out);
        out
    }

    /// Resolves folder/collection variables, scripts and auth inherited by a request.
    pub fn request_inheritance(
        &self,
        request_id: u64,
    ) -> crate::state::variables::RequestInheritance {
        let workspace = self.active_workspace();
        let collection_auth =
            (workspace.auth.auth_type != AuthType::None).then(|| workspace.auth.to_spec());
        crate::state::variables::resolve_inheritance(
            &workspace.tree,
            &workspace.pre_script.text,
            &workspace.test_script.text,
            collection_auth,
            request_id,
        )
    }

    /// Builds the layered variable scopes for a draft before running scripts.
    pub fn build_variable_scopes(
        &self,
        draft: &RequestDraft,
        inheritance: &crate::state::variables::RequestInheritance,
    ) -> VariableScopes {
        VariableScopes {
            globals: self.global_variables(),
            collection: self.collection_variables(),
            folder: inheritance.folder_variables.clone(),
            environment: self.active_environment_vars(),
            local: draft.extracted_variables.clone(),
        }
    }

    /// Applies persistent variable mutations from scripts to globals/collection/environment/folder.
    pub fn apply_variable_mutations(
        &mut self,
        mutations: &[VariableMutation],
        request_id: Option<u64>,
    ) {
        for mutation in mutations {
            match mutation.scope {
                VariableScope::Global => {
                    crate::state::variables::apply_mutation_to_rows(&mut self.globals, mutation);
                }
                VariableScope::Collection => {
                    crate::state::variables::apply_mutation_to_rows(
                        &mut self.active_workspace_mut().variables,
                        mutation,
                    );
                }
                VariableScope::Environment => {
                    let env_id = self.active_environment_id;
                    let updated = if let Some(env_id) = env_id {
                        if let Some(env) = self
                            .active_workspace_mut()
                            .environments
                            .iter_mut()
                            .find(|env| env.id == env_id)
                        {
                            crate::state::variables::apply_mutation_to_rows(
                                &mut env.vars,
                                mutation,
                            );
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !updated && mutation.value.is_some() {
                        let new_id = self.take_id();
                        let env = Environment {
                            id: new_id,
                            name: "Default environment".to_owned(),
                            vars: vec![EnvVarRow::new("", "")],
                        };
                        self.active_workspace_mut().environments.push(env);
                        self.active_environment_id = Some(new_id);
                        if let Some(env) = self
                            .active_workspace_mut()
                            .environments
                            .iter_mut()
                            .find(|env| env.id == new_id)
                        {
                            crate::state::variables::apply_mutation_to_rows(
                                &mut env.vars,
                                mutation,
                            );
                        }
                    }
                }
                VariableScope::Folder => {
                    if let Some(request_id) = request_id
                        && let Some(folder_id) = crate::state::tree::containing_folder(
                            &self.active_workspace().tree,
                            request_id,
                        )
                        && let Some(TreeNode::Folder { variables, .. }) =
                            find_node_mut(&mut self.active_workspace_mut().tree, folder_id)
                    {
                        crate::state::variables::apply_mutation_to_rows(variables, mutation);
                    }
                }
                VariableScope::Local => {}
            }
        }
    }

    pub fn active_draft(&self) -> Option<&RequestDraft> {
        let id = self.active_request_id;
        find_draft(&self.active_workspace().tree, id)
    }

    pub fn active_draft_mut(&mut self) -> Option<&mut RequestDraft> {
        let id = self.active_request_id;
        find_draft_mut(&mut self.active_workspace_mut().tree, id)
    }

    pub fn draft_by_id(&self, id: u64) -> Option<&RequestDraft> {
        find_draft(&self.active_workspace().tree, id)
    }

    pub fn selected_folder_id(&self) -> Option<u64> {
        let id = self.selected_node?;
        find_node(&self.active_workspace().tree, id)
            .and_then(|node| if node.is_folder() { Some(id) } else { None })
    }

    pub fn send_active(&mut self, tx: &mut Tx) {
        let request_id = self.active_request_id;
        let inheritance = self.request_inheritance(request_id);
        let scopes = {
            let Some(draft) = self.active_draft() else {
                return;
            };
            self.build_variable_scopes(draft, &inheritance)
        };
        let settings = self.settings.clone();
        let cookie_jar = Some(self.cookie_jar.clone());
        let mutations = if let Some(draft) = self.active_draft_mut() {
            draft.send(scopes, &inheritance, cookie_jar, settings, tx)
        } else {
            Vec::new()
        };
        self.apply_variable_mutations(&mutations, Some(request_id));
    }

    /// Poll every draft; multiple tabs may have independent in-flight requests.
    pub fn poll_all(&mut self, tx: &mut Tx) -> bool {
        let mut changed = self.poll_runner();
        let mut pending_cookies: Vec<(String, String)> = Vec::new();
        let mut pending_mutations: Vec<VariableMutation> = Vec::new();
        for workspace in &mut self.workspaces {
            for_each_draft_mut(&mut workspace.tree, &mut |draft| {
                let outcome = draft.poll_latest(self.next_history_id, tx);
                changed |= outcome.changed;
                if let Some(entry) = outcome.history {
                    self.next_history_id += 1;
                    // Keep only the latest 200 entries.
                    if self.history.len() >= 200 {
                        self.history.remove(0);
                    }
                    self.history.push(entry);
                }
                pending_cookies.extend(outcome.cookies);
                pending_mutations.extend(outcome.variable_mutations);
            });
        }
        for (url, value) in &pending_cookies {
            if let Some(cookie) = Cookie::parse(value, url) {
                self.cookie_jar.set_cookie(cookie);
            }
        }
        self.apply_variable_mutations(&pending_mutations, None);
        changed
    }

    pub fn open_request(&mut self, id: u64) {
        if !self.open_tabs.contains(&id) {
            self.open_tabs.push(id);
        }
        self.active_request_id = id;
        self.selected_node = Some(id);
    }

    pub fn close_tab(&mut self, id: u64) {
        if let Some(draft) = find_draft_mut(&mut self.active_workspace_mut().tree, id) {
            draft.cancel.cancel();
            draft.clear_response();
        }
        let position = self.open_tabs.iter().position(|&open| open == id);
        if let Some(position) = position {
            self.open_tabs.remove(position);
        }
        if self.active_request_id == id {
            let next = self
                .open_tabs
                .get(
                    position
                        .unwrap_or(0)
                        .min(self.open_tabs.len().saturating_sub(1)),
                )
                .copied();
            self.active_request_id = next.unwrap_or_else(|| self.create_blank_request());
        }
        if self.selected_node == Some(id) {
            self.selected_node = Some(self.active_request_id);
        }
    }

    pub fn create_blank_request(&mut self) -> u64 {
        let id = self.take_id();
        let draft = Box::new(self.make_draft("Untitled request"));
        let node = TreeNode::Request {
            id,
            name: "Untitled request".to_owned(),
            draft,
        };
        let _ = insert_node(&mut self.active_workspace_mut().tree, None, node);
        if !self.open_tabs.contains(&id) {
            self.open_tabs.push(id);
        }
        self.active_request_id = id;
        self.selected_node = Some(id);
        id
    }

    pub fn new_request(&mut self, parent_folder_id: Option<u64>) {
        let id = self.take_id();
        let draft = Box::new(self.make_draft("Untitled request"));
        let node = TreeNode::Request {
            id,
            name: "Untitled request".to_owned(),
            draft,
        };
        let _ = insert_node(
            &mut self.active_workspace_mut().tree,
            parent_folder_id,
            node,
        );
        self.open_request(id);
    }

    pub fn new_folder(&mut self, parent_folder_id: Option<u64>) {
        let id = self.take_id();
        let node = TreeNode::new_folder(id, "New folder", true);
        let _ = insert_node(
            &mut self.active_workspace_mut().tree,
            parent_folder_id,
            node,
        );
        self.selected_node = Some(id);
    }

    pub fn toggle_folder(&mut self, id: u64) {
        if let Some(TreeNode::Folder { expanded, .. }) =
            find_node_mut(&mut self.active_workspace_mut().tree, id)
        {
            *expanded = !*expanded;
        }
    }

    pub fn rename_node(&mut self, id: u64, name: String) {
        if let Some(node) = find_node_mut(&mut self.active_workspace_mut().tree, id) {
            match node {
                TreeNode::Folder { name: slot, .. } => *slot = name,
                TreeNode::Request {
                    name: slot, draft, ..
                } => {
                    *slot = name.clone();
                    draft.name = name;
                }
            }
        }
    }

    pub fn delete_node(&mut self, id: u64) {
        // Cancel in-flight requests before detaching the subtree so the drafts are still reachable.
        if let Some(node) = find_node_mut(&mut self.active_workspace_mut().tree, id) {
            cancel_subtree_drafts(node);
        }
        let Some(removed) = remove_node(&mut self.active_workspace_mut().tree, id) else {
            return;
        };
        let mut removed_requests = Vec::new();
        collect_request_ids(&removed, &mut removed_requests);
        self.open_tabs.retain(|tab| !removed_requests.contains(tab));
        if removed_requests.contains(&self.active_request_id) {
            self.active_request_id = self
                .open_tabs
                .first()
                .copied()
                .unwrap_or_else(|| self.create_blank_request());
        }
        if self.selected_node == Some(id) {
            self.selected_node = None;
        }
    }

    pub fn new_workspace(&mut self, name: String) -> u64 {
        let id = self.take_id();
        let folder_id = self.take_id();
        let request_id = self.take_id();
        let draft = Box::new(self.make_draft("Untitled request"));
        let mut collection_folder = TreeNode::new_folder(folder_id, "Collection", true);
        if let TreeNode::Folder { children, .. } = &mut collection_folder {
            *children = vec![TreeNode::Request {
                id: request_id,
                name: "Untitled request".to_owned(),
                draft,
            }];
        }
        let workspace = Workspace {
            id,
            name,
            tree: vec![collection_folder],
            environments: Vec::new(),
            variables: Vec::new(),
            pre_script: TextEdit::new(""),
            test_script: TextEdit::new(""),
            auth: AuthConfig::default(),
        };
        self.workspaces.push(workspace);
        self.switch_workspace(id);
        request_id
    }

    pub fn rename_workspace(&mut self, id: u64, name: String) {
        if let Some(workspace) = self
            .workspaces
            .iter_mut()
            .find(|workspace| workspace.id == id)
        {
            workspace.name = name;
        }
    }

    pub fn delete_workspace(&mut self, id: u64) {
        if let Some(workspace) = self
            .workspaces
            .iter_mut()
            .find(|workspace| workspace.id == id)
        {
            for node in &mut workspace.tree {
                cancel_subtree_drafts(node);
            }
        }
        if self.workspaces.len() > 1 {
            self.workspaces.retain(|workspace| workspace.id != id);
            if self.active_workspace_id == id {
                let first = self.workspaces[0].id;
                self.switch_workspace(first);
            }
        } else {
            self.workspaces.clear();
            self.open_tabs.clear();
            self.active_workspace_id = 0;
            self.active_environment_id = None;
            self.selected_node = None;
            self.new_workspace("Default".to_owned());
        }
    }

    pub fn switch_workspace(&mut self, id: u64) {
        if id == self.active_workspace_id && !self.open_tabs.is_empty() {
            return;
        }
        let Some(target_index) = self.workspaces.iter().position(|ws| ws.id == id) else {
            return;
        };
        let prev_env_name = self.active_environment_id.and_then(|env_id| {
            self.workspaces
                .iter()
                .find(|ws| ws.id == self.active_workspace_id)
                .and_then(|ws| ws.environments.iter().find(|e| e.id == env_id))
                .map(|e| e.name.clone())
        });
        for workspace in &mut self.workspaces {
            for_each_draft_mut(&mut workspace.tree, &mut |draft| draft.clear_response());
        }
        self.active_workspace_id = id;
        // 尝试在新工作区中保留同名环境，避免切换后环境选择被丢弃。
        self.active_environment_id = prev_env_name.as_deref().and_then(|name| {
            self.workspaces[target_index]
                .environments
                .iter()
                .find(|e| e.name == name)
                .map(|e| e.id)
        });
        self.workspace_picker.close();
        self.environment_picker.close();
        self.open_tabs.clear();
        self.selected_node = None;
        let first = first_request_id(&self.workspaces[target_index].tree);
        self.active_request_id = first.unwrap_or_else(|| self.create_blank_request());
        self.open_tabs.push(self.active_request_id);
        self.selected_node = Some(self.active_request_id);
    }

    pub fn new_environment(&mut self, name: String) -> u64 {
        let id = self.take_id();
        let env = Environment {
            id,
            name,
            vars: vec![EnvVarRow::new("", "")],
        };
        self.active_workspace_mut().environments.push(env);
        self.active_environment_id = Some(id);
        self.environment_picker.close();
        id
    }

    pub fn update_environment(&mut self, id: u64, name: String, vars: Vec<EnvVarRow>) {
        if let Some(env) = self
            .active_workspace_mut()
            .environments
            .iter_mut()
            .find(|env| env.id == id)
        {
            env.name = name;
            env.vars = vars;
        }
    }

    pub fn delete_environment(&mut self, id: u64) {
        self.active_workspace_mut()
            .environments
            .retain(|env| env.id != id);
        if self.active_environment_id == Some(id) {
            self.active_environment_id = None;
        }
    }

    pub fn select_environment(&mut self, id: Option<u64>) {
        self.active_environment_id = id;
    }

    pub fn open_workspace_dialog(&mut self, editing_id: Option<u64>) {
        let name = editing_id
            .and_then(|id| self.workspaces.iter().find(|ws| ws.id == id))
            .map(|ws| ws.name.clone())
            .unwrap_or_else(|| "New workspace".to_owned());
        self.dialog = Some(Dialog::WorkspaceName {
            editing_id,
            name: TextEdit::new(name),
        });
    }

    pub fn open_context_menu(&mut self, id: u64, x: f32, y: f32, entries: &[MenuEntry]) {
        self.open_context_menu_as(ContextKind::Tree, id, x, y, entries);
    }

    pub fn open_context_menu_as(
        &mut self,
        kind: ContextKind,
        id: u64,
        x: f32,
        y: f32,
        entries: &[MenuEntry],
    ) {
        self.selected_node = Some(id);
        self.context_kind = kind;
        self.context_target = Some(id);
        self.context_point = Some([x, y]);
        self.context_menu.open(entries);
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu.close();
        self.context_kind = ContextKind::default();
        self.context_target = None;
        self.context_point = None;
    }

    pub fn set_drag_target(&mut self, target: Option<DragTarget>) {
        self.drag_target = target;
    }

    pub fn clear_drag_target(&mut self) {
        self.drag_target = None;
    }

    /// Move the dragged collection item (`item_id`) to `target`. Refuses no-op moves and moves
    /// that would nest a folder inside its own subtree (a cycle). IDs are preserved, so open
    /// tabs and the active/selected request stay valid across the move.
    pub fn move_node(&mut self, item_id: u64, target: DragTarget) {
        match target {
            DragTarget::Before(id) if id == item_id => return,
            DragTarget::IntoFolder(id) if id == item_id => return,
            _ => {}
        }
        let tree = &self.active_workspace().tree;
        // A folder may not be dropped into its own subtree.
        if find_node(tree, item_id).is_some_and(TreeNode::is_folder) {
            match target {
                DragTarget::IntoFolder(folder_id) if is_descendant(tree, folder_id, item_id) => {
                    return;
                }
                DragTarget::Before(sibling_id) if is_descendant(tree, item_id, sibling_id) => {
                    return;
                }
                _ => {}
            }
        }
        let Some(removed) = remove_node(&mut self.active_workspace_mut().tree, item_id) else {
            return;
        };
        let placed = match target {
            DragTarget::Root => insert_node(&mut self.active_workspace_mut().tree, None, removed),
            DragTarget::IntoFolder(folder_id) => insert_node(
                &mut self.active_workspace_mut().tree,
                Some(folder_id),
                removed,
            ),
            DragTarget::Before(sibling_id) => {
                insert_node_before(&mut self.active_workspace_mut().tree, sibling_id, removed)
            }
        };
        if let Err(node) = placed {
            // Target vanished mid-move (e.g. its parent was also dragged): restore at root so no
            // item is lost.
            let _ = insert_node(&mut self.active_workspace_mut().tree, None, node);
        }
    }

    pub fn is_folder(&self, id: u64) -> bool {
        find_node(&self.active_workspace().tree, id).is_some_and(TreeNode::is_folder)
    }

    /// Deep-clones a request or folder with fresh IDs, inserts it next to the original and opens
    /// the cloned request in a tab.
    pub fn clone_node(&mut self, id: u64) -> Option<u64> {
        let waker = self.waker.clone();
        let mut next_id = self.next_id;
        let cloned = {
            let source = find_node(&self.active_workspace().tree, id)?;
            clone_tree_node(source, &mut next_id, waker)
        };
        self.next_id = next_id;
        let new_id = cloned.id();
        let first_request = first_request_id(std::slice::from_ref(&cloned));
        if insert_after(&mut self.active_workspace_mut().tree, id, cloned).is_err() {
            return None;
        }
        self.selected_node = Some(new_id);
        if let Some(request_id) = first_request {
            self.open_request(request_id);
            self.selected_node = Some(new_id);
        }
        Some(new_id)
    }

    pub fn open_rename_node_dialog(&mut self, id: u64) {
        let Some(name) = find_node(&self.active_workspace().tree, id).map(|node| node.name())
        else {
            return;
        };
        self.dialog = Some(Dialog::RenameNode {
            id,
            name: TextEdit::new(name),
        });
    }

    pub fn open_save_as_dialog(&mut self, id: u64) {
        let Some(name) = find_node(&self.active_workspace().tree, id).map(|node| node.name())
        else {
            return;
        };
        self.dialog = Some(Dialog::SaveAsRequest {
            source_id: id,
            name: TextEdit::new(format!("{name} copy")),
        });
    }

    pub fn open_environment_dialog(&mut self, editing_id: Option<u64>) {
        let (name, vars) = editing_id
            .and_then(|id| {
                self.active_workspace()
                    .environments
                    .iter()
                    .find(|env| env.id == id)
            })
            .map(|env| {
                (
                    env.name.clone(),
                    env.vars
                        .iter()
                        .map(|row| EnvVarRow::new(row.name.text.as_str(), row.value.text.as_str()))
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_else(|| ("New environment".to_owned(), vec![EnvVarRow::new("", "")]));
        self.dialog = Some(Dialog::Environment {
            editing_id,
            name: TextEdit::new(name),
            vars,
        });
    }

    pub fn export_active_environment_json(&self) -> Result<String, String> {
        let env = self
            .active_environment()
            .ok_or_else(|| "No active environment selected.".to_owned())?;
        Ok(export_variable_rows_json(&env.name, &env.vars))
    }

    pub fn export_globals_json(&self) -> String {
        export_variable_rows_json("Globals", &self.globals)
    }

    pub fn import_environment_json(&mut self, text: &str) -> Result<String, String> {
        let (name, rows) = parse_variable_rows_json(text)?;
        let env_id = self.take_id();
        let env = Environment {
            id: env_id,
            name,
            vars: if rows.is_empty() {
                vec![EnvVarRow::new("", "")]
            } else {
                rows
            },
        };
        let env_name = env.name.clone();
        self.active_workspace_mut().environments.push(env);
        self.active_environment_id = Some(env_id);
        Ok(env_name)
    }

    pub fn import_globals_json(&mut self, text: &str) -> Result<String, String> {
        let (name, rows) = parse_variable_rows_json(text)?;
        self.globals = if rows.is_empty() {
            vec![EnvVarRow::new("", "")]
        } else {
            rows
        };
        Ok(name)
    }

    pub fn open_variables_dialog(&mut self, target: VariableDialogTarget) {
        let (title, vars) = match target {
            VariableDialogTarget::Globals => ("Globals".to_owned(), self.globals.clone()),
            VariableDialogTarget::Collection => (
                "Collection variables".to_owned(),
                self.active_workspace().variables.clone(),
            ),
            VariableDialogTarget::Folder(id) => {
                let name = find_node(&self.active_workspace().tree, id)
                    .map(|node| node.name().to_owned())
                    .unwrap_or_else(|| "Folder".to_owned());
                let vars = match find_node(&self.active_workspace().tree, id) {
                    Some(TreeNode::Folder { variables, .. }) => variables.clone(),
                    _ => Vec::new(),
                };
                (format!("Variables - {name}"), vars)
            }
        };
        let vars = if vars.is_empty() {
            vec![EnvVarRow::new("", "")]
        } else {
            vars
        };
        self.dialog = Some(Dialog::Variables {
            title,
            target,
            vars,
        });
    }

    pub fn open_folder_settings(&mut self, id: u64) {
        let Some(TreeNode::Folder {
            name,
            variables,
            pre_script,
            test_script,
            auth,
            ..
        }) = find_node(&self.active_workspace().tree, id)
        else {
            return;
        };
        let vars = if variables.is_empty() {
            vec![EnvVarRow::new("", "")]
        } else {
            variables.clone()
        };
        self.dialog = Some(Dialog::FolderSettings {
            id,
            name: name.clone(),
            vars,
            pre_script: Box::new(pre_script.clone()),
            test_script: Box::new(test_script.clone()),
            auth: auth.clone(),
            auth_picker: PickerState::new(),
            api_key_picker: PickerState::new(),
        });
    }

    pub fn open_collection_settings(&mut self) {
        let workspace = self.active_workspace();
        let vars = if workspace.variables.is_empty() {
            vec![EnvVarRow::new("", "")]
        } else {
            workspace.variables.clone()
        };
        self.dialog = Some(Dialog::CollectionSettings {
            vars,
            pre_script: Box::new(workspace.pre_script.clone()),
            test_script: Box::new(workspace.test_script.clone()),
            auth: workspace.auth.clone(),
            auth_picker: PickerState::new(),
            api_key_picker: PickerState::new(),
        });
    }

    pub fn open_bulk_edit(&mut self, target: BulkTarget) {
        let Some(draft) = self.active_draft() else {
            return;
        };
        let (title, text) = match target {
            BulkTarget::Headers => (
                "Bulk edit headers",
                draft::rows_to_bulk_headers(&draft.headers),
            ),
            BulkTarget::QueryParams => (
                "Bulk edit query parameters",
                draft::rows_to_bulk_params(&draft.query_params),
            ),
            BulkTarget::BodyParams => (
                "Bulk edit body form fields",
                draft::rows_to_bulk_params(&draft.params),
            ),
        };
        self.dialog = Some(Dialog::BulkEdit {
            title: title.to_owned(),
            target,
            text: Box::new(TextEdit::new(text)),
        });
    }

    pub fn open_runner_setup(&mut self, node_id: u64) {
        let title = find_node(&self.active_workspace().tree, node_id)
            .map(|node| format!("Run: {}", node.name()))
            .unwrap_or_else(|| "Run".to_owned());
        let config = &self.runner_config;
        self.dialog = Some(Dialog::RunnerSetup {
            node_id,
            title,
            iterations: TextEdit::new(config.iterations.max(1).to_string()),
            data_file: TextEdit::new(config.data_file.as_str()),
            delay_ms: TextEdit::new(config.delay_ms.to_string()),
            retries: TextEdit::new(config.retries.to_string()),
            fail_fast: config.fail_fast,
        });
    }

    pub fn commit_dialog(&mut self) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        match dialog {
            Dialog::WorkspaceName { editing_id, name } => {
                let name = name.text.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                match editing_id {
                    Some(id) => self.rename_workspace(id, name),
                    None => {
                        self.new_workspace(name);
                    }
                }
            }
            Dialog::RenameNode { id, name } => {
                let name = name.text.trim().to_owned();
                if !name.is_empty() {
                    self.rename_node(id, name);
                }
            }
            Dialog::SaveAsRequest { source_id, name } => {
                let name = name.text.trim().to_owned();
                if !name.is_empty()
                    && let Some(new_id) = self.clone_node(source_id)
                {
                    self.rename_node(new_id, name);
                }
            }
            Dialog::Environment {
                editing_id,
                name,
                vars,
            } => {
                let name = name.text.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                let vars = if vars.is_empty() {
                    vec![EnvVarRow::new("", "")]
                } else {
                    vars
                };
                match editing_id {
                    Some(id) => self.update_environment(id, name, vars),
                    None => {
                        let id = self.new_environment(name.clone());
                        self.update_environment(id, name, vars);
                    }
                }
            }
            Dialog::Variables { target, vars, .. } => match target {
                VariableDialogTarget::Globals => self.globals = vars,
                VariableDialogTarget::Collection => {
                    self.active_workspace_mut().variables = vars;
                }
                VariableDialogTarget::Folder(id) => {
                    if let Some(TreeNode::Folder { variables, .. }) =
                        find_node_mut(&mut self.active_workspace_mut().tree, id)
                    {
                        *variables = vars;
                    }
                }
            },
            Dialog::FolderSettings {
                id,
                name,
                vars,
                pre_script,
                test_script,
                auth,
                ..
            } => {
                if let Some(TreeNode::Folder {
                    name: slot,
                    variables,
                    pre_script: pre_slot,
                    test_script: test_slot,
                    auth: auth_slot,
                    ..
                }) = find_node_mut(&mut self.active_workspace_mut().tree, id)
                {
                    if !name.trim().is_empty() {
                        *slot = name.trim().to_owned();
                    }
                    *variables = vars;
                    *pre_slot = *pre_script;
                    *test_slot = *test_script;
                    *auth_slot = auth;
                }
            }
            Dialog::CollectionSettings {
                vars,
                pre_script,
                test_script,
                auth,
                ..
            } => {
                let workspace = self.active_workspace_mut();
                workspace.variables = vars;
                workspace.pre_script = *pre_script;
                workspace.test_script = *test_script;
                workspace.auth = auth;
            }
            Dialog::BulkEdit { target, text, .. } => {
                if let Some(draft) = self.active_draft_mut() {
                    match target {
                        BulkTarget::Headers => {
                            draft.headers = parse_bulk_headers(&text.text);
                        }
                        BulkTarget::QueryParams => {
                            draft.query_params = parse_bulk_params(&text.text);
                        }
                        BulkTarget::BodyParams => {
                            draft.params = parse_bulk_params(&text.text);
                        }
                    }
                }
            }
            Dialog::RunnerSetup {
                node_id,
                iterations,
                data_file,
                delay_ms,
                retries,
                fail_fast,
                ..
            } => {
                self.runner_config = crate::runner::RunnerConfig {
                    iterations: iterations.text.trim().parse::<u32>().unwrap_or(1).max(1),
                    data_file: data_file.text.trim().to_owned(),
                    delay_ms: delay_ms.text.trim().parse::<u64>().unwrap_or(0),
                    fail_fast,
                    retries: retries.text.trim().parse::<u32>().unwrap_or(0),
                };
                self.start_node_run(node_id);
            }
            Dialog::Settings(draft) => self.settings = draft.apply(),
            Dialog::Import { .. }
            | Dialog::Message { .. }
            | Dialog::History
            | Dialog::CodeGen { .. }
            | Dialog::Cookies
            | Dialog::Runner { .. } => {}
        }
    }

    /// Finds a request by display name in the active workspace tree.
    pub fn request_id_named(&self, name: &str) -> Option<u64> {
        fn walk(nodes: &[TreeNode], name: &str) -> Option<u64> {
            for node in nodes {
                match node {
                    TreeNode::Request { id, name: slot, .. } if slot == name => return Some(*id),
                    TreeNode::Folder { children, .. } => {
                        if let Some(id) = walk(children, name) {
                            return Some(id);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        walk(&self.active_workspace().tree, name)
    }

    pub fn workspace_options(&self) -> Vec<PickerOption> {
        self.workspaces
            .iter()
            .map(|ws| PickerOption::new(ws.id.to_string(), ws.name.clone()))
            .collect()
    }

    pub fn open_settings_dialog(&mut self) {
        self.dialog = Some(Dialog::Settings(Box::new(SettingsDraft::from_settings(
            &self.settings,
        ))));
    }

    pub fn open_import_dialog(&mut self) {
        self.dialog = Some(Dialog::Import {
            source: ImportSource::default(),
            curl: Box::new(TextEdit::new("")),
            postman: Box::new(TextEdit::new("")),
            openapi: Box::new(TextEdit::new("")),
            error: None,
        });
    }

    #[allow(dead_code)]
    pub fn open_history_dialog(&mut self) {
        self.dialog = Some(Dialog::History);
    }

    pub fn delete_history_entry(&mut self, id: u64) {
        self.history.retain(|entry| entry.id != id);
    }

    /// Replay a history entry by restoring the captured request into the active draft.
    pub fn replay_history_entry(&mut self, id: u64) {
        let entry = match self.history.iter().find(|e| e.id == id) {
            Some(e) => e.clone(),
            None => return,
        };
        let Some(draft) = self.active_draft_mut() else {
            return;
        };
        if let Some(request) = entry.request {
            draft.method = MethodChoice::from_label(&request.method).unwrap_or_default();
            draft.url = TextEdit::new(request.url);
            draft.headers = draft::ui_rows(request.headers);
            draft.query_params = draft::ui_rows(request.query_params);
            draft.params = draft::ui_rows(request.params);
            draft.body_type = request.body_type;
            draft.body = TextEdit::new(request.body);
            if let Some(auth) = request.auth {
                draft.auth = AuthConfig::from_spec(&auth);
            }
            if let Some(description) = request.description {
                draft.description = TextEdit::new(description);
            }
            if let Some(tags) = request.tags {
                draft.tags = tags.into_iter().map(TextEdit::new).collect();
            }
            if let Some(tests_enabled) = request.tests_enabled {
                draft.tests_enabled = tests_enabled;
            }
            if let Some(tests) = request.tests {
                draft.tests = TextEdit::new(tests);
            }
            if let Some(variables) = request.response_variables {
                draft.response_variables = variables
                    .into_iter()
                    .map(|variable| {
                        ResponseVariable::new(variable.name, variable.source, variable.expression)
                    })
                    .collect();
                draft.variable_pickers = (0..draft.response_variables.len())
                    .map(|_| anomaly_rune_ui::PickerState::new())
                    .collect();
            }
        } else {
            // Legacy history entries without a captured request: restore method and URL only.
            draft.method = MethodChoice::from_label(&entry.method).unwrap_or_default();
            draft.url = TextEdit::new(entry.url);
        }
        draft.active_tab = RequestTab::Headers;
    }

    #[cfg(test)]
    pub fn generated_curl(&self) -> String {
        let Some(draft) = self.active_draft() else {
            return String::new();
        };
        let mut vars = self.active_environment_vars();
        vars.extend(draft.extracted_variables.iter().cloned());
        crate::curl::generate(&draft.to_spec(), &vars)
    }

    /// Imports a pasted cURL command as a new request in the active workspace and opens it.
    pub fn import_curl_request(&mut self, command: &str) -> Result<u64, String> {
        let parsed = crate::curl::parse(command)?;
        let name = crate::curl::request_name(&parsed);
        let spec = RequestSpec {
            name: name.clone(),
            method: parsed.method.unwrap_or_default(),
            url: parsed.url,
            headers: parsed.headers.into_iter().map(KvPair::from).collect(),
            query_params: parsed.query_params.into_iter().map(KvPair::from).collect(),
            body_type: parsed.body_type,
            body: parsed.body,
            params: parsed.form_params,
            ..RequestSpec::default()
        };
        let id = self.take_id();
        let waker = self.waker.clone();
        let mut draft = RequestDraft::new(&name, waker.clone());
        draft.apply_spec(spec, waker);
        let parent = self.selected_folder_id();
        let node = TreeNode::Request {
            id,
            name: draft.name.clone(),
            draft: Box::new(draft),
        };
        let _ = insert_node(&mut self.active_workspace_mut().tree, parent, node);
        self.open_request(id);
        Ok(id)
    }

    pub fn environment_options(&self) -> Vec<PickerOption> {
        let mut options = vec![PickerOption::new("none", "No environment")];
        options.extend(
            self.active_workspace()
                .environments
                .iter()
                .map(|env| PickerOption::new(env.id.to_string(), env.name.clone())),
        );
        options
    }
}

fn export_variable_rows_json(name: &str, rows: &[EnvVarRow]) -> String {
    let values: Vec<serde_json::Value> = rows
        .iter()
        .filter(|row| !row.name.text.trim().is_empty())
        .map(|row| {
            serde_json::json!({
                "key": row.name.text.trim(),
                "value": row.value.text,
                "enabled": true,
                "type": if row.is_secret { "secret" } else { "default" },
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "name": name,
        "values": values,
    }))
    .unwrap_or_else(|_| "{}".to_owned())
}

fn parse_variable_rows_json(text: &str) -> Result<(String, Vec<EnvVarRow>), String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| format!("Invalid environment JSON: {err}"))?;
    let name = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("Imported environment")
        .to_owned();
    let entries = value
        .get("values")
        .or_else(|| value.get("variables"))
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "Environment JSON must contain a 'values' array.".to_owned())?;
    let mut rows = Vec::new();
    for entry in entries {
        if entry.get("enabled").and_then(serde_json::Value::as_bool) == Some(false) {
            continue;
        }
        let key = entry
            .get("key")
            .or_else(|| entry.get("name"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        if key.is_empty() {
            continue;
        }
        let raw_value = entry
            .get("value")
            .map(|value| match value {
                serde_json::Value::String(text) => text.clone(),
                serde_json::Value::Null => String::new(),
                other => other.to_string(),
            })
            .unwrap_or_default();
        let secret = entry
            .get("type")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("secret"));
        let mut row = EnvVarRow::new(key, raw_value);
        row.is_secret = secret;
        rows.push(row);
    }
    Ok((name, rows))
}

fn cancel_subtree_drafts(node: &mut TreeNode) {
    match node {
        TreeNode::Request { draft, .. } => {
            draft.cancel.cancel();
            draft.clear_response();
        }
        TreeNode::Folder { children, .. } => {
            for child in children {
                cancel_subtree_drafts(child);
            }
        }
    }
}

impl Drop for PostmanState {
    fn drop(&mut self) {
        for workspace in &mut self.workspaces {
            for_each_draft_mut(&mut workspace.tree, &mut |draft| draft.clear_response());
        }
    }
}
