//! OpenAPI / Swagger import: parses OpenAPI 3.0 documents (JSON or YAML) and converts
//! path operations into collection requests, then imports them into the active workspace.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::state::{MethodChoice, PostmanState, TreeNode};

/// A parsed OpenAPI operation turned into a request placeholder.
#[derive(Clone, Debug)]
pub struct OpenApiRequest {
    pub name: String,
    pub method: MethodChoice,
    pub url: String,
    pub description: String,
}

/// Top-level OpenAPI document (subset of OpenAPI 3.0 needed for import).
#[derive(Clone, Debug, Deserialize)]
struct OpenApiDocument {
    #[serde(rename = "openapi")]
    openapi: String,
    info: OpenApiInfo,
    servers: Option<Vec<OpenApiServer>>,
    paths: BTreeMap<String, OpenApiPathItem>,
}

#[derive(Clone, Debug, Deserialize)]
struct OpenApiInfo {
    title: Option<String>,
    version: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct OpenApiServer {
    url: Option<String>,
    description: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
struct OpenApiPathItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    get: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    put: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    post: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delete: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    head: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    patch: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trace: Option<OpenApiOperation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parameters: Option<Vec<OpenApiParameter>>,
}

#[derive(Clone, Debug, Deserialize)]
struct OpenApiOperation {
    #[serde(rename = "operationId")]
    operation_id: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    #[serde(default)]
    parameters: Vec<OpenApiParameter>,
    #[serde(rename = "requestBody", default)]
    request_body: Option<OpenApiRequestBody>,
}

#[derive(Clone, Debug, Deserialize, Default)]
struct OpenApiParameter {
    name: Option<String>,
    /// OpenAPI `in` field: "query", "header", "path", "cookie".
    #[serde(rename = "in")]
    param_in: Option<String>,
    #[serde(default)]
    required: bool,
}

/// Whether this parameter is a query parameter (should be appended to the URL).
fn is_query_param(param: &OpenApiParameter) -> bool {
    param.param_in.as_deref() == Some("query")
}

/// Replace OpenAPI path template parameters `{name}` with `{{name}}` placeholders.
fn replace_path_params(url: &str) -> String {
    let mut out = String::new();
    let mut chars = url.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            let mut name = String::new();
            while let Some(&c) = chars.peek() {
                if c == '}' {
                    chars.next();
                    break;
                }
                name.push(c);
                chars.next();
            }
            if !name.is_empty() {
                out.push_str("{{");
                out.push_str(&name);
                out.push_str("}}");
            } else {
                out.push('{');
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Clone, Debug, Deserialize)]
#[allow(dead_code)]
struct OpenApiRequestBody {
    content: Option<BTreeMap<String, OpenApiMediaType>>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[allow(dead_code)]
struct OpenApiMediaType {
    schema: Option<Value>,
}

/// Parse an OpenAPI document from JSON or YAML text into a list of requests.
pub fn parse_openapi(text: &str) -> Result<Vec<OpenApiRequest>, String> {
    let trimmed = text.trim();
    let doc: OpenApiDocument = if trimmed.starts_with('{') {
        serde_json::from_str(trimmed).map_err(|err| format!("Invalid OpenAPI JSON: {err}"))?
    } else {
        serde_yaml::from_str(trimmed).map_err(|err| format!("Invalid OpenAPI YAML: {err}"))?
    };

    // Determine the base server URL (first server, if any).
    let base_url = doc
        .servers
        .as_ref()
        .and_then(|servers| servers.first())
        .and_then(|server| server.url.as_ref())
        .map(|url| url.trim_end_matches('/').to_owned())
        .unwrap_or_default();

    let mut requests: Vec<OpenApiRequest> = Vec::new();

    for (path, item) in &doc.paths {

        let operations: Vec<(&str, &OpenApiOperation)> = [
            ("get", item.get.as_ref()),
            ("put", item.put.as_ref()),
            ("post", item.post.as_ref()),
            ("delete", item.delete.as_ref()),
            ("options", item.options.as_ref()),
            ("head", item.head.as_ref()),
            ("patch", item.patch.as_ref()),
            ("trace", item.trace.as_ref()),
        ]
        .into_iter()
        .filter_map(|(method, op)| op.map(|op| (method, op)))
        .collect();

        for (method_str, op) in operations {
            let method = MethodChoice::from_label(method_str).unwrap_or(MethodChoice::Get);

            let mut url = format!("{base_url}{path}");
            // Replace OpenAPI path templates {id} with {{id}} placeholders, matching
            // the variable substitution syntax used when sending requests.
            url = replace_path_params(&url);

            // Append query parameters.
            let query_params: Vec<&OpenApiParameter> = op
                .parameters
                .iter()
                .filter(|p| is_query_param(p))
                .collect();
            if !query_params.is_empty() {
                let query: String = query_params
                    .iter()
                    .map(|p| {
                        let name = p.name.as_deref().unwrap_or("param");
                        if p.required {
                            format!("{name}={{{{{name}}}}}")
                        } else {
                            format!("{name}=")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("&");
                url = format!("{url}?{query}");
            }

            let name = op
                .operation_id
                .clone()
                .or_else(|| op.summary.clone())
                .unwrap_or_else(|| format!("{method_str} {path}"));

            let description = op.description.clone().unwrap_or_default();

            requests.push(OpenApiRequest {
                name,
                method,
                url,
                description,
            });
        }
    }

    if requests.is_empty() {
        return Err("No operations found in OpenAPI document.".to_owned());
    }

    Ok(requests)
}

/// Import parsed OpenAPI requests into the active workspace as a new folder.
pub fn import_openapi_requests(s: &mut PostmanState, requests: Vec<OpenApiRequest>) -> u64 {
    let folder_id = s.take_id();
    let folder = TreeNode::Folder {
        id: folder_id,
        name: "Imported from OpenAPI".to_owned(),
        expanded: true,
        children: Vec::new(),
    };
    // Insert folder at root level.
    let _ = crate::state::tree::insert_node(
        &mut s.active_workspace_mut().tree,
        None,
        folder,
    );

    for req in requests {
        let id = s.take_id();
        let mut draft = crate::state::draft::RequestDraft::new(req.name.clone(), s.waker.clone());
        draft.method = req.method;
        draft.url = rune::TextEdit::new(req.url);
        if !req.description.is_empty() {
            draft.description = rune::TextEdit::new(req.description);
        }
        let node = TreeNode::Request {
            id,
            name: req.name,
            draft: Box::new(draft),
        };
        let _ = crate::state::tree::insert_node(
            &mut s.active_workspace_mut().tree,
            Some(folder_id),
            node,
        );
    }

    folder_id
}

/// Import an OpenAPI document from a file path (JSON or YAML).
pub fn import_openapi_file(s: &mut PostmanState, path: &Path) -> Result<u64, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("Read OpenAPI file '{path:?}': {err}"))?;
    let requests = parse_openapi(&text)?;
    Ok(import_openapi_requests(s, requests))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_openapi_json_extracts_operations() {
        let json = r#"
{
  "openapi": "3.0.0",
  "info": { "title": "Test API", "version": "1.0" },
  "servers": [ { "url": "https://api.example.com/v1" } ],
  "paths": {
    "/users": {
      "get": {
        "operationId": "listUsers",
        "summary": "List users",
        "description": "Returns all users."
      },
      "post": {
        "operationId": "createUser",
        "summary": "Create user"
      }
    },
    "/users/{id}": {
      "get": {
        "operationId": "getUser",
        "summary": "Get user by id"
      }
    }
  }
}
"#;
        let requests = parse_openapi(json).expect("parse openapi json");
        assert_eq!(requests.len(), 3);
        let list = &requests[0];
        assert_eq!(list.name, "listUsers");
        assert_eq!(list.method, MethodChoice::Get);
        assert_eq!(list.url, "https://api.example.com/v1/users");
        assert_eq!(list.description, "Returns all users.");

        let create = &requests[1];
        assert_eq!(create.name, "createUser");
        assert_eq!(create.method, MethodChoice::Post);

        let get = &requests[2];
        assert_eq!(get.name, "getUser");
        assert_eq!(get.method, MethodChoice::Get);
        assert_eq!(get.url, "https://api.example.com/v1/users/{{id}}");
    }

    #[test]
    fn parse_openapi_ignores_standard_fields_and_uses_variable_placeholders() {
        let json = r#"
{
  "openapi": "3.0.3",
  "info": {
    "title": "Real API",
    "version": "1.0.0",
    "contact": { "name": "Support", "email": "support@example.com" },
    "license": { "name": "MIT" }
  },
  "servers": [ { "url": "https://api.example.com", "description": "prod" } ],
  "tags": [ { "name": "users" } ],
  "security": [ { "bearerAuth": [] } ],
  "components": { "securitySchemes": { "bearerAuth": { "type": "http", "scheme": "bearer" } } },
  "paths": {
    "/users/{id}": {
      "get": {
        "tags": ["users"],
        "operationId": "getUser",
        "parameters": [
          { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } },
          { "name": "expand", "in": "query", "required": true, "schema": { "type": "string" } }
        ],
        "responses": { "200": { "description": "OK" } }
      }
    }
  }
}
"#;
        let requests = parse_openapi(json).expect("parse realistic openapi json");
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].url,
            "https://api.example.com/users/{{id}}?expand={{expand}}"
        );
    }

    #[test]
    fn parse_openapi_yaml_extracts_operations() {
        let yaml = r#"
openapi: 3.0.0
info:
  title: Test API
  version: 1.0
servers:
  - url: https://api.example.com/v1
paths:
  /health:
    get:
      summary: Health check
"#;
        let requests = parse_openapi(yaml).expect("parse openapi yaml");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].name, "Health check");
        assert_eq!(requests[0].method, MethodChoice::Get);
        assert_eq!(requests[0].url, "https://api.example.com/v1/health");
    }

    #[test]
    fn parse_openapi_no_servers_uses_relative_url() {
        let json = r#"
{
  "openapi": "3.0.0",
  "info": { "title": "Test", "version": "1.0" },
  "paths": {
    "/echo": {
      "post": { "summary": "Echo" }
    }
  }
}
"#;
        let requests = parse_openapi(json).expect("parse openapi json");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, "/echo");
    }

    #[test]
    fn parse_openapi_empty_paths_errors() {
        let json = r#"
{
  "openapi": "3.0.0",
  "info": { "title": "Test", "version": "1.0" },
  "paths": {}
}
"#;
        let result = parse_openapi(json);
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "No operations found in OpenAPI document.");
    }
}