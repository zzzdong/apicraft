//! Sequential collection runner: executes requests in document order with inherited scripts,
//! variables and auth, supports iterations, data files, delays, retries, fail-fast, live
//! progress and JUnit/JSON/HTML report export.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use rune::{Latest, Tx};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::state::draft::build_digest_retry;
use crate::state::http::{
    ScriptRequestInfo, ScriptResponseInfo, apply_set_cookies, execute_http,
    run_post_response_script_with, substitute_variables,
};
use crate::state::variables::{RequestInheritance, set_pair};
use crate::state::{
    AppSettings, AuthSpec, AuthType, CookieJar, Dialog, PostmanState, RequestSpec, TestResult,
    TreeNode, VariableScope, VariableScopes, Workspace,
};

/// Configuration for one collection run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerConfig {
    pub iterations: u32,
    /// Optional CSV or JSON data file path.
    pub data_file: String,
    pub delay_ms: u64,
    pub fail_fast: bool,
    pub retries: u32,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            iterations: 1,
            data_file: String::new(),
            delay_ms: 0,
            fail_fast: false,
            retries: 0,
        }
    }
}

/// Outcome of one request in a collection run.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RunResult {
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    /// Resolved final URL (after redirects) when the request completed.
    pub final_url: Option<String>,
    pub duration_ms: u64,
    pub bytes_received: u64,
    pub tests: Vec<TestResult>,
    pub error: Option<String>,
    #[serde(default)]
    pub iteration: u32,
}

impl RunResult {
    pub fn passed(&self) -> bool {
        self.error.is_none() && self.tests.iter().all(|test| test.passed)
    }
}

/// Aggregate outcome of a collection run.
#[derive(Clone, Debug, Default)]
pub struct RunSummary {
    pub results: Vec<RunResult>,
    pub duration_ms: u64,
    pub cancelled: bool,
    pub iterations: u32,
    pub error: Option<String>,
    /// Cookie jar snapshot from before the run, used to detect deletions when merging.
    pub initial_cookies: CookieJar,
    /// Cookie jar produced by the run, merged back into the session when the run lands.
    pub cookies: CookieJar,
    pub initial_scopes: VariableScopes,
    /// Final working scopes (globals/collection/environment changes are merged back).
    pub scopes: VariableScopes,
}

impl RunSummary {
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|result| result.passed()).count()
    }

    pub fn failed(&self) -> usize {
        self.results.len() - self.passed()
    }
}

/// Shared live progress polled by the runner dialog while a run is in flight.
#[derive(Clone, Debug, Default)]
pub struct RunnerProgress {
    pub total: usize,
    pub completed: usize,
    pub running: bool,
    pub current: Option<String>,
    pub results: Vec<RunResult>,
}

/// One request prepared for execution with its inherited collection/folder configuration.
#[derive(Clone, Debug)]
pub struct RunRequest {
    pub name: String,
    pub spec: RequestSpec,
    pub inheritance: RequestInheritance,
}

#[derive(Clone)]
struct InheritedState {
    folder_variables: Vec<(String, String)>,
    pre_scripts: Vec<(String, String)>,
    test_scripts: Vec<(String, String)>,
    auth: Option<AuthSpec>,
}

impl InheritedState {
    fn from_workspace(workspace: &Workspace) -> Self {
        let mut pre_scripts = Vec::new();
        let mut test_scripts = Vec::new();
        if !workspace.pre_script.text.trim().is_empty() {
            pre_scripts.push((
                "Collection pre-request".to_owned(),
                workspace.pre_script.text.clone(),
            ));
        }
        if !workspace.test_script.text.trim().is_empty() {
            test_scripts.push((
                "Collection tests".to_owned(),
                workspace.test_script.text.clone(),
            ));
        }
        let auth = (workspace.auth.auth_type != AuthType::None).then(|| workspace.auth.to_spec());
        Self {
            folder_variables: Vec::new(),
            pre_scripts,
            test_scripts,
            auth,
        }
    }

    fn enter_folder(
        &self,
        name: &str,
        variables: &[crate::state::EnvVarRow],
        pre_script: &rune::TextEdit,
        test_script: &rune::TextEdit,
        auth: &crate::state::AuthConfig,
    ) -> Self {
        let mut next = self.clone();
        next.folder_variables
            .extend(crate::state::variables::rows_to_pairs(variables));
        if !pre_script.text.trim().is_empty() {
            next.pre_scripts.push((
                format!("Folder '{name}' pre-request"),
                pre_script.text.clone(),
            ));
        }
        if !test_script.text.trim().is_empty() {
            next.test_scripts
                .push((format!("Folder '{name}' tests"), test_script.text.clone()));
        }
        if auth.auth_type != AuthType::None {
            next.auth = Some(auth.to_spec());
        }
        next
    }

    fn inheritance(&self) -> RequestInheritance {
        RequestInheritance {
            folder_variables: self.folder_variables.clone(),
            pre_scripts: self.pre_scripts.clone(),
            test_scripts: self.test_scripts.clone(),
            auth: self.auth.clone(),
        }
    }
}

/// Collects the requests under `node` together with inherited collection/folder config.
pub fn collect_node_requests(workspace: &Workspace, node_id: u64) -> Vec<RunRequest> {
    let root = InheritedState::from_workspace(workspace);
    let mut out = Vec::new();
    fn collect_subtree(node: &TreeNode, state: &InheritedState, out: &mut Vec<RunRequest>) {
        match node {
            TreeNode::Request { name, draft, .. } => out.push(RunRequest {
                name: name.clone(),
                spec: draft.to_spec(),
                inheritance: state.inheritance(),
            }),
            TreeNode::Folder {
                name,
                children,
                variables,
                pre_script,
                test_script,
                auth,
                ..
            } => {
                let next = state.enter_folder(name, variables, pre_script, test_script, auth);
                for child in children {
                    collect_subtree(child, &next, out);
                }
            }
        }
    }
    fn find_node(
        nodes: &[TreeNode],
        target: u64,
        state: &InheritedState,
        out: &mut Vec<RunRequest>,
    ) -> bool {
        for node in nodes {
            match node {
                TreeNode::Request { id, .. } => {
                    if *id == target {
                        collect_subtree(node, state, out);
                        return true;
                    }
                }
                TreeNode::Folder {
                    id,
                    name,
                    children,
                    variables,
                    pre_script,
                    test_script,
                    auth,
                    ..
                } => {
                    let next = state.enter_folder(name, variables, pre_script, test_script, auth);
                    if *id == target {
                        collect_subtree(node, &next, out);
                        return true;
                    }
                    if find_node(children, target, &next, out) {
                        return true;
                    }
                }
            }
        }
        false
    }
    find_node(&workspace.tree, node_id, &root, &mut out);
    out
}

/// Backwards-compatible helper returning request names and specs without inheritance.
#[allow(dead_code)]
pub fn collect_node_specs(node: &TreeNode) -> Vec<(String, RequestSpec)> {
    let mut out = Vec::new();
    fn collect(node: &TreeNode, out: &mut Vec<(String, RequestSpec)>) {
        match node {
            TreeNode::Request { name, draft, .. } => out.push((name.clone(), draft.to_spec())),
            TreeNode::Folder { children, .. } => {
                for child in children {
                    collect(child, out);
                }
            }
        }
    }
    collect(node, &mut out);
    out
}

fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else if field.is_empty() {
                    in_quotes = true;
                } else {
                    field.push('"');
                }
            }
            ',' if !in_quotes => {
                record.push(std::mem::take(&mut field));
            }
            '\r' if !in_quotes => {}
            '\n' if !in_quotes => {
                record.push(std::mem::take(&mut field));
                if !(record.len() == 1 && record[0].is_empty()) {
                    records.push(std::mem::take(&mut record));
                }
            }
            other => field.push(other),
        }
    }
    if in_quotes {
        return Err("Unterminated quote in CSV data file".to_owned());
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

fn json_scalar(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn data_rows_from_file(path: &str) -> Result<Vec<Vec<(String, String)>>, String> {
    let path = path.trim();
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("Could not read data file '{path}': {err}"))?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|err| format!("Invalid JSON data file: {err}"))?;
        let objects: Vec<&serde_json::Value> = match &value {
            serde_json::Value::Array(items) => items.iter().collect(),
            serde_json::Value::Object(_) => vec![&value],
            _ => {
                return Err(
                    "JSON data file must be an array of objects or a single object".to_owned(),
                );
            }
        };
        let mut rows = Vec::new();
        for object in objects {
            let Some(map) = object.as_object() else {
                continue;
            };
            rows.push(
                map.iter()
                    .map(|(key, value)| (key.clone(), json_scalar(value)))
                    .collect(),
            );
        }
        return Ok(rows);
    }
    let records = parse_csv(&text)?;
    if records.is_empty() {
        return Ok(Vec::new());
    }
    let headers = records[0].clone();
    Ok(records
        .into_iter()
        .skip(1)
        .map(|row| {
            headers
                .iter()
                .enumerate()
                .map(|(index, header)| {
                    (
                        header.trim().to_owned(),
                        row.get(index).cloned().unwrap_or_default(),
                    )
                })
                .collect()
        })
        .collect())
}

/// Runs `requests` with layered variable scopes and the supplied configuration.
#[allow(clippy::too_many_arguments)]
pub fn run_requests(
    requests: Vec<RunRequest>,
    mut scopes: VariableScopes,
    settings: AppSettings,
    mut cookie_jar: CookieJar,
    config: RunnerConfig,
    progress: Arc<Mutex<RunnerProgress>>,
    cancel: CancellationToken,
    waker: Option<rune::Waker>,
) -> RunSummary {
    let started = Instant::now();
    let initial_cookies = cookie_jar.clone();
    let initial_scopes = scopes.clone();
    let data_rows = match data_rows_from_file(&config.data_file) {
        Ok(rows) => rows,
        Err(error) => {
            if let Ok(mut guard) = progress.lock() {
                guard.running = false;
            }
            return RunSummary {
                duration_ms: started.elapsed().as_millis() as u64,
                initial_cookies,
                cookies: cookie_jar,
                initial_scopes,
                scopes,
                error: Some(error),
                ..RunSummary::default()
            };
        }
    };
    let iterations = if data_rows.is_empty() {
        config.iterations.max(1)
    } else {
        data_rows.len() as u32
    };
    {
        let mut guard = progress.lock().unwrap_or_else(|err| err.into_inner());
        guard.total = iterations as usize * requests.len();
        guard.completed = 0;
        guard.results.clear();
        guard.running = true;
        guard.current = None;
    }
    let mut results = Vec::new();
    'outer: for iteration in 1..=iterations {
        if cancel.is_cancelled() {
            break;
        }
        if !data_rows.is_empty() {
            let row = &data_rows[(iteration as usize - 1) % data_rows.len()];
            for (name, value) in row {
                scopes.set_in(VariableScope::Local, name, value.clone());
            }
        }
        for request in &requests {
            if cancel.is_cancelled() {
                break 'outer;
            }
            {
                let mut guard = progress.lock().unwrap_or_else(|err| err.into_inner());
                guard.current = Some(format!("{} (iteration {iteration})", request.name));
            }
            let previous_folder = std::mem::replace(
                &mut scopes.folder,
                request.inheritance.folder_variables.clone(),
            );
            let mut result = run_one(
                &request.name,
                &request.spec,
                &request.inheritance,
                &mut scopes,
                &settings,
                &mut cookie_jar,
                cancel.clone(),
                &config,
            );
            scopes.folder = previous_folder;
            result.iteration = iteration;
            let failed = !result.passed();
            {
                let mut guard = progress.lock().unwrap_or_else(|err| err.into_inner());
                guard.completed += 1;
                guard.results.push(result.clone());
            }
            if let Some(wake) = &waker {
                wake();
            }
            results.push(result);
            if config.delay_ms > 0 && !cancel.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(config.delay_ms));
            }
            if failed && config.fail_fast {
                break 'outer;
            }
        }
    }
    {
        let mut guard = progress.lock().unwrap_or_else(|err| err.into_inner());
        guard.running = false;
        guard.current = None;
    }
    RunSummary {
        results,
        duration_ms: started.elapsed().as_millis() as u64,
        cancelled: cancel.is_cancelled(),
        iterations,
        error: None,
        initial_cookies,
        cookies: cookie_jar,
        initial_scopes,
        scopes,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_one(
    name: &str,
    spec: &RequestSpec,
    inheritance: &RequestInheritance,
    scopes: &mut VariableScopes,
    base_settings: &AppSettings,
    cookie_jar: &mut CookieJar,
    cancel: CancellationToken,
    config: &RunnerConfig,
) -> RunResult {
    let started = Instant::now();
    let mut spec = spec.clone();
    let settings = spec.request_settings.apply(base_settings);
    let retries = spec.request_settings.retries.max(config.retries);
    let mut result = RunResult {
        name: name.to_owned(),
        method: spec.method.label().to_owned(),
        url: substitute_variables(spec.url.trim(), &scopes.merged()),
        ..RunResult::default()
    };

    let mut inherited_auth = inheritance.auth.clone();
    if spec.auth.auth_type == AuthType::OAuth2 {
        if let Err(error) = crate::state::auth::ensure_oauth_token(&mut spec.auth, &settings) {
            result.error = Some(error);
            result.duration_ms = started.elapsed().as_millis() as u64;
            return result;
        }
    } else if spec.auth_inherit
        && spec.auth.auth_type == AuthType::None
        && let Some(auth) = inherited_auth.as_mut()
        && auth.auth_type == AuthType::OAuth2
        && let Err(error) = crate::state::auth::ensure_oauth_token(auth, &settings)
    {
        result.error = Some(error);
        result.duration_ms = started.elapsed().as_millis() as u64;
        return result;
    }

    let (compiled, _effects) = match spec.compile_with_context(
        scopes,
        &inheritance.pre_scripts,
        inherited_auth.as_ref(),
        None,
    ) {
        Ok((compiled, effects, _writes)) => (compiled, effects),
        Err(err) => {
            result.error = Some(err.message().to_owned());
            result.duration_ms = started.elapsed().as_millis() as u64;
            return result;
        }
    };
    result.url = compiled.url.clone();

    let effective_auth = spec.effective_auth(inherited_auth.as_ref());
    let vars = scopes.merged();
    let username = substitute_variables(&effective_auth.username, &vars);
    let password = substitute_variables(&effective_auth.password, &vars);
    let auth_type = effective_auth.auth_type;

    let attempts = retries.saturating_add(1);
    let mut outcome = Err("Request failed".to_owned());
    for attempt in 0..attempts {
        outcome = execute_http(
            compiled.clone(),
            settings.clone(),
            cancel.clone(),
            Some(cookie_jar.clone()),
        );
        let retry_plan = match &outcome {
            Ok(first)
                if first.response.status == 401
                    && auth_type == AuthType::DigestAuth
                    && !username.is_empty()
                    && !password.is_empty() =>
            {
                build_digest_retry(&compiled, first, &username, &password).map(|retry| {
                    (
                        retry,
                        first.set_cookies.clone(),
                        first.response.body_file.clone(),
                    )
                })
            }
            _ => None,
        };
        if let Some((retry, first_cookies, first_file)) = retry_plan {
            if let Some(path) = first_file {
                std::fs::remove_file(path).ok();
            }
            let mut retry_jar = cookie_jar.clone();
            apply_set_cookies(&mut retry_jar, &first_cookies);
            outcome = execute_http(retry, settings.clone(), cancel.clone(), Some(retry_jar)).map(
                |mut outcome| {
                    let mut cookies = first_cookies.clone();
                    cookies.extend(outcome.set_cookies);
                    outcome.set_cookies = cookies;
                    outcome
                },
            );
        }
        if outcome.is_ok() || cancel.is_cancelled() || attempt + 1 >= attempts {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    match outcome {
        Ok(outcome) => {
            let response = outcome.response;
            apply_set_cookies(cookie_jar, &outcome.set_cookies);
            result.status = Some(response.status);
            result.final_url = response.final_url.clone();
            result.bytes_received = response.bytes_received;

            let response_info = ScriptResponseInfo {
                status: response.status,
                reason: response.reason.clone(),
                body: response.body_for_processing(),
                headers: response.headers.clone(),
                duration_ms: response.duration_ms,
            };
            let request_info = ScriptRequestInfo {
                method: spec.method.label().to_owned(),
                url: compiled.url.clone(),
                headers: compiled.headers.clone(),
                body: String::from_utf8_lossy(&compiled.body).into_owned(),
            };
            let mut test_scripts = inheritance.test_scripts.clone();
            if spec.tests_enabled && !spec.tests.trim().is_empty() {
                test_scripts.push(("Request tests".to_owned(), spec.tests.clone()));
            }
            let mut tests = Vec::new();
            for (_label, source) in test_scripts {
                let (script_tests, updated, _writes, _logs) =
                    run_post_response_script_with(&source, scopes, &request_info, &response_info);
                *scopes = updated;
                tests.extend(script_tests);
            }
            result.tests = tests;
            for variable in &spec.response_variables {
                if let Some(value) = variable.extract(&response) {
                    set_pair(&mut scopes.local, &variable.name, value);
                }
            }
            if let Some(path) = &response.body_file {
                std::fs::remove_file(path).ok();
            }
        }
        Err(err) => {
            result.error = Some(err);
        }
    }
    result.duration_ms = started.elapsed().as_millis() as u64;
    result
}

fn merge_scope_rows(
    rows: &mut Vec<crate::state::EnvVarRow>,
    initial: &[(String, String)],
    final_values: &[(String, String)],
) {
    for (name, value) in final_values {
        let before = initial
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str());
        if before != Some(value.as_str()) {
            let mutation =
                crate::state::VariableMutation::set(VariableScope::Collection, name, value);
            crate::state::variables::apply_mutation_to_rows(rows, &mutation);
        }
    }
    for (name, _) in initial {
        if !final_values.iter().any(|(key, _)| key == name) {
            rows.retain(|row| row.name.text.trim() != name);
        }
    }
}

impl PostmanState {
    /// Starts running the node's requests asynchronously; results land in the runner dialog.
    pub fn run_node(&mut self, node_id: u64, tx: &mut Tx) {
        self.start_node_run(node_id);
        tx.instant();
    }

    /// Starts a collection run with the current `runner_config`.
    pub fn start_node_run(&mut self, node_id: u64) {
        let requests = collect_node_requests(self.active_workspace(), node_id);
        if requests.is_empty() {
            let title = crate::state::tree::find_node(&self.active_workspace().tree, node_id)
                .map(|node| format!("Run: {}", node.name()))
                .unwrap_or_else(|| "Run".to_owned());
            self.dialog = Some(Dialog::Message {
                title,
                body: "There are no requests in this item to run.".to_owned(),
            });
            return;
        }
        let title = crate::state::tree::find_node(&self.active_workspace().tree, node_id)
            .map(|node| format!("Run: {}", node.name()))
            .unwrap_or_else(|| "Run".to_owned());
        let scopes = VariableScopes {
            globals: self.global_variables(),
            collection: self.collection_variables(),
            folder: Vec::new(),
            environment: self.active_environment_vars(),
            local: Vec::new(),
        };
        let settings = self.settings.clone();
        let cookie_jar = self.cookie_jar.clone();
        let config = self.runner_config.clone();
        if let Some(previous) = &self.runner_cancel {
            previous.cancel();
        }
        let cancel = CancellationToken::new();
        self.runner_cancel = Some(cancel.clone());
        self.runner_running = true;
        self.runner_summary = None;
        let progress = Arc::new(Mutex::new(RunnerProgress {
            total: requests.len() * config.iterations.max(1) as usize,
            running: true,
            ..RunnerProgress::default()
        }));
        self.runner_progress = progress.clone();
        self.dialog = Some(Dialog::Runner { title });
        let waker = self.waker.clone();
        self.runner_latest.request((), move |()| {
            run_requests(
                requests, scopes, settings, cookie_jar, config, progress, cancel, waker,
            )
        });
    }

    /// Cancels the in-flight collection run; the summary lands as cancelled.
    pub fn cancel_runner(&mut self, tx: &mut Tx) {
        if let Some(token) = &self.runner_cancel {
            token.cancel();
        }
        tx.instant();
    }

    /// Lands a completed collection run into the single runner summary slot.
    pub(crate) fn poll_runner(&mut self) -> bool {
        let Some(summary) = self.runner_latest.take() else {
            return false;
        };
        self.runner_running = false;
        self.runner_cancel = None;
        // Drop cookies deleted during the run (e.g. Max-Age=0) before merging updates.
        let initial_cookies = summary.initial_cookies.cookies.clone();
        for removed in &initial_cookies {
            let still_present = summary.cookies.cookies.iter().any(|cookie| {
                cookie.name == removed.name
                    && cookie.domain == removed.domain
                    && cookie.path == removed.path
            });
            if !still_present {
                self.cookie_jar.cookies.retain(|cookie| {
                    !(cookie.name == removed.name
                        && cookie.domain == removed.domain
                        && cookie.path == removed.path)
                });
            }
        }
        for cookie in summary.cookies.cookies.clone() {
            self.cookie_jar.set_cookie(cookie);
        }
        // Merge persistent variable scopes (globals/collection/environment).
        merge_scope_rows(
            &mut self.globals,
            &summary.initial_scopes.globals,
            &summary.scopes.globals,
        );
        {
            let workspace = self.active_workspace_mut();
            merge_scope_rows(
                &mut workspace.variables,
                &summary.initial_scopes.collection,
                &summary.scopes.collection,
            );
        }
        if let Some(env_id) = self.active_environment_id
            && let Some(env) = self
                .active_workspace_mut()
                .environments
                .iter_mut()
                .find(|env| env.id == env_id)
        {
            merge_scope_rows(
                &mut env.vars,
                &summary.initial_scopes.environment,
                &summary.scopes.environment,
            );
        }
        self.runner_summary = Some(summary);
        true
    }
}

/// Type alias used by [`PostmanState`] for the in-flight run slot.
pub type RunnerLatest = Latest<RunSummary>;

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn html_escape(text: &str) -> String {
    xml_escape(text)
}

/// JUnit XML report for CI systems.
pub fn report_junit(summary: &RunSummary) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let failures = summary.failed();
    out.push_str(&format!(
        "<testsuites tests=\"{}\" failures=\"{}\" time=\"{:.3}\">\n",
        summary.results.len(),
        failures,
        summary.duration_ms as f64 / 1000.0
    ));
    out.push_str("<testsuite name=\"APICraft Collection Run\" ");
    out.push_str(&format!(
        "tests=\"{}\" failures=\"{}\" time=\"{:.3}\">\n",
        summary.results.len(),
        failures,
        summary.duration_ms as f64 / 1000.0
    ));
    for result in &summary.results {
        let classname = xml_escape(&format!("iteration.{}", result.iteration));
        let name = xml_escape(&format!("{} {}", result.method, result.name));
        let time = result.duration_ms as f64 / 1000.0;
        let failed = !result.passed();
        out.push_str(&format!(
            "  <testcase classname=\"{classname}\" name=\"{name}\" time=\"{time:.3}\""
        ));
        if !failed {
            out.push_str(" />\n");
        } else {
            out.push_str(">\n");
            let message = result
                .error
                .clone()
                .or_else(|| {
                    result.tests.iter().find(|test| !test.passed).map(|test| {
                        format!(
                            "{}: {}",
                            test.name,
                            test.error.clone().unwrap_or_else(|| "failed".to_owned())
                        )
                    })
                })
                .unwrap_or_else(|| "request failed".to_owned());
            out.push_str(&format!(
                "    <failure message=\"{}\">{}</failure>\n",
                xml_escape(&message),
                xml_escape(&format!(
                    "URL: {}\nStatus: {:?}\n{}",
                    result.url, result.status, message
                ))
            ));
            out.push_str("  </testcase>\n");
        }
    }
    out.push_str("</testsuite>\n</testsuites>\n");
    out
}

/// JSON report of all results and tests.
pub fn report_json(summary: &RunSummary) -> String {
    let document = serde_json::json!({
        "iterations": summary.iterations,
        "duration_ms": summary.duration_ms,
        "cancelled": summary.cancelled,
        "passed": summary.passed(),
        "failed": summary.failed(),
        "error": summary.error,
        "results": summary.results,
    });
    serde_json::to_string_pretty(&document).unwrap_or_else(|_| "{}".to_owned())
}

/// Self-contained HTML report.
pub fn report_html(summary: &RunSummary) -> String {
    let mut out = String::new();
    out.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">");
    out.push_str("<title>APICraft Run Report</title>");
    out.push_str("<style>body{font-family:system-ui,sans-serif;margin:24px;color:#222}table{border-collapse:collapse;width:100%;margin-top:16px}th,td{border:1px solid #ddd;padding:6px 8px;text-align:left;vertical-align:top}th{background:#f5f5f5}.pass{color:#137333}.fail{color:#b3261e}pre{margin:0;white-space:pre-wrap}</style></head><body>");
    out.push_str("<h1>APICraft Collection Run</h1>");
    out.push_str(&format!(
        "<p>{} requests &middot; {} passed &middot; {} failed &middot; {} ms &middot; {} iterations{}</p>",
        summary.results.len(),
        summary.passed(),
        summary.failed(),
        summary.duration_ms,
        summary.iterations,
        if summary.cancelled { " &middot; cancelled" } else { "" }
    ));
    if let Some(error) = &summary.error {
        out.push_str(&format!("<p class=\"fail\">{}</p>", html_escape(error)));
    }
    out.push_str("<table><thead><tr><th>#</th><th>Iteration</th><th>Method</th><th>Name</th><th>Status</th><th>Duration</th><th>Tests</th></tr></thead><tbody>");
    for (index, result) in summary.results.iter().enumerate() {
        let class = if result.passed() { "pass" } else { "fail" };
        let status = match result.status {
            Some(status) => status.to_string(),
            None => result.error.clone().unwrap_or_else(|| "error".to_owned()),
        };
        let tests = if result.tests.is_empty() {
            String::new()
        } else {
            result
                .tests
                .iter()
                .map(|test| {
                    format!(
                        "{} {} {}",
                        if test.passed { "PASS" } else { "FAIL" },
                        html_escape(&test.name),
                        test.error
                            .as_ref()
                            .map(|error| format!("({})", html_escape(error)))
                            .unwrap_or_default()
                    )
                })
                .collect::<Vec<_>>()
                .join("<br>")
        };
        out.push_str(&format!(
            "<tr class=\"{class}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{} ms</td><td>{tests}</td></tr>",
            index + 1,
            result.iteration,
            html_escape(&result.method),
            html_escape(&result.name),
            html_escape(&status),
            result.duration_ms
        ));
    }
    out.push_str("</tbody></table></body></html>");
    out
}
