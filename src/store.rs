//! Versioned JSON persistence for application state and workspace import/export.

use std::fs;
use std::path::{Path, PathBuf};

use rune::Waker;
use serde::{Deserialize, Serialize};

use crate::state::{
    AppSettings, AuthSpec, BodyType, CookieJar, EnvVarRow, Environment, KvPair, MethodChoice,
    PostmanState, RequestDraft, RequestHistoryEntry, RequestSettings, RequestSpec, RequestTab,
    ResponseVariableSource, ResponseVariableSpec, TreeNode, Workspace,
};

const STATE_VERSION: u32 = 1;

#[derive(Clone, Serialize, Deserialize)]
struct KvSnapshot {
    name: String,
    value: String,
    #[serde(default)]
    is_file: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_content_type: Option<String>,
    #[serde(default)]
    is_secret: bool,
}

impl KvSnapshot {
    fn from_pair(pair: &KvPair) -> Self {
        Self {
            name: pair.name.clone(),
            value: pair.value.clone(),
            is_file: pair.is_file,
            file_path: pair
                .file_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            file_name: pair.file_name.clone(),
            file_content_type: pair.file_content_type.clone(),
            is_secret: pair.is_secret,
        }
    }

    fn into_pair(self) -> KvPair {
        KvPair {
            name: self.name,
            value: self.value,
            is_file: self.is_file,
            file_path: self.file_path.map(PathBuf::from),
            file_name: self.file_name,
            file_content_type: self.file_content_type,
            is_secret: self.is_secret,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ResponseVariableSnapshot {
    name: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    expression: String,
}

#[derive(Serialize, Deserialize)]
struct RequestSnapshot {
    name: String,
    method: String,
    url: String,
    active_tab: String,
    headers: Vec<KvSnapshot>,
    body: String,
    #[serde(default)]
    query_params: Vec<KvSnapshot>,
    #[serde(default)]
    params: Vec<KvSnapshot>,
    #[serde(default)]
    body_type: String,
    #[serde(default)]
    raw_content_type: String,
    #[serde(default)]
    binary_file_path: Option<String>,
    #[serde(default)]
    binary_content_type: String,
    #[serde(default)]
    graphql_variables: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    auth: AuthSpec,
    #[serde(default = "default_true")]
    auth_inherit: bool,
    #[serde(default)]
    request_settings: RequestSettings,
    #[serde(default)]
    script_enabled: bool,
    #[serde(default)]
    script: String,
    #[serde(default)]
    tests_enabled: bool,
    #[serde(default)]
    tests: String,
    #[serde(default)]
    examples: Vec<crate::state::SavedExample>,
    #[serde(default)]
    response_variables: Vec<ResponseVariableSnapshot>,
}

fn default_true() -> bool {
    true
}

impl RequestSnapshot {
    fn from_spec(spec: &RequestSpec) -> Self {
        Self {
            name: spec.name.clone(),
            method: spec.method.id().to_owned(),
            url: spec.url.clone(),
            active_tab: match spec.active_tab {
                RequestTab::Headers => "headers",
                RequestTab::Body => "body",
                RequestTab::Script => "script",
                RequestTab::Params => "params",
                RequestTab::Auth => "auth",
                RequestTab::Tests => "tests",
                RequestTab::Variables => "variables",
                RequestTab::Description => "description",
                RequestTab::Settings => "settings",
            }
            .to_owned(),
            headers: spec.headers.iter().map(KvSnapshot::from_pair).collect(),
            query_params: spec
                .query_params
                .iter()
                .map(KvSnapshot::from_pair)
                .collect(),
            params: spec.params.iter().map(KvSnapshot::from_pair).collect(),
            body_type: spec.body_type.id().to_owned(),
            raw_content_type: spec.raw_content_type.clone(),
            binary_file_path: spec
                .binary_file_path
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()),
            binary_content_type: spec.binary_content_type.clone(),
            graphql_variables: spec.graphql_variables.clone(),
            description: spec.description.clone(),
            tags: spec.tags.clone(),
            auth: spec.auth.clone(),
            auth_inherit: spec.auth_inherit,
            request_settings: spec.request_settings.clone(),
            body: spec.body.clone(),
            script_enabled: spec.script_enabled,
            script: spec.script.clone(),
            tests_enabled: spec.tests_enabled,
            tests: spec.tests.clone(),
            examples: spec.examples.clone(),
            response_variables: spec
                .response_variables
                .iter()
                .map(|v| ResponseVariableSnapshot {
                    name: v.name.clone(),
                    source: match v.source {
                        ResponseVariableSource::JsonPath => "jsonpath",
                        ResponseVariableSource::Regex => "regex",
                        ResponseVariableSource::Header => "header",
                    }
                    .to_owned(),
                    expression: v.expression.clone(),
                })
                .collect(),
        }
    }

    fn into_spec(self) -> RequestSpec {
        let body_type = BodyType::from_id(&self.body_type);
        let form_body = matches!(body_type, BodyType::UrlEncoded | BodyType::MultipartForm);
        // Legacy state files shared `params` between the Params and Body KV tabs.
        let migrate_legacy_query =
            self.query_params.is_empty() && !self.params.is_empty() && !form_body;
        let query_params = if migrate_legacy_query {
            self.params
                .iter()
                .cloned()
                .map(KvSnapshot::into_pair)
                .collect()
        } else {
            ui_pairs(self.query_params)
        };
        let params = if migrate_legacy_query {
            vec![KvPair::new("", "")]
        } else {
            ui_pairs(self.params)
        };
        RequestSpec {
            name: self.name,
            method: MethodChoice::from_id(&self.method),
            url: self.url,
            active_tab: match self.active_tab.as_str() {
                "body" => RequestTab::Body,
                "script" => RequestTab::Script,
                "params" => RequestTab::Params,
                "auth" => RequestTab::Auth,
                "tests" => RequestTab::Tests,
                "variables" => RequestTab::Variables,
                "description" => RequestTab::Description,
                "settings" => RequestTab::Settings,
                _ => RequestTab::Headers,
            },
            headers: ui_pairs(self.headers),
            query_params,
            params,
            body_type,
            body: self.body,
            raw_content_type: self.raw_content_type,
            binary_file_path: self.binary_file_path.map(PathBuf::from),
            binary_content_type: self.binary_content_type,
            graphql_variables: self.graphql_variables,
            description: self.description,
            tags: self.tags,
            auth: self.auth,
            auth_inherit: self.auth_inherit,
            request_settings: self.request_settings,
            script_enabled: self.script_enabled,
            script: self.script,
            tests_enabled: self.tests_enabled,
            tests: self.tests,
            examples: self.examples,
            response_variables: self
                .response_variables
                .into_iter()
                .map(|v| ResponseVariableSpec {
                    name: v.name,
                    source: match v.source.as_str() {
                        "regex" => ResponseVariableSource::Regex,
                        "header" => ResponseVariableSource::Header,
                        _ => ResponseVariableSource::JsonPath,
                    },
                    expression: v.expression,
                })
                .collect(),
        }
    }
}

fn ui_pairs(snaps: Vec<KvSnapshot>) -> Vec<KvPair> {
    let mut pairs: Vec<KvPair> = snaps.into_iter().map(KvSnapshot::into_pair).collect();
    if pairs.is_empty() {
        pairs.push(KvPair::new("", ""));
    }
    pairs
}

#[derive(Serialize, Deserialize)]
struct TreeNodeSnapshot {
    id: u64,
    name: String,
    #[serde(rename = "type")]
    node_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expanded: Option<bool>,
    #[serde(default)]
    children: Vec<TreeNodeSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft: Option<RequestSnapshot>,
    #[serde(default)]
    variables: Vec<KvSnapshot>,
    #[serde(default)]
    pre_script: String,
    #[serde(default)]
    test_script: String,
    #[serde(default)]
    auth: AuthSpec,
}

fn rows_to_snapshots(rows: &[EnvVarRow]) -> Vec<KvSnapshot> {
    rows.iter()
        .map(|row| KvSnapshot::from_pair(&row.to_pair()))
        .collect()
}

fn snapshots_to_rows(snaps: Vec<KvSnapshot>) -> Vec<EnvVarRow> {
    snaps
        .into_iter()
        .map(KvSnapshot::into_pair)
        .map(EnvVarRow::from)
        .collect()
}

impl TreeNodeSnapshot {
    fn from_node(node: &TreeNode) -> Self {
        match node {
            TreeNode::Folder {
                id,
                name,
                expanded,
                children,
                variables,
                pre_script,
                test_script,
                auth,
            } => Self {
                id: *id,
                name: name.clone(),
                node_type: "folder".to_owned(),
                expanded: Some(*expanded),
                children: children.iter().map(Self::from_node).collect(),
                draft: None,
                variables: rows_to_snapshots(variables),
                pre_script: pre_script.text.clone(),
                test_script: test_script.text.clone(),
                auth: auth.to_spec(),
            },
            TreeNode::Request { id, name, draft } => Self {
                id: *id,
                name: name.clone(),
                node_type: "request".to_owned(),
                expanded: None,
                children: Vec::new(),
                draft: Some(RequestSnapshot::from_spec(&draft.to_spec())),
                variables: Vec::new(),
                pre_script: String::new(),
                test_script: String::new(),
                auth: AuthSpec::default(),
            },
        }
    }

    fn into_node(self, waker: Option<Waker>) -> Result<TreeNode, String> {
        if self.node_type == "folder" {
            let children = self
                .children
                .into_iter()
                .map(|child| child.into_node(waker.clone()))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(TreeNode::Folder {
                id: self.id,
                name: self.name,
                expanded: self.expanded.unwrap_or(true),
                children,
                variables: snapshots_to_rows(self.variables),
                pre_script: rune::TextEdit::new(self.pre_script),
                test_script: rune::TextEdit::new(self.test_script),
                auth: crate::state::AuthConfig::from_spec(&self.auth),
            });
        }
        let snap = self
            .draft
            .ok_or_else(|| format!("Request node '{}' has no draft data", self.name))?;
        let mut draft = RequestDraft::new(snap.name.clone(), waker.clone());
        draft.apply_spec(snap.into_spec(), waker);
        Ok(TreeNode::Request {
            id: self.id,
            name: self.name,
            draft: Box::new(draft),
        })
    }

    fn remap_ids(&mut self, next_id: &mut u64) {
        self.id = *next_id;
        *next_id += 1;
        for child in &mut self.children {
            child.remap_ids(next_id);
        }
    }
}

#[derive(Serialize, Deserialize)]
struct EnvironmentSnapshot {
    id: u64,
    name: String,
    vars: Vec<KvSnapshot>,
}

#[derive(Serialize, Deserialize)]
struct WorkspaceSnapshot {
    id: u64,
    name: String,
    tree: Vec<TreeNodeSnapshot>,
    #[serde(default)]
    environments: Vec<EnvironmentSnapshot>,
    #[serde(default)]
    variables: Vec<KvSnapshot>,
    #[serde(default)]
    pre_script: String,
    #[serde(default)]
    test_script: String,
    #[serde(default)]
    auth: AuthSpec,
}

impl WorkspaceSnapshot {
    fn from_workspace(ws: &Workspace) -> Self {
        Self {
            id: ws.id,
            name: ws.name.clone(),
            tree: ws.tree.iter().map(TreeNodeSnapshot::from_node).collect(),
            environments: ws
                .environments
                .iter()
                .map(|env| EnvironmentSnapshot {
                    id: env.id,
                    name: env.name.clone(),
                    vars: rows_to_snapshots(&env.vars),
                })
                .collect(),
            variables: rows_to_snapshots(&ws.variables),
            pre_script: ws.pre_script.text.clone(),
            test_script: ws.test_script.text.clone(),
            auth: ws.auth.to_spec(),
        }
    }

    fn into_workspace(self, waker: Option<Waker>) -> Result<Workspace, String> {
        let tree = self
            .tree
            .into_iter()
            .map(|node| node.into_node(waker.clone()))
            .collect::<Result<Vec<_>, _>>()?;
        let environments = self
            .environments
            .into_iter()
            .map(|env| Environment {
                id: env.id,
                name: env.name,
                vars: snapshots_to_rows(env.vars),
            })
            .collect();
        Ok(Workspace {
            id: self.id,
            name: self.name,
            tree,
            environments,
            variables: snapshots_to_rows(self.variables),
            pre_script: rune::TextEdit::new(self.pre_script),
            test_script: rune::TextEdit::new(self.test_script),
            auth: crate::state::AuthConfig::from_spec(&self.auth),
        })
    }

    /// Assigns fresh IDs to the workspace, every tree node and every environment.
    fn with_fresh_ids(
        mut self,
        next_id: &mut u64,
        waker: Option<Waker>,
    ) -> Result<Workspace, String> {
        self.id = *next_id;
        *next_id += 1;
        for node in &mut self.tree {
            node.remap_ids(next_id);
        }
        for env in &mut self.environments {
            env.id = *next_id;
            *next_id += 1;
        }
        self.into_workspace(waker)
    }
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    settings: AppSettings,
    active_workspace_id: u64,
    active_environment_id: Option<u64>,
    workspaces: Vec<WorkspaceSnapshot>,
    #[serde(default)]
    globals: Vec<KvSnapshot>,
    #[serde(default)]
    cookie_jar: CookieJar,
    #[serde(default)]
    history: Vec<RequestHistoryEntry>,
    #[serde(default)]
    next_history_id: u64,
}

#[derive(Serialize, Deserialize)]
struct WorkspaceFile {
    version: u32,
    workspace: WorkspaceSnapshot,
}

/// Default user data directory. Can be overridden with `APICRAFT_DATA` for isolated profiles.
pub fn default_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("APICRAFT_DATA") {
        return Some(PathBuf::from(dir));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join("APICraft"));
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".apicraft"))
}

pub fn state_file(dir: &Path) -> PathBuf {
    dir.join("state.json")
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let parsed = serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(Some(parsed))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, text).map_err(|err| format!("{}: {err}", temp.display()))?;
    fs::rename(&temp, path).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(())
}

impl PostmanState {
    fn snapshot(&self) -> StateFile {
        StateFile {
            version: STATE_VERSION,
            settings: self.settings.clone(),
            active_workspace_id: self.active_workspace_id,
            active_environment_id: self.active_environment_id,
            workspaces: self
                .workspaces
                .iter()
                .map(WorkspaceSnapshot::from_workspace)
                .collect(),
            globals: rows_to_snapshots(&self.globals),
            cookie_jar: self.cookie_jar.clone(),
            history: self.history.clone(),
            next_history_id: self.next_history_id,
        }
    }

    fn restore(&mut self, file: StateFile) -> Result<(), String> {
        if file.version != STATE_VERSION {
            return Err(format!(
                "Unsupported state file version {} (expected {})",
                file.version, STATE_VERSION
            ));
        }
        let waker = self.waker.clone();
        let saved_workspace_id = file.active_workspace_id;
        let saved_environment_id = file.active_environment_id;
        let mut next_id = 1_u64;
        let mut workspaces = Vec::new();
        let mut workspace_ids = Vec::new();
        let mut environment_ids = Vec::new();
        for snap in file.workspaces {
            let old_workspace_id = snap.id;
            let mut ws = snap.into_workspace(waker.clone())?;
            ws.id = {
                let id = next_id;
                next_id += 1;
                id
            };
            workspace_ids.push((old_workspace_id, ws.id));
            for node in &mut ws.tree {
                renumber_ids(node, &mut next_id);
            }
            for env in &mut ws.environments {
                let old_env_id = env.id;
                env.id = {
                    let id = next_id;
                    next_id += 1;
                    id
                };
                environment_ids.push((old_env_id, env.id));
            }
            workspaces.push(ws);
        }
        if workspaces.is_empty() {
            return Err("State file contains no workspaces.".to_owned());
        }
        self.workspaces = workspaces;
        self.next_id = next_id;
        self.settings = file.settings;
        self.globals = snapshots_to_rows(file.globals);
        self.cookie_jar = file.cookie_jar;
        self.history = file.history;
        self.next_history_id = file
            .next_history_id
            .max(
                self.history
                    .iter()
                    .map(|entry| entry.id.saturating_add(1))
                    .max()
                    .unwrap_or(1),
            )
            .max(1);
        self.active_workspace_id = workspace_ids
            .iter()
            .find(|(old, _)| *old == saved_workspace_id)
            .map(|(_, new)| *new)
            .unwrap_or(self.workspaces[0].id);
        self.active_environment_id = saved_environment_id.and_then(|old| {
            environment_ids
                .iter()
                .find(|(saved, _)| *saved == old)
                .map(|(_, new)| *new)
        });
        self.selected_node = None;
        self.open_tabs.clear();
        self.dialog = None;
        self.close_context_menu();
        self.workspace_picker.close();
        self.environment_picker.close();
        if !self
            .workspaces
            .iter()
            .any(|ws| ws.id == self.active_workspace_id)
        {
            self.active_workspace_id = self.workspaces[0].id;
        }
        if !self
            .active_workspace()
            .environments
            .iter()
            .any(|env| Some(env.id) == self.active_environment_id)
        {
            self.active_environment_id = None;
        }
        let first = crate::state::tree::first_request_id(&self.active_workspace().tree);
        self.active_request_id = first.unwrap_or_else(|| self.create_blank_request());
        self.open_tabs.push(self.active_request_id);
        self.selected_node = Some(self.active_request_id);
        Ok(())
    }

    /// Loads the auto-saved state file. Returns `true` when a file was restored.
    pub fn load_from_disk(&mut self, path: &Path) -> Result<bool, String> {
        let Some(file) = read_json::<StateFile>(path)? else {
            self.last_saved = serde_json::to_string(&self.snapshot()).unwrap_or_default();
            return Ok(false);
        };
        self.restore(file)?;
        self.last_saved = serde_json::to_string(&self.snapshot()).unwrap_or_default();
        Ok(true)
    }

    /// Writes the current state to `path`.
    pub fn save_to_disk(&self, path: &Path) -> Result<(), String> {
        write_json(path, &self.snapshot())
    }

    /// Saves the current state immediately, bypassing the auto-save debounce.
    /// Returns `true` when a write occurred.
    pub fn save_now(&mut self) -> Result<bool, String> {
        let Some(dir) = self.data_dir.clone() else {
            return Ok(false);
        };
        let serialized = serde_json::to_string(&self.snapshot()).map_err(|err| err.to_string())?;
        if serialized == self.last_saved {
            return Ok(false);
        }
        self.save_to_disk(&state_file(&dir))?;
        self.last_saved = serialized;
        self.storage_error = None;
        Ok(true)
    }

    /// Debounced auto-save called from the app poll loop.
    pub fn maybe_auto_save(&mut self, now: f64) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        if now - self.last_save_check < 0.5 {
            return;
        }
        self.last_save_check = now;
        let Ok(serialized) = serde_json::to_string(&self.snapshot()) else {
            return;
        };
        if serialized == self.last_saved {
            return;
        }
        match self.save_to_disk(&state_file(&dir)) {
            Ok(()) => {
                self.last_saved = serialized;
                self.storage_error = None;
            }
            Err(err) => self.storage_error = Some(err),
        }
    }

    /// Serializes the active workspace for export.
    pub fn export_workspace_json(&self) -> Result<String, String> {
        let file = WorkspaceFile {
            version: STATE_VERSION,
            workspace: WorkspaceSnapshot::from_workspace(self.active_workspace()),
        };
        serde_json::to_string_pretty(&file).map_err(|err| err.to_string())
    }

    /// Imports a workspace JSON document with fresh IDs and activates it.
    pub fn import_workspace_json(&mut self, text: &str) -> Result<String, String> {
        let file: WorkspaceFile =
            serde_json::from_str(text).map_err(|err| format!("Invalid workspace file: {err}"))?;
        if file.version != STATE_VERSION {
            return Err(format!(
                "Unsupported workspace file version {} (expected {})",
                file.version, STATE_VERSION
            ));
        }
        let mut next_id = self.next_id;
        let waker = self.waker.clone();
        let workspace = file
            .workspace
            .with_fresh_ids(&mut next_id, waker)
            .map_err(|err| format!("Invalid workspace tree: {err}"))?;
        self.next_id = next_id;
        let name = workspace.name.clone();
        let id = workspace.id;
        self.workspaces.push(workspace);
        self.switch_workspace(id);
        Ok(name)
    }
}

fn renumber_ids(node: &mut TreeNode, next_id: &mut u64) {
    match node {
        TreeNode::Folder { id, children, .. } => {
            *id = *next_id;
            *next_id += 1;
            for child in children {
                renumber_ids(child, next_id);
            }
        }
        TreeNode::Request { id, .. } => {
            *id = *next_id;
            *next_id += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ResponseView;
    use anomaly_rune_ui::PickerState;
    use rune::TextEdit;

    #[test]
    fn state_roundtrip_preserves_requests_environments_and_settings() {
        let mut state = PostmanState::default();
        state.settings = AppSettings {
            proxy_mode: crate::state::ProxyMode::Custom,
            proxy_url: "http://127.0.0.1:8080".into(),
            no_proxy: "localhost".into(),
            ignore_ssl_errors: true,
            ..AppSettings::default()
        };
        let dir = std::env::temp_dir().join(format!("apicraft-store-{}", std::process::id()));
        let file = state_file(&dir);
        state.save_to_disk(&file).expect("save state");
        let mut loaded = PostmanState::default();
        assert!(loaded.load_from_disk(&file).expect("load state"));
        assert_eq!(loaded.settings, state.settings);
        assert_eq!(loaded.workspaces.len(), state.workspaces.len());
        assert_eq!(loaded.active_request_id, state.active_request_id);
        assert_eq!(
            loaded.active_draft().unwrap().url.text,
            state.active_draft().unwrap().url.text
        );
        assert_eq!(
            loaded.active_environment().unwrap().name,
            state.active_environment().unwrap().name
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn workspace_import_assigns_fresh_ids() {
        let mut state = PostmanState::default();
        let exported = state.export_workspace_json().expect("export");
        let old_ids: Vec<u64> = state
            .active_workspace()
            .tree
            .iter()
            .flat_map(|node| match node {
                TreeNode::Folder { id, children, .. } => std::iter::once(*id)
                    .chain(children.iter().map(|child| child.id()))
                    .collect::<Vec<_>>(),
                TreeNode::Request { id, .. } => vec![*id],
            })
            .collect();
        let imported = state.import_workspace_json(&exported).expect("import");
        assert_eq!(imported, "Default");
        assert_eq!(state.workspaces.len(), 2);
        let new_ids: Vec<u64> = state
            .active_workspace()
            .tree
            .iter()
            .flat_map(|node| match node {
                TreeNode::Folder { id, children, .. } => std::iter::once(*id)
                    .chain(children.iter().map(|child| child.id()))
                    .collect::<Vec<_>>(),
                TreeNode::Request { id, .. } => vec![*id],
            })
            .collect();
        assert!(new_ids.iter().all(|id| !old_ids.contains(id)));
    }

    #[test]
    fn response_state_is_not_persisted() {
        let mut state = PostmanState::default();
        if let Some(draft) = state.active_draft_mut() {
            draft.response = Some(ResponseView {
                status: 200,
                reason: "OK".into(),
                body: "secret response".into(),
                raw_body: Vec::new(),
                bytes_received: 15,
                body_file: None,
                headers: vec![],
                duration_ms: 0,
                test_results: vec![],
                final_url: None,
            });
        }
        let json = serde_json::to_string(&state.snapshot()).expect("serialize");
        assert!(!json.contains("secret response"));
    }

    #[test]
    fn state_roundtrip_preserves_tests_and_variable_pickers() {
        let mut state = PostmanState::default();
        {
            let draft = state.active_draft_mut().unwrap();
            draft.tests_enabled = true;
            draft.tests = TextEdit::new("expect(response.status).to.equal(200);");
            draft.active_tab = RequestTab::Description;
            draft.description = TextEdit::new("Invoice summary endpoint");
            draft.tags = vec![TextEdit::new("billing"), TextEdit::new("v1")];
            draft
                .response_variables
                .push(crate::state::ResponseVariable::new(
                    "token",
                    crate::state::ResponseVariableSource::JsonPath,
                    "$.token",
                ));
            draft.variable_pickers.push(PickerState::new());
        }
        let dir = std::env::temp_dir().join(format!("apicraft-store-vars-{}", std::process::id()));
        let file = state_file(&dir);
        state.save_to_disk(&file).expect("save state");
        let mut loaded = PostmanState::default();
        assert!(loaded.load_from_disk(&file).expect("load state"));
        let draft = loaded.active_draft().unwrap();
        assert!(draft.tests_enabled);
        assert_eq!(draft.tests.text, "expect(response.status).to.equal(200);");
        assert_eq!(draft.active_tab, RequestTab::Description);
        assert_eq!(draft.description.text, "Invoice summary endpoint");
        assert_eq!(
            draft
                .tags
                .iter()
                .map(|t| t.text.as_str())
                .collect::<Vec<_>>(),
            vec!["billing", "v1"]
        );
        assert_eq!(draft.response_variables.len(), 1);
        assert_eq!(
            draft.variable_pickers.len(),
            draft.response_variables.len(),
            "variable pickers are rebuilt so the variables panel cannot panic"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn state_roundtrip_preserves_cookies_and_history() {
        let mut state = PostmanState::default();
        state.cookie_jar.set_cookie(
            crate::state::Cookie::parse("sid=abc; Path=/", "http://example.com/").unwrap(),
        );
        state.history.push(crate::state::RequestHistoryEntry::new(
            7,
            "GET".to_owned(),
            "http://example.com/".to_owned(),
            200,
            "OK".to_owned(),
            5,
            "ok".to_owned(),
            vec![],
        ));
        state.next_history_id = 8;
        let dir =
            std::env::temp_dir().join(format!("apicraft-store-cookies-{}", std::process::id()));
        let file = state_file(&dir);
        state.save_to_disk(&file).expect("save state");
        let mut loaded = PostmanState::default();
        assert!(loaded.load_from_disk(&file).expect("load state"));
        assert_eq!(loaded.cookie_jar.cookies.len(), 1);
        assert_eq!(loaded.cookie_jar.cookies[0].name, "sid");
        assert_eq!(loaded.history.len(), 1);
        assert_eq!(loaded.history[0].url, "http://example.com/");
        assert_eq!(loaded.next_history_id, 8);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn legacy_state_without_cookies_or_history_still_loads() {
        let text = r#"{
            "version": 1,
            "settings": {"proxy_mode":"None","proxy_url":"","no_proxy":"","ignore_ssl_errors":false},
            "active_workspace_id": 1,
            "active_environment_id": null,
            "workspaces": [{
                "id": 1,
                "name": "Default",
                "tree": [],
                "environments": []
            }]
        }"#;
        let mut state = PostmanState::default();
        let parsed: StateFile = serde_json::from_str(text).expect("parse legacy state");
        state.restore(parsed).expect("restore legacy state");
        assert!(state.cookie_jar.cookies.is_empty());
        assert!(state.history.is_empty());
        assert_eq!(state.next_history_id, 1);
    }

    #[test]
    fn every_body_type_roundtrips_through_its_id() {
        for body_type in crate::state::BodyType::ALL {
            assert_eq!(
                crate::state::BodyType::from_id(body_type.id()),
                body_type,
                "body type id {} must roundtrip",
                body_type.id()
            );
        }
    }
}
