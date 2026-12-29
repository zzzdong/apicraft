//! Postman Collection v2.1 import: parses Postman collection JSON and converts
//! folders/requests into canonical [`RequestSpec`] values inserted into the active workspace.

use std::path::Path;

use serde::Deserialize;

use crate::state::{
    ApiKeyLocation, AuthSpec, AuthType, BodyType, EnvVarRow, Environment, KvPair, MethodChoice,
    PostmanState, RequestDraft, RequestSpec, RequestTab, ResponseVariableSpec, TreeNode, Workspace,
};

/// Accepts string, number, boolean or null values from Postman exports as text.
fn deserialize_lenient_text<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(text)) => text,
        Some(other) => other.to_string(),
    })
}

fn deserialize_lenient_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum StringOrList {
    String(String),
    List(Vec<String>),
}

impl Default for StringOrList {
    fn default() -> Self {
        Self::List(Vec::new())
    }
}

impl StringOrList {
    fn into_host(self) -> String {
        match self {
            Self::String(text) => text,
            Self::List(items) => items.join("."),
        }
    }

    fn into_path(self) -> String {
        match self {
            Self::String(text) => text,
            Self::List(items) => items.join("/"),
        }
    }
}

fn description_text(value: Option<serde_json::Value>) -> String {
    match value {
        Some(serde_json::Value::String(text)) => text,
        Some(serde_json::Value::Object(object)) => object
            .get("content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// A parsed Postman collection item (folder or request).
#[derive(Clone, Debug)]
pub enum PostmanItem {
    Folder(String, Vec<PostmanItem>),
    Request(Box<RequestSpec>),
}

/// Parsed Postman collection: nested items, name and collection-level variables.
#[derive(Clone, Debug)]
pub struct ParsedPostman {
    pub items: Vec<PostmanItem>,
    pub name: Option<String>,
    pub variables: Vec<(String, String)>,
}

/// Top-level Postman collection document (subset needed for import).
#[derive(Clone, Debug, Deserialize)]
struct PostmanCollection {
    info: PostmanInfo,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    item: Vec<PostmanItemRaw>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    variable: Vec<PostmanVariable>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanVariable {
    key: String,
    #[serde(default, deserialize_with = "deserialize_lenient_text")]
    value: String,
    #[serde(default)]
    disabled: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanInfo {
    name: Option<String>,
}

/// Raw item from Postman collection — can be a folder or a request.
#[derive(Clone, Debug, Deserialize)]
struct PostmanItemRaw {
    name: String,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    item: Vec<PostmanItemRaw>,
    #[serde(default)]
    request: Option<PostmanRequestRaw>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum PostmanRequestRaw {
    Object(Box<PostmanRequestObject>),
    Url(String),
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanRequestObject {
    method: Option<String>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    header: Vec<PostmanHeader>,
    url: Option<PostmanUrl>,
    #[serde(default)]
    body: Option<PostmanBody>,
    #[serde(default)]
    auth: Option<PostmanAuth>,
    #[serde(default)]
    description: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanHeader {
    key: String,
    #[serde(default, deserialize_with = "deserialize_lenient_text")]
    value: String,
    #[serde(default)]
    disabled: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum PostmanUrl {
    String(String),
    Object(PostmanUrlObject),
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanUrlObject {
    raw: Option<String>,
    #[serde(default)]
    host: StringOrList,
    #[serde(default)]
    path: StringOrList,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    query: Vec<PostmanQueryParam>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanQueryParam {
    key: String,
    #[serde(default, deserialize_with = "deserialize_lenient_text")]
    value: String,
    #[serde(default)]
    disabled: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanBody {
    mode: Option<String>,
    raw: Option<String>,
    #[serde(default)]
    options: Option<PostmanBodyOptions>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    urlencoded: Vec<PostmanKv>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    formdata: Vec<PostmanKv>,
}

#[derive(Clone, Debug, Deserialize, Default)]
struct PostmanBodyOptions {
    #[serde(default)]
    raw: Option<PostmanBodyRawOptions>,
}

#[derive(Clone, Debug, Deserialize, Default)]
struct PostmanBodyRawOptions {
    #[serde(default)]
    language: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanKv {
    key: String,
    #[serde(default, deserialize_with = "deserialize_lenient_text")]
    value: String,
    #[serde(default)]
    disabled: bool,
    #[serde(rename = "type", default)]
    field_type: Option<String>,
    #[serde(default)]
    src: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanAuth {
    #[serde(rename = "type")]
    auth_type: Option<String>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    basic: Vec<PostmanKv>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    bearer: Vec<PostmanKv>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    apikey: Vec<PostmanKv>,
    #[serde(default, deserialize_with = "deserialize_lenient_vec")]
    digest: Vec<PostmanKv>,
}

/// Parse a Postman Collection JSON document (collection variables become environment variables).
pub fn parse_postman_collection(text: &str) -> Result<ParsedPostman, String> {
    let collection: PostmanCollection = serde_json::from_str(text)
        .map_err(|err| format!("Invalid Postman collection JSON: {err}"))?;
    let items = convert_items(collection.item);
    if items.is_empty() {
        return Err("No items found in Postman collection.".to_owned());
    }
    let mut variables = Vec::new();
    for variable in collection.variable {
        if variable.disabled || variable.key.trim().is_empty() {
            continue;
        }
        variables.push((variable.key.trim().to_owned(), variable.value));
    }
    Ok(ParsedPostman {
        items,
        name: collection.info.name,
        variables,
    })
}

fn convert_items(raw_items: Vec<PostmanItemRaw>) -> Vec<PostmanItem> {
    raw_items.into_iter().filter_map(convert_item).collect()
}

/// Convert a raw Postman item into a parsed item (folder or request).
fn convert_item(raw: PostmanItemRaw) -> Option<PostmanItem> {
    match raw.request {
        Some(request) => Some(PostmanItem::Request(Box::new(convert_request(
            request, raw.name,
        )))),
        None => Some(PostmanItem::Folder(raw.name, convert_items(raw.item))),
    }
}

/// Convert a raw Postman request into a canonical request spec.
fn convert_request(raw: PostmanRequestRaw, name: String) -> RequestSpec {
    let (method, headers_raw, url, body, auth, description) = match raw {
        PostmanRequestRaw::Url(url) => (
            None,
            Vec::new(),
            Some(PostmanUrl::String(url)),
            None,
            None,
            None,
        ),
        PostmanRequestRaw::Object(obj) => (
            obj.method,
            obj.header,
            obj.url,
            obj.body,
            obj.auth,
            obj.description,
        ),
    };
    let method = method
        .and_then(|m| MethodChoice::from_label(&m))
        .unwrap_or(MethodChoice::Get);

    let (url, query_params) = match url {
        Some(PostmanUrl::String(s)) => {
            let (base, pairs) = crate::state::http::take_query_params_from_url(&s);
            let query_params = pairs
                .into_iter()
                .map(|(name, value)| KvPair::new(name, value))
                .collect();
            (base, query_params)
        }
        Some(PostmanUrl::Object(obj)) => {
            let structured: Vec<KvPair> = obj
                .query
                .iter()
                .filter(|q| !q.disabled)
                .map(|q| KvPair::new(q.key.clone(), q.value.clone()))
                .collect();
            let (mut base, mut query_params) = match &obj.raw {
                Some(raw) if !raw.is_empty() => {
                    let (base, pairs) = crate::state::http::take_query_params_from_url(raw);
                    (
                        base,
                        pairs
                            .into_iter()
                            .map(|(name, value)| KvPair::new(name, value))
                            .collect::<Vec<_>>(),
                    )
                }
                _ => (String::new(), Vec::new()),
            };
            if base.is_empty() {
                let host = obj.host.into_host();
                let path = obj.path.into_path();
                let path = if path.is_empty() {
                    "/".to_owned()
                } else if path.starts_with('/') {
                    path
                } else {
                    format!("/{path}")
                };
                base = format!("{host}{path}");
            }
            if !structured.is_empty() {
                query_params = structured;
            }
            (base, query_params)
        }
        None => (String::new(), Vec::new()),
    };

    let headers: Vec<KvPair> = headers_raw
        .iter()
        .filter(|h| !h.disabled)
        .map(|h| KvPair::new(h.key.clone(), h.value.clone()))
        .collect();

    let (body_type, body, params) = match body {
        Some(body) => match body.mode.as_deref() {
            Some("raw") => {
                let language = body
                    .options
                    .as_ref()
                    .and_then(|o| o.raw.as_ref())
                    .and_then(|r| r.language.as_deref());
                let body_type = match language.map(str::to_ascii_lowercase).as_deref() {
                    Some("json") => BodyType::Json,
                    Some("xml") => BodyType::Xml,
                    Some("html") => BodyType::Html,
                    Some("javascript") | Some("js") => BodyType::JavaScript,
                    Some(_) => BodyType::RawText,
                    None => {
                        let header_media_type = headers
                            .iter()
                            .find(|h| h.name.eq_ignore_ascii_case("content-type"))
                            .map(|h| h.value.to_ascii_lowercase());
                        match header_media_type.as_deref() {
                            Some(media) if media.contains("json") => BodyType::Json,
                            Some(media) if media.contains("xml") => BodyType::Xml,
                            Some(media) if media.contains("html") => BodyType::Html,
                            Some(media) if media.contains("javascript") => BodyType::JavaScript,
                            _ => BodyType::RawText,
                        }
                    }
                };
                (body_type, body.raw.unwrap_or_default(), Vec::new())
            }
            Some("urlencoded") => {
                let params = body
                    .urlencoded
                    .iter()
                    .filter(|p| !p.disabled)
                    .map(|p| KvPair::new(p.key.clone(), p.value.clone()))
                    .collect();
                (BodyType::UrlEncoded, String::new(), params)
            }
            Some("formdata") => {
                let params = body
                    .formdata
                    .iter()
                    .filter(|p| !p.disabled)
                    .map(|p| {
                        let mut row = KvPair::new(p.key.clone(), p.value.clone());
                        if p.field_type.as_deref() == Some("file") {
                            row.is_file = true;
                            let src = p.src.as_ref().and_then(|v| v.as_str());
                            row.file_path = src.map(Path::new).map(Path::to_path_buf);
                            row.file_name = Some(
                                src.and_then(|s| Path::new(s).file_name())
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.key.clone()),
                            );
                        }
                        row
                    })
                    .collect();
                (BodyType::MultipartForm, String::new(), params)
            }
            _ => (BodyType::None, String::new(), Vec::new()),
        },
        None => (BodyType::None, String::new(), Vec::new()),
    };

    RequestSpec {
        name,
        method,
        url,
        active_tab: RequestTab::Headers,
        headers,
        query_params,
        params,
        body_type,
        body,
        raw_content_type: String::new(),
        binary_file_path: None,
        binary_content_type: String::new(),
        graphql_variables: String::new(),
        description: description_text(description),
        tags: Vec::new(),
        auth: convert_auth(auth),
        auth_inherit: true,
        request_settings: crate::state::RequestSettings::default(),
        script_enabled: false,
        script: crate::state::DEFAULT_SCRIPT.to_owned(),
        tests_enabled: false,
        tests: crate::state::DEFAULT_TESTS.to_owned(),
        examples: Vec::new(),
        response_variables: Vec::<ResponseVariableSpec>::new(),
    }
}

/// Convert Postman auth to APICraft `AuthSpec`.
fn convert_auth(raw: Option<PostmanAuth>) -> AuthSpec {
    let Some(raw) = raw else {
        return AuthSpec::default();
    };
    let mut auth = AuthSpec::default();
    match raw.auth_type.as_deref() {
        Some("basic") => {
            auth.auth_type = AuthType::BasicAuth;
            for kv in &raw.basic {
                if kv.key.eq_ignore_ascii_case("user") || kv.key.eq_ignore_ascii_case("username") {
                    auth.username = kv.value.clone();
                } else if kv.key.eq_ignore_ascii_case("password") {
                    auth.password = kv.value.clone();
                }
            }
        }
        Some("bearer") => {
            auth.auth_type = AuthType::BearerToken;
            for kv in &raw.bearer {
                if kv.key.eq_ignore_ascii_case("token") {
                    auth.token = kv.value.clone();
                }
            }
        }
        Some("apikey") => {
            auth.auth_type = AuthType::ApiKey;
            for kv in &raw.apikey {
                if kv.key.eq_ignore_ascii_case("key") {
                    auth.api_key = kv.value.clone();
                } else if kv.key.eq_ignore_ascii_case("value") {
                    auth.api_key_value = kv.value.clone();
                } else if kv.key.eq_ignore_ascii_case("in") {
                    auth.api_key_location = if kv.value.eq_ignore_ascii_case("query") {
                        ApiKeyLocation::Query
                    } else {
                        ApiKeyLocation::Header
                    };
                }
            }
        }
        Some("digest") => {
            auth.auth_type = AuthType::DigestAuth;
            let entries = if raw.digest.is_empty() {
                &raw.basic
            } else {
                &raw.digest
            };
            for kv in entries {
                if kv.key.eq_ignore_ascii_case("user") || kv.key.eq_ignore_ascii_case("username") {
                    auth.username = kv.value.clone();
                } else if kv.key.eq_ignore_ascii_case("password") {
                    auth.password = kv.value.clone();
                }
            }
        }
        _ => {}
    }
    auth
}

/// Import parsed Postman items into the active workspace under a new top-level folder.
pub fn import_postman_items(
    s: &mut PostmanState,
    items: Vec<PostmanItem>,
    collection_name: Option<String>,
) -> u64 {
    let folder_name = collection_name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Imported from Postman".to_owned());
    let folder_id = s.take_id();
    let children = build_tree_nodes(s, items);
    let folder = {
        let mut folder = TreeNode::new_folder(folder_id, folder_name, true);
        if let TreeNode::Folder { children: slot, .. } = &mut folder {
            *slot = children;
        }
        folder
    };
    let _ = crate::state::tree::insert_node(&mut s.active_workspace_mut().tree, None, folder);
    folder_id
}

fn build_tree_nodes(s: &mut PostmanState, items: Vec<PostmanItem>) -> Vec<TreeNode> {
    let waker = s.waker.clone();
    items
        .into_iter()
        .map(|item| {
            let id = s.take_id();
            match item {
                PostmanItem::Folder(name, children) => {
                    let mut folder = TreeNode::new_folder(id, name, true);
                    if let TreeNode::Folder { children: slot, .. } = &mut folder {
                        *slot = build_tree_nodes(s, children);
                    }
                    folder
                }
                PostmanItem::Request(spec) => {
                    let mut draft = RequestDraft::new(&spec.name, waker.clone());
                    draft.apply_spec(*spec, waker.clone());
                    TreeNode::Request {
                        id,
                        name: draft.name.clone(),
                        draft: Box::new(draft),
                    }
                }
            }
        })
        .collect()
}

/// Imports a parsed Postman collection, creating an environment for collection variables.
pub fn import_parsed_postman(s: &mut PostmanState, parsed: ParsedPostman) -> (u64, String) {
    let ParsedPostman {
        items,
        name,
        variables,
    } = parsed;
    let display_name = name.clone().unwrap_or_default();
    let folder_id = import_postman_items(s, items, name.clone());
    if !variables.is_empty() {
        let env_id = s.take_id();
        let env_name = format!("{} variables", name.as_deref().unwrap_or("Postman").trim());
        let vars = variables
            .into_iter()
            .map(|(key, value)| EnvVarRow::new(key, value))
            .collect();
        s.active_workspace_mut().environments.push(Environment {
            id: env_id,
            name: env_name,
            vars,
        });
        s.active_environment_id = Some(env_id);
    }
    (folder_id, display_name)
}

/// Import a Postman Collection from a JSON string (pasted text or file contents).
pub fn import_postman_text(s: &mut PostmanState, text: &str) -> Result<(u64, String), String> {
    let parsed = parse_postman_collection(text)?;
    Ok(import_parsed_postman(s, parsed))
}

/// Exports a workspace as a Postman Collection v2.1 JSON document.
pub fn export_workspace_collection(workspace: &Workspace) -> Result<String, String> {
    let items: Vec<serde_json::Value> = workspace.tree.iter().map(export_node).collect::<Vec<_>>();
    let mut info = serde_json::Map::new();
    info.insert(
        "name".to_owned(),
        serde_json::Value::String(workspace.name.clone()),
    );
    info.insert(
        "schema".to_owned(),
        serde_json::Value::String(
            "https://schema.getpostman.com/json/collection/v2.1.0/collection.json".to_owned(),
        ),
    );
    let document = serde_json::json!({
        "info": serde_json::Value::Object(info),
        "item": items,
    });
    serde_json::to_string_pretty(&document).map_err(|err| err.to_string())
}

fn export_node(node: &TreeNode) -> serde_json::Value {
    match node {
        TreeNode::Folder { name, children, .. } => serde_json::json!({
            "name": name,
            "item": children.iter().map(export_node).collect::<Vec<_>>(),
        }),
        TreeNode::Request { name, draft, .. } => export_request(name, &draft.to_spec()),
    }
}

fn export_url(spec: &RequestSpec) -> serde_json::Value {
    let trimmed = spec.url.trim();
    let (_, inline_pairs) = crate::state::http::take_query_params_from_url(trimmed);
    let query: Vec<&KvPair> = spec.query_params.iter().filter(|p| p.is_named()).collect();
    let param_pairs: Vec<(String, String)> = query
        .iter()
        .map(|p| (p.name.trim().to_owned(), p.value.clone()))
        .collect();
    let raw = crate::state::http::append_query(trimmed, &param_pairs);
    let query_json: Vec<serde_json::Value> = inline_pairs
        .into_iter()
        .chain(param_pairs)
        .map(|(name, value)| {
            serde_json::json!({
                "key": name,
                "value": value,
            })
        })
        .collect();
    let mut url = serde_json::json!({
        "raw": raw,
        "query": query_json,
    });
    if let Some((_, rest)) = raw.split_once("://") {
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let host_port = authority
            .rsplit_once('@')
            .map(|(_, host_port)| host_port)
            .unwrap_or(authority);
        let (host, port) = if let Some(inner) = host_port.strip_prefix('[') {
            match inner.split_once(']') {
                Some((addr, tail)) => (
                    format!("[{addr}]"),
                    tail.strip_prefix(':').filter(|p| !p.is_empty()),
                ),
                None => (host_port.to_owned(), None),
            }
        } else if let Some((host, port)) = host_port.rsplit_once(':')
            && !host.contains(':')
            && !port.is_empty()
        {
            (host.to_owned(), Some(port))
        } else {
            (host_port.to_owned(), None)
        };
        if !host.is_empty() && !host.contains("{{") {
            url["host"] = if host.starts_with('[') {
                serde_json::json!([host])
            } else {
                serde_json::json!(host.split('.').collect::<Vec<_>>())
            };
        }
        if let Some(port) = port
            && !port.contains("{{")
        {
            url["port"] = serde_json::json!(port);
        }
        let path_part = rest[authority_end..]
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .trim_start_matches('/');
        if !path_part.is_empty() {
            let path = path_part
                .split('/')
                .filter(|segment| !segment.is_empty())
                .collect::<Vec<_>>();
            url["path"] = serde_json::json!(path);
        }
    }
    url
}

fn export_request(name: &str, spec: &RequestSpec) -> serde_json::Value {
    let headers: Vec<serde_json::Value> = spec
        .headers
        .iter()
        .filter(|h| h.is_named())
        .map(|h| {
            serde_json::json!({
                "key": h.name.trim(),
                "value": h.value,
                "type": "text",
            })
        })
        .collect();

    let mut request = serde_json::Map::new();
    request.insert(
        "method".to_owned(),
        serde_json::Value::String(spec.method.label().to_owned()),
    );
    request.insert("header".to_owned(), serde_json::Value::Array(headers));
    request.insert("url".to_owned(), export_url(spec));
    if !spec.description.trim().is_empty() {
        request.insert(
            "description".to_owned(),
            serde_json::Value::String(spec.description.clone()),
        );
    }
    if spec.body_sends() {
        let body = match spec.body_type {
            BodyType::Json
            | BodyType::Xml
            | BodyType::Html
            | BodyType::JavaScript
            | BodyType::RawText
            | BodyType::Graphql
            | BodyType::Binary
            | BodyType::None => {
                let language = match spec.body_type {
                    BodyType::Json => "json",
                    BodyType::Xml => "xml",
                    BodyType::Html => "html",
                    BodyType::JavaScript => "javascript",
                    _ => "text",
                };
                serde_json::json!({
                    "mode": "raw",
                    "raw": spec.body,
                    "options": { "raw": { "language": language } },
                })
            }
            BodyType::UrlEncoded => {
                let urlencoded: Vec<serde_json::Value> = spec
                    .params
                    .iter()
                    .filter(|p| p.is_named())
                    .map(|p| {
                        serde_json::json!({
                            "key": p.name.trim(),
                            "value": p.value,
                            "type": "text",
                        })
                    })
                    .collect();
                serde_json::json!({ "mode": "urlencoded", "urlencoded": urlencoded })
            }
            BodyType::MultipartForm => {
                let formdata: Vec<serde_json::Value> = spec
                    .params
                    .iter()
                    .filter(|p| p.is_named())
                    .map(|p| {
                        if p.is_file {
                            serde_json::json!({
                                "key": p.name.trim(),
                                "type": "file",
                                "src": p.file_path.as_ref().map(|path| path.to_string_lossy().to_string()).unwrap_or_default(),
                            })
                        } else {
                            serde_json::json!({
                                "key": p.name.trim(),
                                "value": p.value,
                                "type": "text",
                            })
                        }
                    })
                    .collect();
                serde_json::json!({ "mode": "formdata", "formdata": formdata })
            }
        };
        request.insert("body".to_owned(), body);
    }
    let auth = match spec.auth.auth_type {
        AuthType::None => None,
        AuthType::BasicAuth => Some(serde_json::json!({
            "type": "basic",
            "basic": [
                { "key": "username", "value": spec.auth.username, "type": "string" },
                { "key": "password", "value": spec.auth.password, "type": "string" },
            ],
        })),
        AuthType::BearerToken => Some(serde_json::json!({
            "type": "bearer",
            "bearer": [
                { "key": "token", "value": spec.auth.token, "type": "string" },
            ],
        })),
        AuthType::ApiKey => Some(serde_json::json!({
            "type": "apikey",
            "apikey": [
                { "key": "key", "value": spec.auth.api_key, "type": "string" },
                { "key": "value", "value": spec.auth.api_key_value, "type": "string" },
                { "key": "in", "value": match spec.auth.api_key_location { ApiKeyLocation::Query => "query", ApiKeyLocation::Header => "header" }, "type": "string" },
            ],
        })),
        AuthType::DigestAuth => Some(serde_json::json!({
            "type": "digest",
            "digest": [
                { "key": "username", "value": spec.auth.username, "type": "string" },
                { "key": "password", "value": spec.auth.password, "type": "string" },
            ],
        })),
        AuthType::OAuth2 => Some(serde_json::json!({
            "type": "bearer",
            "bearer": [
                { "key": "token", "value": spec.auth.oauth_access_token, "type": "string" },
            ],
        })),
        AuthType::AwsSigV4 => None,
    };
    if let Some(auth) = auth {
        request.insert("auth".to_owned(), auth);
    }
    serde_json::json!({
        "name": name,
        "request": serde_json::Value::Object(request),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_url_appends_encoded_query_before_fragment() {
        let mut draft = RequestDraft::new("Search", None);
        draft.url = rune::TextEdit::new("https://api.test/items#section");
        draft.query_params = vec![crate::state::HeaderRow::new("q", "a b&c")];
        let url = export_url(&draft.to_spec());
        assert_eq!(url["raw"], "https://api.test/items?q=a%20b%26c#section");
        assert_eq!(url["query"][0]["key"], "q");
        assert_eq!(url["query"][0]["value"], "a b&c");
        assert_eq!(url["path"], serde_json::json!(["items"]));
    }

    #[test]
    fn export_preserves_inline_url_query_parameters() {
        let mut draft = RequestDraft::new("Search", None);
        draft.url = rune::TextEdit::new("https://api.test/items?keep=1#frag");
        draft.query_params = vec![crate::state::HeaderRow::new("q", "a b")];
        let url = export_url(&draft.to_spec());
        assert_eq!(url["raw"], "https://api.test/items?keep=1&q=a%20b#frag");
        let keys: Vec<&str> = url["query"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, vec!["keep", "q"]);
    }

    #[test]
    fn export_url_handles_ipv6_hosts_and_ports() {
        let mut draft = RequestDraft::new("IPv6", None);
        draft.url = rune::TextEdit::new("http://[::1]:8080/api?x=1");
        let url = export_url(&draft.to_spec());
        assert_eq!(url["host"], serde_json::json!(["[::1]"]));
        assert_eq!(url["port"], "8080");
        assert_eq!(url["path"], serde_json::json!(["api"]));
    }

    #[test]
    fn parse_postman_accepts_string_url_parts_object_description_and_null_values() {
        let json = r#"
{
  "info": { "name": "Loose", "schema": "v2.1" },
  "item": [
    {
      "name": "Loose request",
      "request": {
        "method": "POST",
        "url": { "host": "api.example.com", "path": "/v1/loose" },
        "description": { "content": "Docs", "type": "text/plain" },
        "header": [
          { "key": "X-Empty", "value": null },
          { "key": "X-Num", "value": 7 }
        ],
        "body": {
          "mode": "urlencoded",
          "urlencoded": [
            { "key": "a", "value": null },
            { "key": "b", "value": true }
          ]
        }
      }
    }
  ]
}
"#;
        let parsed = parse_postman_collection(json).expect("lenient postman parse");
        let PostmanItem::Request(spec) = &parsed.items[0] else {
            panic!("expected request");
        };
        assert_eq!(spec.url, "api.example.com/v1/loose");
        assert_eq!(spec.description, "Docs");
        assert_eq!(spec.headers[0].value, "");
        assert_eq!(spec.headers[1].value, "7");
        assert_eq!(spec.body_type, BodyType::UrlEncoded);
        assert_eq!(spec.params[0].value, "");
        assert_eq!(spec.params[1].value, "true");
    }

    #[test]
    fn parse_postman_collection_basic() {
        let json = r#"
{
  "info": {
    "name": "My Collection",
    "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
  },
  "item": [
    {
      "name": "Get Users",
      "request": {
        "method": "GET",
        "url": {
          "raw": "https://api.example.com/v1/users",
          "host": ["api.example.com"],
          "path": ["v1", "users"]
        },
        "header": [
          { "key": "Accept", "value": "application/json" }
        ]
      }
    },
    {
      "name": "Create User",
      "request": {
        "method": "POST",
        "url": "https://api.example.com/v1/users",
        "header": [
          { "key": "Content-Type", "value": "application/json" }
        ],
        "body": {
          "mode": "raw",
          "raw": "{\"name\":\"john\"}"
        }
      }
    }
  ]
}
"#;
        let items = parse_postman_collection(json)
            .map(|parsed| parsed.items)
            .expect("parse postman collection");
        assert_eq!(items.len(), 2);

        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.name, "Get Users");
                assert_eq!(req.method, MethodChoice::Get);
                assert_eq!(req.url, "https://api.example.com/v1/users");
                assert_eq!(req.headers.len(), 1);
                assert_eq!(req.headers[0].name, "Accept");
                assert_eq!(req.headers[0].value, "application/json");
            }
            _ => panic!("expected request"),
        }

        match &items[1] {
            PostmanItem::Request(req) => {
                assert_eq!(req.name, "Create User");
                assert_eq!(req.method, MethodChoice::Post);
                assert_eq!(req.body_type, BodyType::Json);
                assert_eq!(req.body, "{\"name\":\"john\"}");
            }
            _ => panic!("expected request"),
        }
    }

    #[test]
    fn parse_postman_collection_with_folder() {
        let json = r#"
{
  "info": { "name": "Folder Test", "schema": "v2.1" },
  "item": [
    {
      "name": "Auth Folder",
      "item": [
        {
          "name": "Login",
          "request": {
            "method": "POST",
            "url": "https://api.example.com/login",
            "auth": {
              "type": "basic",
              "basic": [
                { "key": "user", "value": "admin" },
                { "key": "password", "value": "secret" }
              ]
            }
          }
        }
      ]
    }
  ]
}
"#;
        let items = parse_postman_collection(json)
            .map(|parsed| parsed.items)
            .expect("parse postman collection");
        assert_eq!(items.len(), 1);

        match &items[0] {
            PostmanItem::Folder(name, children) => {
                assert_eq!(name, "Auth Folder");
                assert_eq!(children.len(), 1);
                match &children[0] {
                    PostmanItem::Request(req) => {
                        assert_eq!(req.name, "Login");
                        assert_eq!(req.auth.auth_type, AuthType::BasicAuth);
                        assert_eq!(req.auth.username, "admin");
                        assert_eq!(req.auth.password, "secret");
                    }
                    _ => panic!("expected request"),
                }
            }
            _ => panic!("expected folder"),
        }
    }

    #[test]
    fn parse_postman_collection_empty_errors() {
        let json = r#"
{
  "info": { "name": "Empty", "schema": "v2.1" },
  "item": []
}
"#;
        let result = parse_postman_collection(json).map(|parsed| parsed.items);
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "No items found in Postman collection.");
    }

    #[test]
    fn parse_postman_bearer_auth() {
        let json = r#"
{
  "info": { "name": "Auth", "schema": "v2.1" },
  "item": [
    {
      "name": "API Call",
      "request": {
        "method": "GET",
        "url": "https://api.example.com/data",
        "auth": {
          "type": "bearer",
          "bearer": [
            { "key": "token", "value": "my-token-123" }
          ]
        }
      }
    }
  ]
}
"#;
        let items = parse_postman_collection(json)
            .map(|parsed| parsed.items)
            .expect("parse postman collection");
        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.auth.auth_type, AuthType::BearerToken);
                assert_eq!(req.auth.token, "my-token-123");
            }
            _ => panic!("expected request"),
        }
    }

    #[test]
    fn parse_postman_urlencoded_body() {
        let json = r#"
{
  "info": { "name": "Body Test", "schema": "v2.1" },
  "item": [
    {
      "name": "Form Submit",
      "request": {
        "method": "POST",
        "url": "https://api.example.com/submit",
        "body": {
          "mode": "urlencoded",
          "urlencoded": [
            { "key": "username", "value": "alice" },
            { "key": "city", "value": "New York" }
          ]
        }
      }
    }
  ]
}
"#;
        let items = parse_postman_collection(json)
            .map(|parsed| parsed.items)
            .expect("parse postman collection");
        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.body_type, BodyType::UrlEncoded);
                assert_eq!(req.body, "");
                assert_eq!(req.params.len(), 2);
                assert_eq!(req.params[0].name, "username");
                assert_eq!(req.params[0].value, "alice");
                assert_eq!(req.params[1].name, "city");
                assert_eq!(req.params[1].value, "New York");
            }
            _ => panic!("expected request"),
        }
    }

    #[test]
    fn parse_postman_formdata_files_and_standard_extra_fields() {
        let json = r#"
{
  "info": { "name": "Upload Test", "schema": "v2.1.0", "_postman_id": "abc" },
  "variable": [ { "key": "baseUrl", "value": "https://api.example.com" } ],
  "event": [ { "listen": "prerequest", "script": { "exec": [] } } ],
  "item": [
    {
      "name": "Upload",
      "response": [],
      "request": {
        "method": "POST",
        "url": { "raw": "{{baseUrl}}/upload", "host": ["{{baseUrl}}"], "path": ["upload"] },
        "body": {
          "mode": "formdata",
          "formdata": [
            { "key": "title", "value": "hello", "type": "text" },
            { "key": "avatar", "type": "file", "src": "/tmp/avatar.png" }
          ]
        }
      }
    }
  ]
}
"#;
        let items = parse_postman_collection(json)
            .map(|parsed| parsed.items)
            .expect("parse realistic postman collection");
        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.url, "{{baseUrl}}/upload");
                assert_eq!(req.body_type, BodyType::MultipartForm);
                assert_eq!(req.params.len(), 2);
                assert!(!req.params[0].is_file);
                assert_eq!(req.params[0].value, "hello");
                assert!(req.params[1].is_file);
                assert_eq!(req.params[1].file_name.as_deref(), Some("avatar.png"));
            }
            _ => panic!("expected request"),
        }
    }

    #[test]
    fn parse_postman_raw_body_language_maps_to_structured_body_types() {
        let json = r#"
{
  "info": { "name": "Bodies", "schema": "v2.1" },
  "item": [
    {
      "name": "Xml",
      "request": {
        "method": "POST",
        "url": "https://api.example.com/xml",
        "body": { "mode": "raw", "raw": "<a/>", "options": { "raw": { "language": "xml" } } }
      }
    },
    {
      "name": "Html",
      "request": {
        "method": "POST",
        "url": "https://api.example.com/html",
        "header": [{ "key": "Content-Type", "value": "text/html" }],
        "body": { "mode": "raw", "raw": "<p>hi</p>" }
      }
    },
    {
      "name": "Js",
      "request": {
        "method": "POST",
        "url": "https://api.example.com/js",
        "body": { "mode": "raw", "raw": "console.log(1);", "options": { "raw": { "language": "javascript" } } }
      }
    }
  ]
}
"#;
        let parsed = parse_postman_collection(json).expect("parse");
        let types: Vec<BodyType> = parsed
            .items
            .iter()
            .map(|item| match item {
                PostmanItem::Request(spec) => spec.body_type,
                PostmanItem::Folder(_, _) => unreachable!(),
            })
            .collect();
        assert_eq!(
            types,
            vec![BodyType::Xml, BodyType::Html, BodyType::JavaScript]
        );
    }
}
