# Changelog

All notable changes to APICraft will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/), and this project adheres to [Semantic Versioning](https://semver.org/).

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
- 47 unit and integration tests
- Release profile enables LTO, `codegen-units = 1`, and `panic = "abort"` for smaller/faster binaries
