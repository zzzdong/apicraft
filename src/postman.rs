//! Postman Collection v2.1 import: parses Postman collection JSON and converts
//! folders/requests into collection tree nodes in the active workspace.

use std::path::Path;

use serde::Deserialize;

use crate::state::{
    ApiKeyLocation, AuthConfig, AuthType, BodyType, HeaderRow, MethodChoice, PostmanState,
    RequestDraft, TreeNode,
};

/// A parsed Postman collection item (request or folder).
#[derive(Clone, Debug)]
enum PostmanItem {
    Folder(String, Vec<PostmanItem>),
    Request(PostmanRequest),
}

/// A parsed Postman request.
#[derive(Clone, Debug)]
struct PostmanRequest {
    name: String,
    method: MethodChoice,
    url: String,
    description: String,
    headers: Vec<HeaderRow>,
    body_type: BodyType,
    body: String,
    params: Vec<HeaderRow>,
    auth: AuthConfig,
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
    description: Option<String>,
}

/// Raw item from Postman collection — can be a folder or a request.
#[derive(Clone, Debug, Deserialize)]
struct PostmanItemRaw {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    item: Option<Vec<PostmanItemRaw>>,
    request: Option<PostmanRequestRaw>,
}

#[derive(Clone, Debug, Deserialize)]
struct PostmanRequestRaw {
    method: Option<String>,
    #[serde(default)]
    header: Vec<PostmanHeader>,
    url: PostmanUrl,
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

/// Parse a Postman Collection JSON document into a list of importable items.
pub fn parse_postman_collection(text: &str) -> Result<Vec<PostmanItem>, String> {
    let collection: PostmanCollection =
        serde_json::from_str(text).map_err(|err| format!("Invalid Postman collection JSON: {err}"))?;

    let mut items = Vec::new();
    for raw in collection.item {
        if let Some(item) = convert_item(raw) {
            items.push(item);
        }
    }

    if items.is_empty() {
        return Err("No items found in Postman collection.".to_owned());
    }

    Ok(items)
}

/// Convert a raw Postman item into a parsed item (folder or request).
fn convert_item(raw: PostmanItemRaw) -> Option<PostmanItem> {
    if let Some(children) = raw.item {
        // Folder: recurse into children.
        let mut child_items = Vec::new();
        for child in children {
            if let Some(item) = convert_item(child) {
                child_items.push(item);
            }
        }
        Some(PostmanItem::Folder(raw.name, child_items))
    } else if let Some(request) = raw.request {
        // Leaf request.
        Some(PostmanItem::Request(convert_request(request, raw.name, raw.description)))
    } else {
        None
    }
}

/// Convert a raw Postman request into a parsed request.
fn convert_request(
    raw: PostmanRequestRaw,
    name: String,
    description: Option<String>,
) -> PostmanRequest {
    let method = raw
        .method
        .and_then(|m| MethodChoice::from_label(&m))
        .unwrap_or(MethodChoice::Get);

    let url = match &raw.url {
        PostmanUrl::String(s) => s.clone(),
        PostmanUrl::Object(obj) => {
            let mut url = obj.raw.clone().unwrap_or_default();
            if url.is_empty() {
                // Build from host + path + query.
                let host = obj.host.join(".");
                let path = if obj.path.is_empty() {
                    "/".to_owned()
                } else {
                    format!("/{}", obj.path.join("/"))
                };
                url = format!("{}{}", host, path);
                if !obj.query.is_empty() {
                    let query: String = obj
                        .query
                        .iter()
                        .filter(|q| !q.disabled)
                        .map(|q| format!("{}={}", q.key, q.value))
                        .collect::<Vec<_>>()
                        .join("&");
                    url = format!("{}?{}", url, query);
                }
            }
            url
        }
    };

    let headers: Vec<HeaderRow> = raw
        .header
        .iter()
        .filter(|h| !h.disabled)
        .map(|h| HeaderRow::new(h.key.clone(), h.value.clone()))
        .collect();

    let (body_type, body, params) = match raw.body {
        Some(body) => match body.mode.as_deref() {
            Some("raw") => (BodyType::RawText, body.raw.unwrap_or_default(), Vec::new()),
            Some("urlencoded") => {
                let params = body
                    .urlencoded
                    .iter()
                    .filter(|p| !p.disabled)
                    .map(|p| HeaderRow::new(p.key.clone(), p.value.clone()))
                    .collect();
                (BodyType::UrlEncoded, String::new(), params)
            }
            Some("formdata") => {
                let params = body
                    .formdata
                    .iter()
                    .filter(|p| !p.disabled)
                    .map(|p| {
                        let mut row = HeaderRow::new(p.key.clone(), p.value.clone());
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

    let auth = convert_auth(raw.auth);

    PostmanRequest {
        name,
        method,
        url,
        description: description.unwrap_or_default(),
        headers,
        body_type,
        body,
        params,
        auth,
    }
}

/// Convert Postman auth to APICraft AuthConfig.
fn convert_auth(raw: Option<PostmanAuth>) -> AuthConfig {
    let mut auth = AuthConfig::default();
    let Some(raw) = raw else {
        return auth;
    };

    match raw.auth_type.as_deref() {
        Some("basic") => {
            auth.auth_type = AuthType::BasicAuth;
            for kv in &raw.basic {
                if kv.key.eq_ignore_ascii_case("user") || kv.key.eq_ignore_ascii_case("username") {
                    auth.username = rune::TextEdit::new(kv.value.clone());
                } else if kv.key.eq_ignore_ascii_case("password") {
                    auth.password = rune::TextEdit::new(kv.value.clone());
                }
            }
        }
        Some("bearer") => {
            auth.auth_type = AuthType::BearerToken;
            for kv in &raw.bearer {
                if kv.key.eq_ignore_ascii_case("token") {
                    auth.token = rune::TextEdit::new(kv.value.clone());
                }
            }
        }
        Some("apikey") => {
            auth.auth_type = AuthType::ApiKey;
            for kv in &raw.apikey {
                if kv.key.eq_ignore_ascii_case("key") {
                    auth.api_key = rune::TextEdit::new(kv.value.clone());
                } else if kv.key.eq_ignore_ascii_case("value") {
                    auth.api_key_value = rune::TextEdit::new(kv.value.clone());
                }
            }
            // Default to header location.
            auth.api_key_location = ApiKeyLocation::Header;
        }
        Some("digest") => {
            auth.auth_type = AuthType::DigestAuth;
            // Digest username/password would be in basic array typically.
            for kv in &raw.basic {
                if kv.key.eq_ignore_ascii_case("user") || kv.key.eq_ignore_ascii_case("username") {
                    auth.username = rune::TextEdit::new(kv.value.clone());
                } else if kv.key.eq_ignore_ascii_case("password") {
                    auth.password = rune::TextEdit::new(kv.value.clone());
                }
            }
        }
        _ => {}
    }

    auth
}

/// Import parsed Postman items into the active workspace.
///
/// Items are inserted under a new top-level folder named after the collection
/// (or "Imported from Postman" if the collection name is missing).
pub fn import_postman_items(
    s: &mut PostmanState,
    items: Vec<PostmanItem>,
    collection_name: Option<String>,
) -> u64 {
    let folder_name = collection_name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Imported from Postman".to_owned());

    let folder_id = s.take_id();
    let folder = TreeNode::Folder {
        id: folder_id,
        name: folder_name,
        expanded: true,
        children: Vec::new(),
    };
    let _ = crate::state::tree::insert_node(
        &mut s.active_workspace_mut().tree,
        None,
        folder,
    );

    insert_items(s, folder_id, items);

    folder_id
}

/// Recursively insert parsed items under a parent folder.
fn insert_items(s: &mut PostmanState, parent_id: u64, items: Vec<PostmanItem>) {
    for item in items {
        match item {
            PostmanItem::Folder(name, children) => {
                let id = s.take_id();
                let folder = TreeNode::Folder {
                    id,
                    name,
                    expanded: true,
                    children: Vec::new(),
                };
                let _ = crate::state::tree::insert_node(
                    &mut s.active_workspace_mut().tree,
                    Some(parent_id),
                    folder,
                );
                insert_items(s, id, children);
            }
            PostmanItem::Request(req) => {
                let id = s.take_id();
                let mut draft = RequestDraft::new(req.name.clone(), s.waker.clone());
                draft.method = req.method;
                draft.url = rune::TextEdit::new(req.url);
                draft.description = rune::TextEdit::new(req.description);
                draft.headers = req.headers;
                draft.body_type = req.body_type;
                draft.body = rune::TextEdit::new(req.body);
                draft.params = req.params;
                draft.auth = req.auth;

                let node = TreeNode::Request {
                    id,
                    name: req.name,
                    draft: Box::new(draft),
                };
                let _ = crate::state::tree::insert_node(
                    &mut s.active_workspace_mut().tree,
                    Some(parent_id),
                    node,
                );
            }
        }
    }
}

/// Import a Postman Collection from a file path.
pub fn import_postman_file(
    s: &mut PostmanState,
    path: &Path,
) -> Result<(u64, String), String> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("Read Postman collection file '{path:?}': {err}"))?;
    let items = parse_postman_collection(&text)?;

    // Extract collection name for the folder name.
    let collection: PostmanCollection =
        serde_json::from_str(&text).map_err(|err| format!("Invalid Postman collection JSON: {err}"))?;
    let name = collection.info.name.clone();
    let display_name = name.as_deref().unwrap_or("").to_owned();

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
        let items = parse_postman_collection(json).expect("parse postman collection");
        assert_eq!(items.len(), 2);

        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.name, "Get Users");
                assert_eq!(req.method, MethodChoice::Get);
                assert_eq!(req.url, "https://api.example.com/v1/users");
                assert_eq!(req.headers.len(), 1);
                assert_eq!(req.headers[0].name.text, "Accept");
                assert_eq!(req.headers[0].value.text, "application/json");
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
        let items = parse_postman_collection(json).expect("parse postman collection");
        assert_eq!(items.len(), 1);

        match &items[0] {
            PostmanItem::Folder(name, children) => {
                assert_eq!(name, "Auth Folder");
                assert_eq!(children.len(), 1);
                match &children[0] {
                    PostmanItem::Request(req) => {
                        assert_eq!(req.name, "Login");
                        assert_eq!(req.auth.auth_type, AuthType::BasicAuth);
                        assert_eq!(req.auth.username.text, "admin");
                        assert_eq!(req.auth.password.text, "secret");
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
        let result = parse_postman_collection(json);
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
        let items = parse_postman_collection(json).expect("parse postman collection");
        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.auth.auth_type, AuthType::BearerToken);
                assert_eq!(req.auth.token.text, "my-token-123");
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
        let items = parse_postman_collection(json).expect("parse postman collection");
        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.body_type, BodyType::UrlEncoded);
                assert_eq!(req.body, "");
                assert_eq!(req.params.len(), 2);
                assert_eq!(req.params[0].name.text, "username");
                assert_eq!(req.params[0].value.text, "alice");
                assert_eq!(req.params[1].name.text, "city");
                assert_eq!(req.params[1].value.text, "New York");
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
        let items = parse_postman_collection(json).expect("parse realistic postman collection");
        match &items[0] {
            PostmanItem::Request(req) => {
                assert_eq!(req.url, "{{baseUrl}}/upload");
                assert_eq!(req.body_type, BodyType::MultipartForm);
                assert_eq!(req.params.len(), 2);
                assert!(!req.params[0].is_file);
                assert_eq!(req.params[0].value.text, "hello");
                assert!(req.params[1].is_file);
                assert_eq!(req.params[1].file_name.as_deref(), Some("avatar.png"));
            }
            _ => panic!("expected request"),
        }
    }
}
