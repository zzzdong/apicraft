# Changelog

All notable changes to APICraft will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/), and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- **OpenAPI import v2**: local `$ref` resolution, schema-derived request body examples (object/array/primitive/allOf/oneOf), parameter examples/defaults, security schemes mapped to AuthSpec (Basic/Bearer/API Key/Digest/OAuth stub), server URL mapped to a `{{base_url}}` environment, requests grouped into folders by first tag, and form/multipart bodies from Swagger 2 parameters.
- **Body types**: `application/xml`, `text/html` and `application/javascript` raw bodies with syntax highlighting, matching code generation, Postman import/export and OpenAPI content-type mapping.
- **Request Description tab**: edit request documentation and tags; tags and description are persisted, exported to Postman descriptions, and matched by sidebar search.
- **History UX**: search history by method/URL/status, delete individual entries, and an empty-filter state.
- **Collection runner cancellation**: cooperative cancel button while running, cancelled runs land with a `cancelled` marker in the summary.
- **Collection runner**: run a folder (or request) sequentially with the active environment, shared pre-request scripts, extracted variables, cookies and post-response tests; results open in a runner dialog with per-request status and pass/fail summary.
- **Cookie manager**: `Cookies` dialog from the app bar (with a list of stored cookies, flags, delete/clear all); cookies and request history are now persisted in the state file.
- **Postman Collection v2.1 export** for the active workspace (button in the workspace file row); Postman import now strips query strings into Params, detects JSON raw bodies, maps collection variables to a dedicated environment, and supports structured API key location and digest auth.
- **Code generation**: 4 new targets (PowerShell, Java `HttpClient`, C# `HttpClient`, Rust `reqwest`) alongside cURL, Python, Node.js and Go; code is shown in a copyable dialog. Generators are split into per-language modules under `src/codegen/`.
- **Dynamic variables**: `{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$guid}}` and `{{$randomInt}}` resolve during substitution.
- **Params ↔ URL helper**: Params tab action that moves inline query parameters from the URL into the query table (decoded, deduplicated).
- **Sidebar search/filter** for the collection tree, including automatic expansion of matching folders and an empty-result state.
- **Environment management in sidebar**: edit/delete buttons per environment and a `No environment` row.
- **Usability**: Cancel button for in-flight requests, save response body for in-memory responses (not just streamed files), Ctrl/Cmd+N new request and Ctrl/Cmd+W close tab shortcuts.
- `docs/ROADMAP.md`: re-planned goals, competitor gap analysis and milestone plan.

### Changed
- Runner results have a single source of truth on `PostmanState`; runner work executes on the `Latest` worker pool.
- State file loads older files without cookie/history fields via serde defaults.
- Introduced a canonical `RequestSpec` / `CompiledRequest` model (`src/state/spec.rs`) as the single source of truth for persistence, cloning, imports, cURL export and code generation; removed duplicated field-by-field request conversions.
- HTTP execution now consumes compiled requests (binary-safe `Vec<u8>` bodies) and tracks the final URL after redirects for cookie scoping.
- Unified Headers/Params editors, history panels and file-import result handling in the UI; response tab state is now a typed enum; all four code-generation targets are selectable from the app bar.

### Fixed
- Multipart file uploads now preserve binary bytes and report unreadable files instead of embedding an error string in the body.
- Cookie jar parses `Path`, `Domain`, `Max-Age`, `Expires`, `Secure` and `HttpOnly`, applies `Set-Cookie` once per response, and uses the final redirected URL.
- History replay restores the captured request (method, URL, headers, query, body) instead of copying response headers/body into the request editor.
- Digest auth qop selection and RFC 2617 no-qop response hash; proxy CONNECT reads byte-exactly so TLS handshake bytes are never buffered away.
- Code generation handles auth, form/multipart bodies, query parameters and escaping; generated Go no longer shadows `net/url`.
- Swagger 2.0 documents, path-level parameters and request-body examples are supported on import; cURL `-G` query parameters are preserved.

## [0.0.1] - 2026-12-25

### Added
- Initial release of APICraft — a Postman/Hoppscotch-style HTTP client built on Rune, anomaly-rune-ui, tokio and hyper
- HTTP methods: GET, HEAD, POST, PUT, DELETE, PATCH, OPTIONS, TRACE, CONNECT
- Request editor: method dropdown, URL bar, Send button (Ctrl+Enter / Cmd+Enter)
- **Params tab**: URL query parameter editor, always appended to the request URL
- **Body types**: none, `application/x-www-form-urlencoded`, `multipart/form-data`, `application/json`, plain text — with automatic Content-Type header insertion
- **Pre-request scripts**: sandboxed rune-psychoscript VM with `setHeader`, `setQuery`, `getEnv` (250 ms CPU / 64 MiB memory limits)
- **Environment variables**: `{{name}}` substitution in URL, headers and body
- **Proxy**: system environment (`HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`), direct, or custom HTTP proxy with CONNECT tunneling for HTTPS
- **TLS**: native root certificates via rustls, with optional opt-in SSL error ignoring
- **Timeouts & limits**: connect timeout, request timeout, in-memory body limit, max response size cap; large bodies stream to disk
- **cURL**: import from cURL commands and export requests as cURL
- **Workspaces**: multiple workspaces with request folders and environments; JSON import/export
- **Auto-save**: state automatically persisted to disk (`%APPDATA%\APICraft\state.json` on Windows; `APICRAFT_DATA` override)
- **Request tabs**: multiple concurrent requests, each with independent in-flight state
- **Response panel**: status pill with duration (e.g. `200 OK · 145 ms`), response headers panel, content-type aware body rendering (JSON pretty-printed)
- **MIT license**, `README.md`, `CHANGELOG.md`
- **Application icons**: `api-launch.ico` and `api-launch.png` in multiple sizes (16/24/32/48/64/128/256)
- **CI/CD**: GitHub Actions for build/test on PRs, and Windows release packaging on tags

### Technical notes
- `#![forbid(unsafe_code)]`
- 134 unit and integration tests
- Release profile enables LTO, `codegen-units = 1`, and `panic = "abort"` for smaller/faster binaries
