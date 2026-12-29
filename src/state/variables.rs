//! Variable scopes and precedence.
//!
//! Effective variable lookup order (lowest to highest): Global < Collection < Folder <
//! Environment < Local (extracted response variables, data-file rows and script-local values).

use serde::{Deserialize, Serialize};

use crate::state::{AuthSpec, EnvVarRow, TreeNode};

/// Folder/collection inherited configuration for one request.
#[derive(Clone, Debug, Default)]
pub struct RequestInheritance {
    pub folder_variables: Vec<(String, String)>,
    pub pre_scripts: Vec<(String, String)>,
    pub test_scripts: Vec<(String, String)>,
    pub auth: Option<AuthSpec>,
}

/// Walks the collection tree collecting inheritance for `request_id`.
pub(crate) fn resolve_inheritance(
    tree: &[TreeNode],
    collection_pre: &str,
    collection_test: &str,
    collection_auth: Option<AuthSpec>,
    request_id: u64,
) -> RequestInheritance {
    let mut folder_variables = Vec::new();
    let mut pre_scripts = Vec::new();
    let mut test_scripts = Vec::new();
    if !collection_pre.trim().is_empty() {
        pre_scripts.push((
            "Collection pre-request".to_owned(),
            collection_pre.to_owned(),
        ));
    }
    if !collection_test.trim().is_empty() {
        test_scripts.push(("Collection tests".to_owned(), collection_test.to_owned()));
    }
    let mut auth = collection_auth;
    fn walk(
        nodes: &[TreeNode],
        target: u64,
        folder_vars: &mut Vec<(String, String)>,
        pre: &mut Vec<(String, String)>,
        tests: &mut Vec<(String, String)>,
        auth: &mut Option<AuthSpec>,
    ) -> bool {
        for node in nodes {
            match node {
                TreeNode::Request { id, .. } => {
                    if *id == target {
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
                    auth: folder_auth,
                    ..
                } => {
                    let vars_len = folder_vars.len();
                    let pre_len = pre.len();
                    let test_len = tests.len();
                    let old_auth = auth.clone();
                    folder_vars.extend(rows_to_pairs(variables));
                    if !pre_script.text.trim().is_empty() {
                        pre.push((
                            format!("Folder '{name}' pre-request"),
                            pre_script.text.clone(),
                        ));
                    }
                    if !test_script.text.trim().is_empty() {
                        tests.push((format!("Folder '{name}' tests"), test_script.text.clone()));
                    }
                    if folder_auth.auth_type != crate::state::AuthType::None {
                        *auth = Some(folder_auth.to_spec());
                    }
                    let _ = id;
                    if walk(children, target, folder_vars, pre, tests, auth) {
                        return true;
                    }
                    folder_vars.truncate(vars_len);
                    pre.truncate(pre_len);
                    tests.truncate(test_len);
                    *auth = old_auth;
                }
            }
        }
        false
    }
    walk(
        tree,
        request_id,
        &mut folder_variables,
        &mut pre_scripts,
        &mut test_scripts,
        &mut auth,
    );
    RequestInheritance {
        folder_variables,
        pre_scripts,
        test_scripts,
        auth,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariableScope {
    Global,
    Collection,
    Folder,
    Environment,
    Local,
}

impl VariableScope {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Collection => "Collection",
            Self::Folder => "Folder",
            Self::Environment => "Environment",
            Self::Local => "Local",
        }
    }
}

/// One variable write (or deletion when `value` is `None`) produced by a script or runner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableMutation {
    pub scope: VariableScope,
    pub name: String,
    pub value: Option<String>,
}

impl VariableMutation {
    pub fn set(scope: VariableScope, name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            scope,
            name: name.into(),
            value: Some(value.into()),
        }
    }

    pub fn unset(scope: VariableScope, name: impl Into<String>) -> Self {
        Self {
            scope,
            name: name.into(),
            value: None,
        }
    }
}

/// Layered variable state used while compiling and running requests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableScopes {
    pub globals: Vec<(String, String)>,
    pub collection: Vec<(String, String)>,
    pub folder: Vec<(String, String)>,
    pub environment: Vec<(String, String)>,
    pub local: Vec<(String, String)>,
}

impl VariableScopes {
    #[allow(dead_code)]
    pub fn from_layers(
        globals: Vec<(String, String)>,
        collection: Vec<(String, String)>,
        folder: Vec<(String, String)>,
        environment: Vec<(String, String)>,
        local: Vec<(String, String)>,
    ) -> Self {
        Self {
            globals,
            collection,
            folder,
            environment,
            local,
        }
    }

    /// Builds scopes from a single effective variable list (used by legacy compile helpers).
    pub fn from_effective(vars: &[(String, String)]) -> Self {
        Self {
            environment: vars.to_vec(),
            ..Self::default()
        }
    }

    pub fn layer(&self, scope: VariableScope) -> &[(String, String)] {
        match scope {
            VariableScope::Global => &self.globals,
            VariableScope::Collection => &self.collection,
            VariableScope::Folder => &self.folder,
            VariableScope::Environment => &self.environment,
            VariableScope::Local => &self.local,
        }
    }

    fn layer_mut(&mut self, scope: VariableScope) -> &mut Vec<(String, String)> {
        match scope {
            VariableScope::Global => &mut self.globals,
            VariableScope::Collection => &mut self.collection,
            VariableScope::Folder => &mut self.folder,
            VariableScope::Environment => &mut self.environment,
            VariableScope::Local => &mut self.local,
        }
    }

    /// Resolves all scopes into one effective variable list (later layers win).
    pub fn merged(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for layer in [
            &self.globals,
            &self.collection,
            &self.folder,
            &self.environment,
            &self.local,
        ] {
            for (name, value) in layer {
                set_pair(&mut out, name, value.clone());
            }
        }
        out
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.local
            .iter()
            .rev()
            .chain(self.environment.iter().rev())
            .chain(self.folder.iter().rev())
            .chain(self.collection.iter().rev())
            .chain(self.globals.iter().rev())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn get_in(&self, scope: VariableScope, name: &str) -> Option<&str> {
        self.layer(scope)
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn set_in(&mut self, scope: VariableScope, name: &str, value: String) {
        set_pair(self.layer_mut(scope), name, value);
    }

    pub fn unset_in(&mut self, scope: VariableScope, name: &str) {
        self.layer_mut(scope).retain(|(key, _)| key != name);
    }

    /// Applies a list of script mutations to the scopes and returns them.
    #[allow(dead_code)]
    pub fn apply_mutations(&mut self, mutations: &[VariableMutation]) {
        for mutation in mutations {
            if let Some(value) = &mutation.value {
                self.set_in(mutation.scope, &mutation.name, value.clone());
            } else {
                self.unset_in(mutation.scope, &mutation.name);
            }
        }
    }
}

pub fn set_pair(list: &mut Vec<(String, String)>, name: &str, value: String) {
    if let Some(slot) = list.iter_mut().find(|(key, _)| key == name) {
        slot.1 = value;
    } else {
        list.push((name.to_owned(), value));
    }
}

/// Converts editable rows into `(name, value)` pairs, skipping blank names.
pub fn rows_to_pairs(rows: &[EnvVarRow]) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|row| {
            let name = row.name.text.trim();
            if name.is_empty() {
                return None;
            }
            Some((name.to_owned(), row.value.text.clone()))
        })
        .collect()
}

/// Finds all `{{name}}` placeholders in text, preserving first-seen order.
pub fn referenced_variables(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let key = after[..end].trim();
        if !key.is_empty() && !key.starts_with('$') && !out.iter().any(|seen| seen == key) {
            out.push(key.to_owned());
        }
        rest = &after[end + 2..];
    }
    out
}

/// Applies a mutation to editable variable rows (creates a row when setting a new name).
pub fn apply_mutation_to_rows(rows: &mut Vec<EnvVarRow>, mutation: &VariableMutation) {
    if let Some(value) = &mutation.value {
        if let Some(row) = rows
            .iter_mut()
            .find(|row| row.name.text.trim() == mutation.name)
        {
            row.value = rune::TextEdit::new(value.as_str());
        } else {
            rows.push(EnvVarRow::new(mutation.name.clone(), value.clone()));
        }
    } else {
        rows.retain(|row| row.name.text.trim() != mutation.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_is_global_collection_folder_environment_local() {
        let scopes = VariableScopes::from_layers(
            vec![("a".into(), "global".into()), ("b".into(), "global".into())],
            vec![
                ("b".into(), "collection".into()),
                ("c".into(), "collection".into()),
            ],
            vec![("c".into(), "folder".into()), ("d".into(), "folder".into())],
            vec![
                ("d".into(), "environment".into()),
                ("e".into(), "environment".into()),
            ],
            vec![("e".into(), "local".into()), ("f".into(), "local".into())],
        );
        let merged = scopes.merged();
        let find = |name: &str| {
            merged
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(find("a"), Some("global"));
        assert_eq!(find("b"), Some("collection"));
        assert_eq!(find("c"), Some("folder"));
        assert_eq!(find("d"), Some("environment"));
        assert_eq!(find("e"), Some("local"));
        assert_eq!(find("f"), Some("local"));
    }

    #[test]
    fn referenced_variables_skips_dynamic_and_duplicates() {
        assert_eq!(
            referenced_variables("{{base_url}}/x?t={{token}}&d={{$guid}}&again={{base_url}}"),
            vec!["base_url".to_owned(), "token".to_owned()]
        );
    }
}
