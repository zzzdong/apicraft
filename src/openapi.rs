//! OpenAPI 3.x / Swagger 2.0 import (JSON or YAML): converts path operations into
//! canonical request specs and imports them into the active workspace as a new folder.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::state::{
    BodyType, KvPair, MethodChoice, PostmanState, RequestDraft, RequestSpec, TreeNode,
};

/// A parsed OpenAPI operation turned into a collection request.
#[derive(Clone, Debug)]
pub struct OpenApiRequest {
    pub name: String,
    /// Canonical spec with path/query/header parameters and body populated.
    pub spec: RequestSpec,
}

/// Top-level document covering OpenAPI 3.x and Swagger 2.0.
#[derive(Clone, Debug, Deserialize)]
struct OpenApiDocument {
    #[serde(default)]
    openapi: Option<String>,
    #[serde(default)]
    swagger: Option<String>,
    #[serde(default)]
    servers: Option<Vec<OpenApiServer>>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default, rename = "basePath")]
    base_path: Option<String>,
    #[serde(default)]
    schemes: Option<Vec<String>>,
    #[serde(default)]
    paths: BTreeMap<String, OpenApiPathItem>,
}

#[derive(Clone, Debug, Deserialize)]
struct OpenApiServer {
    url: Option<String>,
    #[serde(default)]
    variables: BTreeMap<String, OpenApiServerVariable>,
}

#[derive(Clone, Debug, Deserialize)]
struct OpenApiServerVariable {
    #[serde(default)]
    default: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
struct OpenApiPathItem {
    get: Option<OpenApiOperation>,
    put: Option<OpenApiOperation>,
    post: Option<OpenApiOperation>,
    delete: Option<OpenApiOperation>,
    options: Option<OpenApiOperation>,
    head: Option<OpenApiOperation>,
    patch: Option<OpenApiOperation>,
    trace: Option<OpenApiOperation>,
    #[serde(default)]
    parameters: Vec<OpenApiParameter>,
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
    #[serde(rename = "in")]
    param_in: Option<String>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    schema: Option<OpenApiSchema>,
    #[serde(default)]
    example: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, Default)]
struct OpenApiSchema {
    #[serde(default)]
    example: Option<Value>,
}

#[derive(Clone, Debug, Deserialize)]
struct OpenApiRequestBody {
    #[serde(default)]
    content: Option<BTreeMap<String, OpenApiMediaType>>,
}

#[derive(Clone, Debug, Deserialize, Default)]
struct OpenApiMediaType {
    #[serde(default)]
    schema: Option<OpenApiSchema>,
    #[serde(default)]
    example: Option<Value>,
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

fn base_url(doc: &OpenApiDocument) -> String {
    if let Some(server) = doc.servers.as_ref().and_then(|servers| servers.first())
        && let Some(url) = server.url.as_ref()
    {
        let mut url = url.clone();
        for (name, variable) in &server.variables {
            if let Some(default) = variable.default.as_ref() {
                url = url.replace(&format!("{{{name}}}"), default);
            }
        }
        return url.trim_end_matches('/').to_owned();
    }
    if let Some(host) = doc.host.as_ref() {
        let scheme = doc
            .schemes
            .as_ref()
            .and_then(|s| s.first())
            .map(String::as_str)
            .unwrap_or("https");
        let base = doc.base_path.as_deref().unwrap_or("").trim_end_matches('/');
        return format!("{scheme}://{host}{base}");
    }
    String::new()
}

fn operation_body(op: &OpenApiOperation) -> (BodyType, String) {
    let example = op
        .request_body
        .as_ref()
        .and_then(|body| body.content.as_ref())
        .and_then(|content| {
            content.values().find(|media| {
                media.example.is_some()
                    || media
                        .schema
                        .as_ref()
                        .and_then(|s| s.example.as_ref())
                        .is_some()
            })
        })
        .and_then(|media| {
            media
                .example
                .clone()
                .or_else(|| media.schema.as_ref().and_then(|s| s.example.clone()))
        })
        .or_else(|| {
            // Swagger 2.0 describes the body via a `in: body` parameter.
            op.parameters.iter().find_map(|param| {
                if param.param_in.as_deref() != Some("body") {
                    return None;
                }
                param
                    .example
                    .clone()
                    .or_else(|| param.schema.as_ref().and_then(|s| s.example.clone()))
            })
        });
    if let Some(value) = example {
        let text = if value.is_string() {
            value.as_str().unwrap_or_default().to_owned()
        } else {
            serde_json::to_string_pretty(&value).unwrap_or_default()
        };
        (BodyType::Json, text)
    } else {
        (BodyType::None, String::new())
    }
}

/// Parse an OpenAPI 3.x or Swagger 2.0 document from JSON or YAML text into requests.
pub fn parse_openapi(text: &str) -> Result<Vec<OpenApiRequest>, String> {
    let trimmed = text.trim();
    let doc: OpenApiDocument = if trimmed.starts_with('{') {
        serde_json::from_str(trimmed).map_err(|err| format!("Invalid OpenAPI JSON: {err}"))?
    } else {
        serde_yaml::from_str(trimmed).map_err(|err| format!("Invalid OpenAPI YAML: {err}"))?
    };
    if doc.openapi.is_none() && doc.swagger.is_none() {
        return Err("Document is neither OpenAPI 3.x nor Swagger 2.0.".to_owned());
    }

    let base_url = base_url(&doc);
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
            let base = format!("{base_url}{path}");
            let url = replace_path_params(&base);

            // Combine path-level and operation-level parameters (operation wins on duplicates).
            let mut params = item.parameters.clone();
            for param in &op.parameters {
                if let Some(name) = param.name.as_deref() {
                    params.retain(|existing| {
                        existing.name.as_deref() != Some(name)
                            || existing.param_in != param.param_in
                    });
                }
                params.push(param.clone());
            }

            let mut query_params = Vec::new();
            let mut headers = Vec::new();
            for param in &params {
                let Some(name) = param.name.as_deref() else {
                    continue;
                };
                let value = if param.required {
                    format!("{{{{{name}}}}}")
                } else {
                    String::new()
                };
                match param.param_in.as_deref() {
                    Some("query") => query_params.push(KvPair::new(name, value)),
                    Some("header") if param.required => headers.push(KvPair::new(name, value)),
                    _ => {}
                }
            }
            let name = op
                .operation_id
                .clone()
                .or_else(|| op.summary.clone())
                .unwrap_or_else(|| format!("{method_str} {path}"));
            let description = op.description.clone().unwrap_or_default();
            let (body_type, body) = operation_body(op);

            let mut spec = RequestDraft::new(&name, None).to_spec();
            spec.url = url.clone();
            spec.method = method;
            spec.query_params = query_params;
            spec.headers = headers;
            spec.description = description.clone();
            spec.body_type = body_type;
            spec.body = body;

            requests.push(OpenApiRequest { name, spec });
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
    let waker = s.waker.clone();
    let children: Vec<TreeNode> = requests
        .into_iter()
        .map(|req| {
            let id = s.take_id();
            let mut draft = RequestDraft::new(&req.name, waker.clone());
            draft.apply_spec(req.spec, waker.clone());
            TreeNode::Request {
                id,
                name: req.name,
                draft: Box::new(draft),
            }
        })
        .collect();
    let folder = TreeNode::Folder {
        id: folder_id,
        name: "Imported from OpenAPI".to_owned(),
        expanded: true,
        children,
    };
    let _ = crate::state::tree::insert_node(&mut s.active_workspace_mut().tree, None, folder);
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
        assert_eq!(list.spec.method, MethodChoice::Get);
        assert_eq!(list.spec.url, "https://api.example.com/v1/users");
        assert_eq!(list.spec.description, "Returns all users.");

        let create = &requests[1];
        assert_eq!(create.name, "createUser");
        assert_eq!(create.spec.method, MethodChoice::Post);

        let get = &requests[2];
        assert_eq!(get.name, "getUser");
        assert_eq!(get.spec.method, MethodChoice::Get);
        assert_eq!(get.spec.url, "https://api.example.com/v1/users/{{id}}");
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
        assert_eq!(requests[0].spec.url, "https://api.example.com/users/{{id}}");
        assert_eq!(requests[0].spec.query_params.len(), 1);
        assert_eq!(requests[0].spec.query_params[0].name, "expand");
        assert_eq!(requests[0].spec.query_params[0].value, "{{expand}}");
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
        assert_eq!(requests[0].spec.method, MethodChoice::Get);
        assert_eq!(requests[0].spec.url, "https://api.example.com/v1/health");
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
        assert_eq!(requests[0].spec.url, "/echo");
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
        assert_eq!(
            result.unwrap_err(),
            "No operations found in OpenAPI document."
        );
    }

    #[test]
    fn parse_swagger_2_with_path_parameters_and_body_example() {
        let json = r#"
{
  "swagger": "2.0",
  "info": { "title": "Legacy API", "version": "1.0" },
  "host": "api.example.com",
  "basePath": "/v2",
  "schemes": ["https"],
  "paths": {
    "/items/{id}": {
      "parameters": [ { "name": "verbose", "in": "query", "required": false } ],
      "post": {
        "operationId": "updateItem",
        "parameters": [
          { "name": "id", "in": "path", "required": true },
          { "name": "X-Trace", "in": "header", "required": true },
          { "name": "body", "in": "body", "schema": { "example": { "title": "Hello" } } }
        ]
      }
    }
  }
}
"#;
        let requests = parse_openapi(json).expect("parse swagger 2.0");
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].spec.url,
            "https://api.example.com/v2/items/{{id}}"
        );
        assert_eq!(requests[0].spec.query_params.len(), 1);
        assert_eq!(requests[0].spec.query_params[0].name, "verbose");
        assert_eq!(requests[0].spec.method, MethodChoice::Post);
        assert_eq!(requests[0].spec.headers.len(), 1);
        assert_eq!(requests[0].spec.body_type, BodyType::Json);
        assert!(requests[0].spec.body.contains("\"title\": \"Hello\""));
    }
}
