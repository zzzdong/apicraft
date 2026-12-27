//! Postman Collection v2.1 import: parses Postman collection JSON and converts
//! folders/requests into canonical [`RequestSpec`] values inserted into the active workspace.

use std::path::Path;

use serde::Deserialize;

use crate::state::{
    ApiKeyLocation, AuthSpec, AuthType, BodyType, KvPair, MethodChoice, PostmanState, RequestDraft,
    RequestSpec, RequestTab, ResponseVariableSpec, TreeNode,
};

/// A parsed Postman collection item (folder or request).
#[derive(Clone, Debug)]
pub enum PostmanItem {
    Folder(String, Vec<PostmanItem>),
    Request(Box<RequestSpec>),
}

/// Top-level Postman collection document (subset needed for import).
#[derive(Clone, Debug, Deserialize)]
struct PostmanCollection {
    info: PostmanInfo,
    #[serde(default)]
    item: Vec<PostmanItemRaw>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanInfo {
    name: Option<String>,
}

/// Raw item from Postman collection — can be a folder or a request.
#[derive(Clone, Debug, Deserialize)]
struct PostmanItemRaw {
    name: String,
    #[serde(default)]
    item: Option<Vec<PostmanItemRaw>>,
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
    #[serde(default)]
    header: Vec<PostmanHeader>,
    url: Option<PostmanUrl>,
    #[serde(default)]
    body: Option<PostmanBody>,
    #[serde(default)]
    auth: Option<PostmanAuth>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanHeader {
    key: String,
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
    host: Vec<String>,
    #[serde(default)]
    path: Vec<String>,
    #[serde(default)]
    query: Vec<PostmanQueryParam>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanQueryParam {
    key: String,
    value: String,
    #[serde(default)]
    disabled: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanBody {
    mode: Option<String>,
    raw: Option<String>,
    #[serde(default)]
    urlencoded: Vec<PostmanKv>,
    #[serde(default)]
    formdata: Vec<PostmanKv>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanKv {
    key: String,
    #[serde(default)]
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
    #[serde(default)]
    basic: Vec<PostmanKv>,
    #[serde(default)]
    bearer: Vec<PostmanKv>,
    #[serde(default)]
    apikey: Vec<PostmanKv>,
}

/// Parse a Postman Collection JSON document and return its items plus the collection name.
pub fn parse_postman_collection_with_name(
    text: &str,
) -> Result<(Vec<PostmanItem>, Option<String>), String> {
    let collection: PostmanCollection = serde_json::from_str(text)
        .map_err(|err| format!("Invalid Postman collection JSON: {err}"))?;
    let items = convert_items(collection.item);
    if items.is_empty() {
        return Err("No items found in Postman collection.".to_owned());
    }
    Ok((items, collection.info.name))
}

fn convert_items(raw_items: Vec<PostmanItemRaw>) -> Vec<PostmanItem> {
    raw_items.into_iter().filter_map(convert_item).collect()
}

/// Convert a raw Postman item into a parsed item (folder or request).
fn convert_item(raw: PostmanItemRaw) -> Option<PostmanItem> {
    if let Some(children) = raw.item {
        Some(PostmanItem::Folder(raw.name, convert_items(children)))
    } else {
        let request = raw.request?;
        Some(PostmanItem::Request(Box::new(convert_request(
            request, raw.name,
        ))))
    }
}

/// Convert a raw Postman request into a canonical request spec.
fn convert_request(raw: PostmanRequestRaw, name: String) -> RequestSpec {
    let (method, headers, url, body, auth) = match raw {
        PostmanRequestRaw::Url(url) => {
            (None, Vec::new(), Some(PostmanUrl::String(url)), None, None)
        }
        PostmanRequestRaw::Object(obj) => (obj.method, obj.header, obj.url, obj.body, obj.auth),
    };
    let method = method
        .and_then(|m| MethodChoice::from_label(&m))
        .unwrap_or(MethodChoice::Get);

    let (url, query_params) = match url {
        Some(PostmanUrl::String(s)) => (s, Vec::new()),
        Some(PostmanUrl::Object(obj)) => {
            let mut url = obj.raw.clone().unwrap_or_default();
            if url.is_empty() {
                let host = obj.host.join(".");
                let path = if obj.path.is_empty() {
                    "/".to_owned()
                } else {
                    format!("/{}", obj.path.join("/"))
                };
                url = format!("{host}{path}");
            }
            let query_params: Vec<KvPair> = if url.contains('?') {
                // `raw` already carries the query string; do not duplicate it.
                Vec::new()
            } else {
                obj.query
                    .iter()
                    .filter(|q| !q.disabled)
                    .map(|q| KvPair::new(q.key.clone(), q.value.clone()))
                    .collect()
            };
            (url, query_params)
        }
        None => (String::new(), Vec::new()),
    };

    let headers: Vec<KvPair> = headers
        .iter()
        .filter(|h| !h.disabled)
        .map(|h| KvPair::new(h.key.clone(), h.value.clone()))
        .collect();

    let (body_type, body, params) = match body {
        Some(body) => match body.mode.as_deref() {
            Some("raw") => (BodyType::RawText, body.raw.unwrap_or_default(), Vec::new()),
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
                            row.file_name = Some(
                                p.src
                                    .as_ref()
                                    .and_then(|v| v.as_str())
                                    .and_then(|s| Path::new(s).file_name())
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
        description: String::new(),
        tags: Vec::new(),
        auth: convert_auth(auth),
        script_enabled: false,
        script: crate::state::DEFAULT_SCRIPT.to_owned(),
        tests_enabled: false,
        tests: crate::state::DEFAULT_TESTS.to_owned(),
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
                }
            }
            auth.api_key_location = ApiKeyLocation::Header;
        }
        Some("digest") => {
            auth.auth_type = AuthType::DigestAuth;
            for kv in &raw.basic {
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
    let folder = TreeNode::Folder {
        id: folder_id,
        name: folder_name,
        expanded: true,
        children,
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
                PostmanItem::Folder(name, children) => TreeNode::Folder {
                    id,
                    name,
                    expanded: true,
                    children: build_tree_nodes(s, children),
                },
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

/// Import a Postman Collection from a file path.
pub fn import_postman_file(s: &mut PostmanState, path: &Path) -> Result<(u64, String), String> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("Read Postman collection file '{path:?}': {err}"))?;
    let (items, name) = parse_postman_collection_with_name(&text)?;
    let display_name = name.clone().unwrap_or_default();
    let folder_id = import_postman_items(s, items, name);
    Ok((folder_id, display_name))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let items = parse_postman_collection_with_name(json)
            .map(|(items, _)| items)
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
                assert_eq!(req.body_type, BodyType::RawText);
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
        let items = parse_postman_collection_with_name(json)
            .map(|(items, _)| items)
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
        let result = parse_postman_collection_with_name(json).map(|(items, _)| items);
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
        let items = parse_postman_collection_with_name(json)
            .map(|(items, _)| items)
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
        let items = parse_postman_collection_with_name(json)
            .map(|(items, _)| items)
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
        let items = parse_postman_collection_with_name(json)
            .map(|(items, _)| items)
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
}
