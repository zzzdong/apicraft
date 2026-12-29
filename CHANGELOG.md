# Changelog

All notable changes to APICraft will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/), and this project adheres to [Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-29

### Added
- **Unified Import dialog** (`open-import` in the sidebar, code button area in the request bar): paste a cURL command to create and open a new request, paste or choose a Postman Collection v2.1 JSON file, or paste/choose an OpenAPI 3.x / Swagger 2.0 JSON/YAML document
- **Open request tab context menu**: `Save` (flush the workspace to disk immediately), `Save as…` (name dialog that clones the request as a new collection item), `Close tab`, `Close other tabs`, `Close all tabs` and `Duplicate tab`
- **Seven new code generation targets**: Ruby (Net::HTTP), PHP (cURL), Dart (http), Kotlin (HttpURLConnection), Swift (URLSession), C (libcurl) and Raw HTTP/1.1 message — 15 targets in total, now rendered in a syntax-highlighted scrollable code view
- **Variable scopes**: global, collection, folder, environment and local variables with deterministic precedence (Global < Collection < Folder < Environment < Local), secret marking/masking, Postman-compatible environment/globals JSON import/export, and a variable status strip that highlights resolved and unresolved `{{variables}}` plus a variable insertion picker
- **Postman-compatible scripting**: `pm.environment`, `pm.collectionVariables`, `pm.globals`, `pm.variables`, `pm.request`, `pm.response`, `pm.test`, `pm.expect` assertions, `pm.sendRequest` and legacy helpers. Collection/folder pre-request/test scripts and auth now inherit into requests and runner executions; variable writes flow back to their scopes
- **Authentication**: OAuth 2.0 (client credentials, authorization code with PKCE, token refresh/cache), AWS Signature Version 4, JWT inspection in the Bearer panel, and SHA-256 Digest authentication
- **Request editing**: GraphQL body mode (query + JSON variables), binary file body, custom raw Content-Type override, bulk key/value editing dialogs, and per-request overrides for timeout, redirects, TLS verification, proxy and retries
- **Collection runner**: iterations, CSV/JSON data files, delay, fail-fast, retries, live progress and JUnit/JSON/HTML report export, with collection/folder variables, scripts and auth applied to each request
- **Response viewer**: image previews, hex/binary view, body search with match counts, response comparison against the previous response, and saved response examples per request

### Changed
- Sidebar tabs (Collection / History / Environment) now use the same accent-underline style as the request editor sub-tabs
- The request bar icon next to Send now generates code; import lives in the sidebar collection toolbar, with duplicate app-bar code generation removed
- Add-row buttons in Headers, Params, Body (form) and Variables now all sit in the top-right toolbar of their panel
- Windows builds use the GUI subsystem (`windows_subsystem = "windows"`), so no extra console window appears
- Updated `README.md` and `docs/ROADMAP.md` for the expanded import and codegen features

### Fixed
- Response bodies between 64 KiB and the in-memory limit are kept in full instead of being silently truncated to the 64 KiB preview; streamed responses still keep the full body in a temporary file. Temporary response files are also cleaned up after runner requests, Digest retries, write failures and on application exit.
- Deleting the active workspace (including the last remaining workspace) no longer panics when an environment is selected.
- Query parameters are now inserted before URL fragments in compiled requests and Postman exports, and are percent-encoded in exported `raw` URLs. Postman export also preserves inline URL query parameters and IPv6 hosts/ports, and import tolerates string `host`/`path`, object descriptions and null/numeric values.
- Deleting a request or folder now cancels its in-flight transport token and cleans up streamed temporary response files; errors, resets and tab/workspace switches also clean up temporary files.
- Cookies set during a collection run are merged back into the session cookie jar (including deletions); redirect responses store `Set-Cookie` with per-hop URL scoping, send matching cookies on later hops, and only forward credentials to the same origin (custom API key headers included).
- Cookie matching follows RFC 6265 for exact `Path` matches, lowercases `Domain` attributes, rejects `Secure` cookies from insecure origins and evicts expired cookies.
- Code generation now includes the default `Content-Type` that the request compiler adds on send; generated Go snippets import only what they use, avoid `body` redeclaration, and use the real multipart file paths; Ruby multipart escaping and C# custom `Content-Type` are fixed.
- cURL import supports `-F`/`--form` (including `@file`, `;filename=` and `;type=`) so exported multipart cURL commands round-trip with file MIME types and without conflicting Content-Type headers.
- Node.js, Swift and Kotlin code generation escapes quotes and multipart CRLF correctly; the Swift/Kotlin multipart heads no longer produce invalid syntax or double-escaped values.
- Test scripts and response variable extraction read the full streamed body file (up to 16 MiB) instead of only the 64 KiB preview; JSON path extraction supports array indexes and scalar values.
- Redirect resolution normalizes `.`/`..` path segments, `NO_PROXY` handles bracketed IPv6 hosts with ports, and Digest challenge parsing tolerates commas inside quoted values; Digest retries target the final redirected URL and method.
- Multipart header fields and Digest authorization values strip CR/LF to prevent header injection; the import file picker callback no longer panics if the dialog changes while selecting a file.
- Settings theme selector can return to `System`, cookie deletion targets cookie identity rather than a stale index, history replay preserves multipart file fields, auth, tests, docs and response variables, and history snapshots capture the request state at send time.
- OpenAPI YAML imports tolerate unquoted numeric keys (e.g. response status codes); proxy environment handling prefers `HTTP(S)_PROXY` over `ALL_PROXY` and honors the configured `NO_PROXY` list; HTTP clients are cached across requests until connection settings change.

### Technical notes
- 196 unit and headless UI tests
- MSRV: Rust 1.88 (edition 2024)

[0.1.0]: https://github.com/zzzdong/apicraft/releases/tag/v0.1.0

## [0.0.1] - 2026-12-27

### Added
- Initial release of APICraft — a Postman/Hoppscotch-style HTTP client built on Rune, anomaly-rune-ui, tokio and hyper
- **HTTP requests**: GET, HEAD, POST, PUT, DELETE, PATCH, OPTIONS, TRACE and CONNECT via hyper
- **Request editor**: method dropdown, URL bar, multiple concurrent request tabs with independent in-flight state; keyboard shortcuts (Ctrl/Cmd+Enter send, Ctrl/Cmd+N new request, Ctrl/Cmd+W close tab)
- **Params tab**: URL query parameter editor appended to the request URL, plus one-click import of inline `?query` parameters from the URL (decoded, deduplicated)
- **Headers & Auth tabs**: request headers; Basic, Bearer, API Key (header or query) and Digest auth
- **Body types**: none, `application/x-www-form-urlencoded`, `multipart/form-data` (binary-safe file uploads), `application/json`, `application/xml`, `text/html`, `application/javascript` and plain text, with syntax highlighting and automatic Content-Type handling
- **Pre-request scripts**: sandboxed rune-psychoscript VM with `setHeader`, `setQuery`, `getEnv` (250 ms CPU / 64 MiB memory limits)
- **Post-response tests & variables**: `pm.assert` assertions and response variable extraction (JSON path, regex, header) shared with later requests and the collection runner
- **Environment variables**: `{{name}}` substitution in URL, headers and body; per-workspace environments editable from the sidebar; dynamic variables `{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$guid}}` and `{{$randomInt}}`
- **Request Description tab**: edit request documentation and tags; tags and description are persisted, exported to Postman descriptions and matched by sidebar search
- **Proxy**: System environment (`HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/`NO_PROXY`), direct, or custom HTTP proxy with CONNECT tunneling for HTTPS
- **TLS**: Native root certificates via rustls, optional opt-in SSL error ignoring and mTLS client certificates
- **Timeouts & limits**: connect timeout, request timeout, in-memory body limit, max response size cap; large bodies stream to disk; cancel in-flight requests
- **cURL**: Import from cURL commands and export requests as cURL
- **Collections & runner**: OpenAPI 3.x / Swagger 2.0 import (JSON/YAML, local `$ref` resolution, schema-derived request body examples, parameter examples/defaults, security schemes mapped to auth, servers mapped to a `{{base_url}}` environment, tag folders); Postman Collection v2.1 import and workspace export; sidebar collection search/filter; sequential collection runner with shared variables, cookies, per-request tests and cooperative cancellation
- **Code generation**: cURL, Python (`requests`), Node.js (`fetch`), Go (`net/http`), PowerShell, Java (`HttpClient`), C# (`HttpClient`) and Rust (`reqwest`) in a copyable dialog
- **Cookies**: Persistent RFC 6265-style cookie jar (domain/path/secure/expiry) with a manager dialog to inspect and delete cookies
- **History**: persisted, searchable request history (method/URL/status), replay and per-entry delete
- **Workspaces**: multiple workspaces with request folders, drag-and-drop ordering, clone/rename/delete; workspace JSON export/import
- **Response panel**: status pill with duration, response headers panel, content-type aware body rendering (JSON/XML/HTML pretty-printing and raw view), test results tab, copy active view and save response body (in-memory or streamed)
- **Auto-save**: state, settings, cookies and history persisted automatically to disk (`%APPDATA%\APICraft\state.json` on Windows; `APICRAFT_DATA` override)
- **Application icons and version metadata** embedded into the Windows executable
- **Docs & CI/CD**: `README.md`, `CHANGELOG.md`, `docs/ROADMAP.md`; GitHub Actions for formatting, clippy and tests on pushes/PRs, and Windows release packaging on version tags

### Changed
- Runner results have a single source of truth on `PostmanState`; runner work executes on the `Latest` worker pool.
- State file loads older files without cookie/history fields via serde defaults.
- Introduced a canonical `RequestSpec` / `CompiledRequest` model (`src/state/spec.rs`) as the single source of truth for persistence, cloning, imports, cURL export and code generation; removed duplicated field-by-field request conversions.
- HTTP execution now consumes compiled requests (binary-safe `Vec<u8>` bodies) and tracks the final URL after redirects for cookie scoping.
- Unified Headers/Params editors, history panels and file-import result handling in the UI; response tab state is now a typed enum; all code-generation targets are selectable from the app bar.

### Fixed
- Multipart file uploads now preserve binary bytes and report unreadable files instead of embedding an error string in the body.
- Cookie jar parses `Path`, `Domain`, `Max-Age`, `Expires`, `Secure` and `HttpOnly`, applies `Set-Cookie` once per response, and uses the final redirected URL.
- History replay restores the captured request (method, URL, headers, query, body) instead of copying response headers/body into the request editor.
- Digest auth qop selection and RFC 2617 no-qop response hash; proxy CONNECT reads byte-exactly so TLS handshake bytes are never buffered away.
- Code generation handles auth, form/multipart bodies, query parameters and escaping; generated Go no longer shadows `net/url`.
- Swagger 2.0 documents, path-level parameters and request-body examples are supported on import; cURL `-G` query parameters are preserved.
- The Windows executable now actually embeds its icon and `VERSIONINFO` resource (the previous `embed-resource` v3 call discarded the compilation result, and the backslash icon path was mis-parsed by `RC.EXE`).

### Technical notes
- `#![forbid(unsafe_code)]`
- 134 unit and integration tests
- MSRV: Rust 1.88 (edition 2024)
- Release profile enables `codegen-units = 1` and `panic = "abort"` for smaller/faster binaries

[0.0.1]: https://github.com/zzzdong/apicraft/releases/tag/v0.0.1
