//! OpenAPI 3.x / Swagger 2.0 import (JSON or YAML).
//!
//! Converts path operations into canonical [`RequestSpec`] values with:
//! - server URLs mapped to a `base_url` environment variable (`{{base_url}}/...`)
//! - path/query/header parameters with examples/defaults, falling back to `{{name}}` when required
//! - request bodies synthesized from schemas (resolving local `$ref`s, object/array/primitive defaults)
//! - security schemes mapped to `AuthSpec` (Basic, Bearer, API Key, Digest/OAuth placeholder)
//! - first operation tag used to group requests into folders

use serde_json::{Map, Value};

use crate::state::{
    ApiKeyLocation, AuthSpec, AuthType, BodyType, EnvVarRow, Environment, KvPair, MethodChoice,
    PostmanState, RequestDraft, RequestSpec, TreeNode,
};

/// A parsed OpenAPI operation turned into a collection request.
#[derive(Clone, Debug)]
pub struct OpenApiRequest {
    pub name: String,
    /// Canonical spec with path/query/header parameters, auth and body populated.
    pub spec: RequestSpec,
    /// Operation tags (the first tag is used to group requests into a folder).
    pub tags: Vec<String>,
}

/// Parsed OpenAPI document ready to import.
#[derive(Clone, Debug)]
pub struct ParsedOpenApi {
    pub title: Option<String>,
    pub base_url: Option<String>,
    pub requests: Vec<OpenApiRequest>,
}

fn resolve_ref<'a>(root: &'a Value, mut value: &'a Value) -> &'a Value {
    for _ in 0..16 {
        let Some(reference) = value.get("$ref").and_then(Value::as_str) else {
            break;
        };
        let Some(path) = reference.strip_prefix('#') else {
            break;
        };
        let Some(next) = root.pointer(path) else {
            break;
        };
        value = next;
    }
    value
}

fn get_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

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

fn base_url(doc: &Value) -> Option<String> {
    if let Some(servers) = doc.get("servers").and_then(Value::as_array)
        && let Some(url) = servers
            .first()
            .and_then(|server| get_str(server, "url"))
            .filter(|url| !url.trim().is_empty())
    {
        let mut url = url.to_owned();
        if let Some(variables) = servers
            .first()
            .and_then(|server| server.get("variables"))
            .and_then(Value::as_object)
        {
            for (name, variable) in variables {
                if let Some(default) = get_str(variable, "default") {
                    url = url.replace(&format!("{{{name}}}"), default);
                }
            }
        }
        return Some(url.trim_end_matches('/').to_owned());
    }
    if let Some(host) = get_str(doc, "host") {
        let scheme = doc
            .get("schemes")
            .and_then(Value::as_array)
            .and_then(|schemes| schemes.first())
            .and_then(Value::as_str)
            .unwrap_or("https");
        let base = doc
            .get("basePath")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim_end_matches('/');
        return Some(format!("{scheme}://{host}{base}"));
    }
    None
}

fn value_to_param_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(value_to_param_string)
            .collect::<Vec<_>>()
            .join(","),
        other => other.to_string(),
    }
}

fn schema_example(schema: &Value, root: &Value, depth: usize) -> Value {
    if depth > 8 {
        return Value::Null;
    }
    let schema = resolve_ref(root, schema);
    for key in ["example", "default"] {
        if let Some(value) = schema.get(key) {
            return value.clone();
        }
    }
    if let Some(first) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
    {
        return first.clone();
    }
    if let Some(all_of) = schema.get("allOf").and_then(Value::as_array) {
        let mut merged = Map::new();
        let mut last = None;
        for sub_schema in all_of {
            match schema_example(sub_schema, root, depth + 1) {
                Value::Object(map) => merged.extend(map),
                other if !other.is_null() => last = Some(other),
                _ => {}
            }
        }
        if !merged.is_empty() {
            return Value::Object(merged);
        }
        if last.is_some() {
            return last.unwrap_or(Value::Null);
        }
    }
    if let Some(sub_schema) = schema
        .get("oneOf")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .or_else(|| {
            schema
                .get("anyOf")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
        })
    {
        return schema_example(sub_schema, root, depth + 1);
    }
    let schema_type = get_str(schema, "type").or_else(|| {
        if schema.get("properties").is_some() {
            Some("object")
        } else if schema.get("items").is_some() {
            Some("array")
        } else {
            None
        }
    });
    match schema_type {
        Some("object") => {
            let mut map = Map::new();
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                for (name, property) in properties {
                    map.insert(name.clone(), schema_example(property, root, depth + 1));
                }
            }
            Value::Object(map)
        }
        Some("array") => {
            let item = schema
                .get("items")
                .map(|items| schema_example(items, root, depth + 1))
                .unwrap_or_else(|| Value::String("string".to_owned()));
            Value::Array(vec![item])
        }
        Some("string") => {
            let format = get_str(schema, "format").unwrap_or("");
            let text = match format {
                "date-time" => "2024-01-01T00:00:00Z",
                "date" => "2024-01-01",
                "email" => "user@example.com",
                "uuid" => "00000000-0000-4000-8000-000000000000",
                "uri" => "https://example.com",
                "binary" => "<binary>",
                _ => "string",
            };
            Value::String(text.to_owned())
        }
        Some("integer") => Value::from(0),
        Some("number") => Value::from(0.0),
        Some("boolean") => Value::from(true),
        Some("null") => Value::Null,
        _ => Value::Null,
    }
}

fn explicit_example(node: &Value) -> Option<Value> {
    if let Some(example) = node.get("example") {
        return Some(example.clone());
    }
    if let Some(default) = node.get("default") {
        return Some(default.clone());
    }
    if let Some(first) = node
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
    {
        return Some(first.clone());
    }
    None
}

fn parameter_value(param: &Value, root: &Value) -> Option<Value> {
    if let Some(value) = explicit_example(param) {
        return Some(value);
    }
    if let Some(first) = param
        .get("examples")
        .and_then(Value::as_object)
        .and_then(|examples| examples.values().next())
    {
        return Some(first.get("value").cloned().unwrap_or_else(|| first.clone()));
    }
    let schema = param.get("schema")?;
    explicit_example(resolve_ref(root, schema))
}

fn collect_parameters(path_item: &Value, operation: &Value, root: &Value) -> Vec<Value> {
    let mut params: Vec<Value> = Vec::new();
    for source in [
        path_item.get("parameters").and_then(Value::as_array),
        operation.get("parameters").and_then(Value::as_array),
    ]
    .into_iter()
    .flatten()
    {
        for param in source {
            let resolved = resolve_ref(root, param).clone();
            let name = get_str(&resolved, "name").unwrap_or("").to_owned();
            let location = get_str(&resolved, "in").unwrap_or("").to_owned();
            if let Some(existing) = params.iter_mut().find(|candidate| {
                get_str(candidate, "name") == Some(name.as_str())
                    && get_str(candidate, "in") == Some(location.as_str())
            }) {
                *existing = resolved;
            } else {
                params.push(resolved);
            }
        }
    }
    params
}

fn object_body(
    schema: &Value,
    root: &Value,
    body_type: BodyType,
) -> (BodyType, String, Vec<KvPair>) {
    let schema = resolve_ref(root, schema);
    let properties = schema.get("properties").and_then(Value::as_object);
    let Some(properties) = properties else {
        return (BodyType::None, String::new(), Vec::new());
    };
    let mut params = Vec::new();
    for (name, property) in properties {
        let property = resolve_ref(root, property);
        let is_binary = get_str(property, "format") == Some("binary")
            || get_str(property, "type") == Some("file");
        let mut pair = if is_binary {
            let mut pair = KvPair::new(name.clone(), "");
            pair.is_file = true;
            pair.file_name = Some(name.clone());
            pair
        } else {
            let value = schema_example(property, root, 0);
            KvPair::new(name.clone(), value_to_param_string(&value))
        };
        if is_binary && body_type != BodyType::MultipartForm {
            pair = KvPair::new(name.clone(), "");
        }
        params.push(pair);
    }
    (body_type, String::new(), params)
}

fn body_from_schema_blob(schema: &Value, root: &Value) -> (BodyType, String, Vec<KvPair>) {
    let schema = resolve_ref(root, schema);
    let schema_type = get_str(schema, "type");
    if schema_type == Some("object") && schema.get("properties").is_some() {
        let example = schema_example(schema, root, 0);
        let text = serde_json::to_string_pretty(&example).unwrap_or_default();
        (BodyType::Json, text, Vec::new())
    } else {
        let example = schema_example(schema, root, 0);
        let text = if let Some(text) = example.as_str() {
            text.to_owned()
        } else {
            serde_json::to_string_pretty(&example).unwrap_or_default()
        };
        (BodyType::Json, text, Vec::new())
    }
}

fn openapi3_body(request_body: &Value, root: &Value) -> (BodyType, String, Vec<KvPair>) {
    let request_body = resolve_ref(root, request_body);
    let Some(content) = request_body.get("content").and_then(Value::as_object) else {
        return (BodyType::None, String::new(), Vec::new());
    };
    if content.is_empty() {
        return (BodyType::None, String::new(), Vec::new());
    }
    let pick = |predicate: &dyn Fn(&str) -> bool| -> Option<(&String, &Value)> {
        content.iter().find(|(media, _)| predicate(media.as_str()))
    };
    let chosen = pick(&|media| media == "application/json")
        .or_else(|| pick(&|media| media.contains("json")))
        .or_else(|| pick(&|media| media == "application/x-www-form-urlencoded"))
        .or_else(|| pick(&|media| media == "multipart/form-data"))
        .or_else(|| content.iter().next());
    let Some((media_type, media)) = chosen else {
        return (BodyType::None, String::new(), Vec::new());
    };
    let schema = media.get("schema");
    let example = media
        .get("example")
        .cloned()
        .or_else(|| {
            media
                .get("examples")
                .and_then(Value::as_object)
                .and_then(|examples| examples.values().next())
                .map(|first| first.get("value").cloned().unwrap_or_else(|| first.clone()))
        })
        .or_else(|| schema.map(|schema| schema_example(schema, root, 0)))
        .unwrap_or(Value::Null);

    if media_type.contains("json") {
        let text = serde_json::to_string_pretty(&example).unwrap_or_default();
        return (BodyType::Json, text, Vec::new());
    }
    if media_type == "application/x-www-form-urlencoded" {
        if let Some(schema) = schema {
            let (_, _, params) = object_body(schema, root, BodyType::UrlEncoded);
            return (BodyType::UrlEncoded, String::new(), params);
        }
        return (BodyType::UrlEncoded, String::new(), Vec::new());
    }
    if media_type == "multipart/form-data" {
        if let Some(schema) = schema {
            let (_, _, params) = object_body(schema, root, BodyType::MultipartForm);
            return (BodyType::MultipartForm, String::new(), params);
        }
        return (BodyType::MultipartForm, String::new(), Vec::new());
    }
    let text = example
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| serde_json::to_string_pretty(&example).unwrap_or_default());
    let body_type = if media_type.contains("xml") {
        BodyType::Xml
    } else if media_type.contains("html") {
        BodyType::Html
    } else if media_type.contains("javascript") {
        BodyType::JavaScript
    } else {
        BodyType::RawText
    };
    (body_type, text, Vec::new())
}

fn swagger2_body(doc: &Value, operation: &Value, root: &Value) -> (BodyType, String, Vec<KvPair>) {
    let consumes = operation
        .get("consumes")
        .and_then(Value::as_array)
        .or_else(|| doc.get("consumes").and_then(Value::as_array));
    let consumes_multipart = consumes.is_some_and(|consumes| {
        consumes
            .iter()
            .any(|item| item.as_str().is_some_and(|s| s.contains("multipart")))
    });

    let parameters = operation
        .get("parameters")
        .and_then(Value::as_array)
        .map(|items| items.as_slice())
        .unwrap_or(&[]);
    let body_param = parameters
        .iter()
        .map(|param| resolve_ref(root, param))
        .find(|param| get_str(param, "in") == Some("body"));
    if let Some(param) = body_param
        && let Some(schema) = param.get("schema")
    {
        return body_from_schema_blob(
            &Value::Object({
                let mut merged = Map::new();
                if let Some(obj) = resolve_ref(root, schema).as_object() {
                    merged.extend(obj.clone());
                }
                if let Some(example) = param.get("example") {
                    merged.insert("example".to_owned(), example.clone());
                }
                merged
            }),
            root,
        );
    }

    let form_fields: Vec<Value> = parameters
        .iter()
        .map(|param| resolve_ref(root, param).clone())
        .filter(|param| get_str(param, "in") == Some("formData"))
        .collect();
    if form_fields.is_empty() {
        return (BodyType::None, String::new(), Vec::new());
    }
    let has_file = form_fields.iter().any(|param| {
        get_str(param, "type") == Some("file")
            || param.get("format").and_then(Value::as_str) == Some("binary")
    });
    let multipart = consumes_multipart || has_file;
    let body_type = if multipart {
        BodyType::MultipartForm
    } else {
        BodyType::UrlEncoded
    };
    let params = form_fields
        .iter()
        .filter_map(|param| {
            let name = get_str(param, "name")?;
            let is_file = get_str(param, "type") == Some("file")
                || param.get("format").and_then(Value::as_str) == Some("binary");
            if is_file {
                let mut pair = KvPair::new(name.to_owned(), "");
                pair.is_file = true;
                pair.file_name = Some(name.to_owned());
                Some(pair)
            } else {
                let value = schema_example(param, root, 0);
                Some(KvPair::new(name.to_owned(), value_to_param_string(&value)))
            }
        })
        .collect();
    (body_type, String::new(), params)
}

fn auth_from_security(document: &Value, operation: &Value, root: &Value) -> AuthSpec {
    let security = operation
        .get("security")
        .or_else(|| document.get("security"))
        .and_then(Value::as_array);
    let Some(requirement) = security
        .and_then(|items| items.first())
        .and_then(Value::as_object)
    else {
        return AuthSpec::default();
    };
    let Some(name) = requirement.keys().next() else {
        return AuthSpec::default();
    };
    let scheme = document
        .pointer("/components/securitySchemes")
        .or_else(|| document.get("securityDefinitions"))
        .and_then(Value::as_object)
        .and_then(|schemes| schemes.get(name))
        .map(|scheme| resolve_ref(root, scheme));
    let Some(scheme) = scheme else {
        return AuthSpec::default();
    };
    let mut auth = AuthSpec::default();
    let scheme_type = get_str(scheme, "type").unwrap_or("");
    match scheme_type {
        "http" => match get_str(scheme, "scheme").unwrap_or("") {
            "basic" => {
                auth.auth_type = AuthType::BasicAuth;
                auth.username = "{{username}}".to_owned();
                auth.password = "{{password}}".to_owned();
            }
            "digest" => {
                auth.auth_type = AuthType::DigestAuth;
                auth.username = "{{username}}".to_owned();
                auth.password = "{{password}}".to_owned();
            }
            _ => {
                auth.auth_type = AuthType::BearerToken;
                auth.token = "{{token}}".to_owned();
            }
        },
        "basic" => {
            auth.auth_type = AuthType::BasicAuth;
            auth.username = "{{username}}".to_owned();
            auth.password = "{{password}}".to_owned();
        }
        "apiKey" => {
            auth.auth_type = AuthType::ApiKey;
            auth.api_key = get_str(scheme, "name").unwrap_or("api_key").to_owned();
            auth.api_key_value = format!("{{{{{}}}}}", auth.api_key);
            auth.api_key_location = if get_str(scheme, "in") == Some("query") {
                ApiKeyLocation::Query
            } else {
                ApiKeyLocation::Header
            };
        }
        "oauth2" | "openIdConnect" => {
            auth.auth_type = AuthType::BearerToken;
            auth.token = "{{access_token}}".to_owned();
        }
        _ => {}
    }
    auth
}

fn operation_request(
    root: &Value,
    document: &Value,
    path: &str,
    method_str: &str,
    method: MethodChoice,
    path_item: &Value,
    operation: &Value,
) -> OpenApiRequest {
    let base = base_url(document);
    let url_path = replace_path_params(path);
    let url = match base {
        Some(_) => format!("{{{{base_url}}}}{url_path}"),
        None => url_path,
    };

    let params = collect_parameters(path_item, operation, root);
    let mut query_params = Vec::new();
    let mut headers = Vec::new();
    for param in &params {
        let Some(name) = get_str(param, "name") else {
            continue;
        };
        let required = param
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let value = match parameter_value(param, root) {
            Some(value) => value_to_param_string(&value),
            None if required => format!("{{{{{name}}}}}"),
            None => String::new(),
        };
        match get_str(param, "in") {
            Some("query") => query_params.push(KvPair::new(name.to_owned(), value)),
            Some("header") if required || !value.is_empty() => {
                headers.push(KvPair::new(name.to_owned(), value))
            }
            _ => {}
        }
    }

    let (body_type, body, params) = if let Some(request_body) = operation.get("requestBody") {
        openapi3_body(request_body, root)
    } else {
        swagger2_body(document, operation, root)
    };

    let name = get_str(operation, "operationId")
        .map(str::to_owned)
        .or_else(|| get_str(operation, "summary").map(str::to_owned))
        .unwrap_or_else(|| format!("{method_str} {path}"));
    let description = get_str(operation, "description")
        .or_else(|| get_str(operation, "summary"))
        .unwrap_or("")
        .to_owned();
    let tags: Vec<String> = operation
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|tag| !tag.trim().is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let mut spec = RequestDraft::new(&name, None).to_spec();
    spec.url = url;
    spec.method = method;
    spec.query_params = query_params;
    spec.headers = headers;
    spec.description = description;
    spec.tags = tags.clone();
    spec.body_type = body_type;
    spec.body = body;
    spec.params = params;
    spec.auth = auth_from_security(document, operation, root);
    OpenApiRequest { name, spec, tags }
}

/// Converts a YAML value into JSON, stringifying non-string mapping keys (e.g. unquoted
/// response status codes like `200:`) instead of failing the whole import.
fn yaml_to_json(value: serde_yaml::Value) -> Result<Value, String> {
    Ok(match value {
        serde_yaml::Value::Null => Value::Null,
        serde_yaml::Value::Bool(flag) => Value::Bool(flag),
        serde_yaml::Value::Number(number) => {
            if let Some(value) = number.as_i64() {
                Value::from(value)
            } else if let Some(value) = number.as_u64() {
                Value::from(value)
            } else if let Some(value) = number.as_f64() {
                serde_json::Number::from_f64(value)
                    .map(Value::Number)
                    .unwrap_or(Value::Null)
            } else {
                Value::String(number.to_string())
            }
        }
        serde_yaml::Value::String(text) => Value::String(text),
        serde_yaml::Value::Sequence(items) => Value::Array(
            items
                .into_iter()
                .map(yaml_to_json)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        serde_yaml::Value::Mapping(mapping) => {
            let mut object = Map::new();
            for (key, item) in mapping {
                let key = match key {
                    serde_yaml::Value::String(text) => text,
                    serde_yaml::Value::Number(number) => number.to_string(),
                    serde_yaml::Value::Bool(flag) => flag.to_string(),
                    serde_yaml::Value::Null => "null".to_owned(),
                    other => serde_yaml::to_string(&other)
                        .map_err(|err| format!("Invalid OpenAPI YAML key: {err}"))?
                        .trim()
                        .to_owned(),
                };
                object.insert(key, yaml_to_json(item)?);
            }
            Value::Object(object)
        }
        serde_yaml::Value::Tagged(tagged) => yaml_to_json(tagged.value)?,
    })
}

/// Parse an OpenAPI 3.x or Swagger 2.0 document from JSON or YAML text.
pub fn parse_openapi(text: &str) -> Result<ParsedOpenApi, String> {
    let trimmed = text.trim();
    let document: Value = if trimmed.starts_with('{') {
        serde_json::from_str(trimmed).map_err(|err| format!("Invalid OpenAPI JSON: {err}"))?
    } else {
        let yaml: serde_yaml::Value =
            serde_yaml::from_str(trimmed).map_err(|err| format!("Invalid OpenAPI YAML: {err}"))?;
        yaml_to_json(yaml).map_err(|err| format!("Invalid OpenAPI YAML: {err}"))?
    };
    if document.get("openapi").is_none() && document.get("swagger").is_none() {
        return Err("Document is neither OpenAPI 3.x nor Swagger 2.0.".to_owned());
    }

    let title = document
        .pointer("/info/title")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let base = base_url(&document);
    let mut requests = Vec::new();
    let empty_paths = Map::new();
    let paths = document
        .get("paths")
        .and_then(Value::as_object)
        .unwrap_or(&empty_paths);
    for (path, raw_path_item) in paths {
        let path_item = resolve_ref(&document, raw_path_item);
        let operations: Vec<(&str, MethodChoice)> = vec![
            ("get", MethodChoice::Get),
            ("put", MethodChoice::Put),
            ("post", MethodChoice::Post),
            ("delete", MethodChoice::Delete),
            ("options", MethodChoice::Options),
            ("head", MethodChoice::Head),
            ("patch", MethodChoice::Patch),
            ("trace", MethodChoice::Trace),
        ];
        for (method_str, method) in operations {
            let Some(operation) = path_item.get(method_str).filter(|value| !value.is_null()) else {
                continue;
            };
            let operation = resolve_ref(&document, operation);
            requests.push(operation_request(
                &document, &document, path, method_str, method, path_item, operation,
            ));
        }
    }
    if requests.is_empty() {
        return Err("No operations found in OpenAPI document.".to_owned());
    }
    Ok(ParsedOpenApi {
        title,
        base_url: base,
        requests,
    })
}

/// Import parsed OpenAPI requests into the active workspace as a new folder (grouped by tag)
/// and create a `base_url` environment when the document defines servers.
pub fn import_openapi_parsed(s: &mut PostmanState, parsed: ParsedOpenApi) -> u64 {
    let ParsedOpenApi {
        title,
        base_url,
        requests,
    } = parsed;
    let folder_name = title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Imported from OpenAPI")
        .to_owned();
    let waker = s.waker.clone();
    let folder_id = s.take_id();

    let mut groups: Vec<(String, Vec<OpenApiRequest>)> = Vec::new();
    let mut children: Vec<TreeNode> = Vec::new();
    for request in requests {
        let group = request.tags.first().cloned().unwrap_or_default();
        if group.is_empty() {
            children.push(request_node(s, request, &waker));
            continue;
        }
        if let Some((_, members)) = groups.iter_mut().find(|(tag, _)| *tag == group) {
            members.push(request);
        } else {
            groups.push((group, vec![request]));
        }
    }
    for (tag, members) in groups {
        let group_id = s.take_id();
        let group_children = members
            .into_iter()
            .map(|request| request_node(s, request, &waker))
            .collect::<Vec<_>>();
        children.push({
            let mut folder = TreeNode::new_folder(group_id, tag, true);
            if let TreeNode::Folder { children: slot, .. } = &mut folder {
                *slot = group_children;
            }
            folder
        });
    }

    let folder = {
        let mut folder = TreeNode::new_folder(folder_id, folder_name, true);
        if let TreeNode::Folder { children: slot, .. } = &mut folder {
            *slot = children;
        }
        folder
    };
    let _ = crate::state::tree::insert_node(&mut s.active_workspace_mut().tree, None, folder);

    if let Some(base_url) = base_url {
        let env_id = s.take_id();
        let env_name = format!("{} variables", title.as_deref().unwrap_or("OpenAPI").trim());
        let env = Environment {
            id: env_id,
            name: env_name,
            vars: vec![EnvVarRow::new("base_url", base_url)],
        };
        s.active_workspace_mut().environments.push(env);
        s.active_environment_id = Some(env_id);
    }
    folder_id
}

fn request_node(
    s: &mut PostmanState,
    request: OpenApiRequest,
    waker: &Option<rune::Waker>,
) -> TreeNode {
    let id = s.take_id();
    let mut draft = RequestDraft::new(&request.name, waker.clone());
    draft.apply_spec(request.spec, waker.clone());
    TreeNode::Request {
        id,
        name: request.name,
        draft: Box::new(draft),
    }
}

/// Import an OpenAPI 3.x / Swagger 2.0 document from JSON or YAML text.
pub fn import_openapi_text(s: &mut PostmanState, text: &str) -> Result<u64, String> {
    let parsed = parse_openapi(text)?;
    Ok(import_openapi_parsed(s, parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_openapi_json_extracts_operations_and_base_url() {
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
        let parsed = parse_openapi(json).expect("parse openapi json");
        assert_eq!(parsed.title.as_deref(), Some("Test API"));
        assert_eq!(
            parsed.base_url.as_deref(),
            Some("https://api.example.com/v1")
        );
        let requests = parsed.requests;
        assert_eq!(requests.len(), 3);
        let list = &requests[0];
        assert_eq!(list.name, "listUsers");
        assert_eq!(list.spec.method, MethodChoice::Get);
        assert_eq!(list.spec.url, "{{base_url}}/users");
        assert_eq!(list.spec.description, "Returns all users.");
        assert_eq!(requests[1].name, "createUser");
        assert_eq!(requests[1].spec.method, MethodChoice::Post);
        assert_eq!(requests[2].name, "getUser");
        assert_eq!(requests[2].spec.method, MethodChoice::Get);
        assert_eq!(requests[2].spec.url, "{{base_url}}/users/{{id}}");
    }

    #[test]
    fn parse_openapi_parameters_examples_and_refs() {
        let json = r##"
{
  "openapi": "3.0.3",
  "info": { "title": "Real API", "version": "1.0.0" },
  "servers": [ { "url": "https://api.example.com" } ],
  "tags": [ { "name": "users" } ],
  "security": [ { "bearerAuth": [] } ],
  "components": {
    "securitySchemes": { "bearerAuth": { "type": "http", "scheme": "bearer" } },
    "schemas": {
      "UserInput": {
        "type": "object",
        "properties": {
          "name": { "type": "string", "example": "Alice" },
          "role": { "type": "string", "enum": ["admin", "member"] },
          "age": { "type": "integer" }
        }
      }
    }
  },
  "paths": {
    "/users/{id}": {
      "get": {
        "tags": ["users"],
        "operationId": "getUser",
        "parameters": [
          { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } },
          { "name": "expand", "in": "query", "required": true, "schema": { "type": "string" } },
          { "name": "limit", "in": "query", "schema": { "type": "integer", "default": 20 } },
          { "name": "X-Trace", "in": "header", "required": true, "schema": { "type": "string" } }
        ],
        "responses": { "200": { "description": "OK" } }
      },
      "post": {
        "operationId": "createUser",
        "tags": ["users"],
        "requestBody": {
          "content": {
            "application/json": {
              "schema": { "$ref": "#/components/schemas/UserInput" }
            }
          }
        }
      }
    }
  }
}
"##;
        let parsed = parse_openapi(json).expect("parse realistic openapi json");
        assert_eq!(parsed.requests.len(), 2);
        let get = &parsed.requests[0];
        assert_eq!(get.spec.url, "{{base_url}}/users/{{id}}");
        assert_eq!(get.tags, vec!["users".to_owned()]);
        assert_eq!(get.spec.tags, vec!["users".to_owned()]);
        let expand = get
            .spec
            .query_params
            .iter()
            .find(|param| param.name == "expand")
            .expect("expand param");
        assert_eq!(expand.value, "{{expand}}");
        let limit = get
            .spec
            .query_params
            .iter()
            .find(|param| param.name == "limit")
            .expect("limit param");
        assert_eq!(limit.value, "20");
        assert!(get.spec.headers.iter().any(|h| h.name == "X-Trace"));
        assert_eq!(get.spec.auth.auth_type, AuthType::BearerToken);
        assert_eq!(get.spec.auth.token, "{{token}}");

        let post = &parsed.requests[1];
        assert_eq!(post.spec.body_type, BodyType::Json);
        let body: Value = serde_json::from_str(&post.spec.body).expect("JSON body");
        assert_eq!(body["name"], "Alice");
        assert_eq!(body["role"], "admin");
        assert_eq!(body["age"], 0);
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
        let parsed = parse_openapi(yaml).expect("parse openapi yaml");
        assert_eq!(parsed.requests.len(), 1);
        assert_eq!(parsed.requests[0].name, "Health check");
        assert_eq!(parsed.requests[0].spec.method, MethodChoice::Get);
        assert_eq!(parsed.requests[0].spec.url, "{{base_url}}/health");
        assert_eq!(
            parsed.base_url.as_deref(),
            Some("https://api.example.com/v1")
        );
    }

    #[test]
    fn parse_openapi_yaml_tolerates_numeric_status_code_keys() {
        let yaml = r#"
openapi: 3.0.0
info:
  title: Numeric Keys
  version: 1.0
servers:
  - url: https://api.example.com
paths:
  /health:
    get:
      operationId: health
      responses:
        200:
          description: OK
"#;
        let parsed = parse_openapi(yaml).expect("numeric status keys parse");
        assert_eq!(parsed.requests.len(), 1);
        assert_eq!(parsed.requests[0].name, "health");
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
        let parsed = parse_openapi(json).expect("parse openapi json");
        assert_eq!(parsed.requests.len(), 1);
        assert_eq!(parsed.requests[0].spec.url, "/echo");
        assert!(parsed.base_url.is_none());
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
    fn parse_swagger_2_with_parameters_and_body_example() {
        let json = r#"
{
  "swagger": "2.0",
  "info": { "title": "Legacy API", "version": "1.0" },
  "host": "api.example.com",
  "basePath": "/v2",
  "schemes": ["https"],
  "securityDefinitions": { "apiKeyAuth": { "type": "apiKey", "in": "header", "name": "X-API-Key" } },
  "security": [ { "apiKeyAuth": [] } ],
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
        let parsed = parse_openapi(json).expect("parse swagger 2.0");
        assert_eq!(
            parsed.base_url.as_deref(),
            Some("https://api.example.com/v2")
        );
        let requests = parsed.requests;
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].spec.url, "{{base_url}}/items/{{id}}");
        assert_eq!(requests[0].spec.query_params.len(), 1);
        assert_eq!(requests[0].spec.query_params[0].name, "verbose");
        assert_eq!(requests[0].spec.method, MethodChoice::Post);
        assert_eq!(requests[0].spec.headers.len(), 1);
        assert_eq!(requests[0].spec.body_type, BodyType::Json);
        assert!(requests[0].spec.body.contains("\"title\": \"Hello\""));
        assert_eq!(requests[0].spec.auth.auth_type, AuthType::ApiKey);
        assert_eq!(requests[0].spec.auth.api_key, "X-API-Key");
        assert_eq!(requests[0].spec.auth.api_key_value, "{{X-API-Key}}");
    }

    #[test]
    fn swagger_form_data_and_multipart_schemas_become_body_params() {
        let json = r#"
{
  "swagger": "2.0",
  "info": { "title": "Legacy API", "version": "1.0" },
  "host": "api.example.com",
  "paths": {
    "/login": {
      "post": {
        "operationId": "login",
        "consumes": ["application/x-www-form-urlencoded"],
        "parameters": [
          { "name": "user", "in": "formData", "type": "string", "example": "alice" },
          { "name": "remember", "in": "formData", "type": "boolean" }
        ]
      }
    },
    "/upload": {
      "post": {
        "operationId": "upload",
        "consumes": ["multipart/form-data"],
        "parameters": [
          { "name": "title", "in": "formData", "type": "string", "example": "hello" },
          { "name": "avatar", "in": "formData", "type": "file" }
        ]
      }
    }
  }
}
"#;
        let parsed = parse_openapi(json).expect("parse swagger forms");
        let login = &parsed.requests[0];
        assert_eq!(login.name, "login");
        assert_eq!(login.spec.body_type, BodyType::UrlEncoded);
        assert_eq!(login.spec.params[0].name, "user");
        assert_eq!(login.spec.params[0].value, "alice");
        let upload = &parsed.requests[1];
        assert_eq!(upload.name, "upload");
        assert_eq!(upload.spec.body_type, BodyType::MultipartForm);
        assert!(upload.spec.params[0].value == "hello");
        assert!(upload.spec.params[1].is_file);
    }

    #[test]
    fn import_groups_requests_by_tag_and_creates_base_url_environment() {
        let json = r#"
{
  "openapi": "3.0.0",
  "info": { "title": "Test API", "version": "1.0" },
  "servers": [ { "url": "https://api.example.com/v1" } ],
  "paths": {
    "/users": {
      "get": { "operationId": "listUsers", "tags": ["users"] },
      "post": { "operationId": "createUser", "tags": ["users"] }
    },
    "/health": { "get": { "operationId": "health" } }
  }
}
"#;
        let parsed = parse_openapi(json).expect("parse");
        let mut state = PostmanState::default();
        let folder_id = import_openapi_parsed(&mut state, parsed);
        let folder = state
            .active_workspace()
            .tree
            .iter()
            .find(|node| node.id() == folder_id)
            .expect("imported folder");
        assert_eq!(folder.name(), "Test API");
        let TreeNode::Folder { children, .. } = folder else {
            panic!("expected folder");
        };
        assert_eq!(children.len(), 2, "one untagged request and one tag folder");
        assert!(matches!(&children[0], TreeNode::Request { .. }));
        let TreeNode::Folder {
            name,
            children: tagged,
            ..
        } = &children[1]
        else {
            panic!("expected tag folder");
        };
        assert_eq!(name, "users");
        assert_eq!(tagged.len(), 2);
        let env = state.active_environment().expect("base_url environment");
        assert_eq!(env.name, "Test API variables");
        assert_eq!(
            state.active_environment_vars(),
            vec![(
                "base_url".to_owned(),
                "https://api.example.com/v1".to_owned()
            )]
        );
    }
}
