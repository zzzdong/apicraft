//! Sequential collection runner: executes every request in a folder (or a single request) in
//! order, sharing environment variables, extracted response variables, cookies and network
//! settings, and reports per-request status and test results.

use std::time::Instant;

use rune::{Latest, Tx};
use tokio_util::sync::CancellationToken;

use crate::state::draft::build_digest_retry;
use crate::state::http::{
    apply_set_cookies, execute_http, run_post_response_script, substitute_variables,
};
use crate::state::{
    AppSettings, AuthType, CookieJar, Dialog, PostmanState, RequestSpec, ResponseVariableSpec,
    TestResult, TreeNode,
};

/// Outcome of one request in a collection run.
#[derive(Clone, Debug, Default)]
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
    /// Cookie jar snapshot from before the run, used to detect deletions when merging.
    pub initial_cookies: CookieJar,
    /// Cookie jar produced by the run, merged back into the session when the run lands.
    pub cookies: CookieJar,
}

impl RunSummary {
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|result| result.passed()).count()
    }

    pub fn failed(&self) -> usize {
        self.results.len() - self.passed()
    }
}

/// Collects the request specs under `node` in document order (depth-first).
pub fn collect_node_specs(node: &TreeNode) -> Vec<(String, RequestSpec)> {
    let mut out = Vec::new();
    collect_specs(node, &mut out);
    out
}

fn collect_specs(node: &TreeNode, out: &mut Vec<(String, RequestSpec)>) {
    match node {
        TreeNode::Request { name, draft, .. } => out.push((name.clone(), draft.to_spec())),
        TreeNode::Folder { children, .. } => {
            for child in children {
                collect_specs(child, out);
            }
        }
    }
}

/// Runs `requests` sequentially with the supplied environment variables and cookie jar.
pub fn run_requests(
    requests: Vec<(String, RequestSpec)>,
    env_vars: Vec<(String, String)>,
    settings: AppSettings,
    mut cookie_jar: CookieJar,
    cancel: CancellationToken,
) -> RunSummary {
    let started = Instant::now();
    let initial_cookies = cookie_jar.clone();
    let mut vars = env_vars;
    let mut results = Vec::with_capacity(requests.len());
    for (name, spec) in requests {
        if cancel.is_cancelled() {
            break;
        }
        results.push(run_one(
            &name,
            &spec,
            &mut vars,
            &settings,
            &mut cookie_jar,
            cancel.clone(),
        ));
        if cancel.is_cancelled() {
            break;
        }
    }
    RunSummary {
        results,
        duration_ms: started.elapsed().as_millis() as u64,
        cancelled: cancel.is_cancelled(),
        initial_cookies,
        cookies: cookie_jar,
    }
}

fn run_one(
    name: &str,
    spec: &RequestSpec,
    vars: &mut Vec<(String, String)>,
    settings: &AppSettings,
    cookie_jar: &mut CookieJar,
    cancel: CancellationToken,
) -> RunResult {
    let started = Instant::now();
    let mut result = RunResult {
        name: name.to_owned(),
        method: spec.method.label().to_owned(),
        url: substitute_variables(spec.url.trim(), vars),
        ..RunResult::default()
    };

    let (compiled, _effects) = match spec.compile_with_effects(vars, None) {
        Ok(compiled) => compiled,
        Err(err) => {
            result.error = Some(err.message().to_owned());
            result.duration_ms = started.elapsed().as_millis() as u64;
            return result;
        }
    };
    result.url = compiled.url.clone();

    let mut outcome = execute_http(
        compiled.clone(),
        settings.clone(),
        cancel.clone(),
        Some(cookie_jar.clone()),
    );
    let mut first_cookies: Vec<(String, String)> = Vec::new();
    if let Ok(outcome_ref) = &outcome
        && outcome_ref.response.status == 401
        && spec.auth.auth_type == AuthType::DigestAuth
    {
        let username = substitute_variables(&spec.auth.username, vars);
        let password = substitute_variables(&spec.auth.password, vars);
        if let Some(retry) = (!username.is_empty() && !password.is_empty())
            .then(|| build_digest_retry(&compiled, outcome_ref, &username, &password))
            .flatten()
        {
            first_cookies = outcome_ref.set_cookies.clone();
            if let Some(path) = &outcome_ref.response.body_file {
                std::fs::remove_file(path).ok();
            }
            let mut retry_jar = cookie_jar.clone();
            apply_set_cookies(&mut retry_jar, &first_cookies);
            outcome = execute_http(retry, settings.clone(), cancel, Some(retry_jar)).map(
                |mut outcome| {
                    let mut cookies = first_cookies.clone();
                    cookies.extend(outcome.set_cookies);
                    outcome.set_cookies = cookies;
                    outcome
                },
            );
        }
    }

    match outcome {
        Ok(outcome) => {
            let response = outcome.response;
            apply_set_cookies(cookie_jar, &outcome.set_cookies);
            result.status = Some(response.status);
            result.final_url = response.final_url.clone();
            result.bytes_received = response.bytes_received;
            if spec.tests_enabled && !spec.tests.trim().is_empty() {
                result.tests = run_post_response_script(
                    &spec.tests,
                    response.status,
                    &response.reason,
                    &response.body_for_processing(),
                    &response.headers,
                );
            }
            for variable in &spec.response_variables {
                extract_into(variable, &response, vars);
            }
            if let Some(path) = &response.body_file {
                std::fs::remove_file(path).ok();
            }
        }
        Err(err) => {
            apply_set_cookies(cookie_jar, &first_cookies);
            result.error = Some(err);
        }
    }
    result.duration_ms = started.elapsed().as_millis() as u64;
    result
}

fn extract_into(
    spec: &ResponseVariableSpec,
    response: &crate::state::ResponseView,
    vars: &mut Vec<(String, String)>,
) {
    if let Some(value) = spec.extract(response) {
        vars.retain(|(name, _)| *name != spec.name);
        vars.push((spec.name.clone(), value));
    }
}

impl PostmanState {
    /// Starts running the node's requests asynchronously; results land in the runner dialog.
    pub fn run_node(&mut self, node_id: u64, tx: &mut Tx) {
        let Some(node) = crate::state::tree::find_node(&self.active_workspace().tree, node_id)
        else {
            return;
        };
        let title = format!("Run: {}", node.name());
        let requests = collect_node_specs(node);
        if requests.is_empty() {
            self.dialog = Some(Dialog::Message {
                title,
                body: "There are no requests in this item to run.".to_owned(),
            });
            tx.instant();
            return;
        }
        let env_vars = self.active_environment_vars();
        let settings = self.settings.clone();
        let cookie_jar = self.cookie_jar.clone();
        if let Some(previous) = &self.runner_cancel {
            previous.cancel();
        }
        let cancel = CancellationToken::new();
        self.runner_cancel = Some(cancel.clone());
        self.runner_running = true;
        self.runner_summary = None;
        self.dialog = Some(Dialog::Runner { title });
        self.runner_latest.request((), move |()| {
            run_requests(requests, env_vars, settings, cookie_jar, cancel)
        });
        tx.instant();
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
        self.runner_summary = Some(summary);
        true
    }
}

/// Type alias used by [`PostmanState`] for the in-flight run slot.
pub type RunnerLatest = Latest<RunSummary>;
