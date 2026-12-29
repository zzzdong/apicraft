# APICraft

A modern HTTP client for API testing and debugging, built on **Rune**, **anomaly-rune-ui**, **tokio** and **hyper**.

## Features

- **HTTP requests**: GET, HEAD, POST, PUT, DELETE, PATCH, OPTIONS, TRACE, CONNECT via hyper
- **Body types**: none, `application/x-www-form-urlencoded`, `multipart/form-data`, `application/json`, `application/xml`, `text/html`, `application/javascript`, plain text
- **Params tab**: URL query parameters appended to the request, plus one-click import of inline `?query` parameters from the URL
- **Pre-request scripts**: Sandboxed rune-psychoscript VM with `setHeader`, `setQuery`, `getEnv` (250 ms CPU / 64 MiB memory limits)
- **Environment variables**: `{{name}}` substitution in URL, headers and body, plus dynamic variables `{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$guid}}`, `{{$randomInt}}`
- **Proxy**: System environment (`HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`), direct, or custom HTTP proxy with CONNECT tunneling for HTTPS
- **TLS**: Native root certificates via rustls, with optional opt-in SSL error ignoring and mTLS client certificates
- **Timeouts & limits**: Connect timeout, request timeout, in-memory body limit, max response size cap; large bodies stream to disk; cancel in-flight requests
- **cURL**: Import from cURL commands and export requests as cURL
- **Collections & runner**: Import OpenAPI 3.x / Swagger 2.0 (JSON/YAML, `$ref`/schema examples, security schemes, servers → `base_url` environment, tag folders) and Postman Collection v2.1; export workspaces as Postman Collection v2.1; run collections with iterations, CSV/JSON data files, delay, fail-fast, retries, live progress, JUnit/JSON/HTML reports and inheritance of collection/folder variables, scripts and auth
- **Code generation**: cURL, Python (requests), Node.js (fetch), Go (net/http), PowerShell, Java (HttpClient), C# (HttpClient), Rust (reqwest), Ruby (Net::HTTP), PHP (cURL), Dart (http), Kotlin (HttpURLConnection), Swift (URLSession), C (libcurl) and raw HTTP/1.1 message in a copyable dialog
- **Cookies**: Persistent cookie jar with a manager dialog to inspect and delete cookies
- **Workspaces**: Multiple workspaces with request folders, collection search, request description/tags, environment editing, searchable/deletable history, import/export JSON
- **Auto-save**: State, cookies and history are automatically persisted to disk
- **Request tabs**: Multiple concurrent requests, each with independent in-flight state; keyboard shortcuts (Ctrl/Cmd+Enter send, Ctrl/Cmd+N new request, Ctrl/Cmd+W close tab)

## Download

Prebuilt Windows packages are published on the [Releases](https://github.com/zzzdong/apicraft/releases) page. Download `apicraft-v<version>-windows-x64.zip`, extract it and run `apicraft.exe` — no installer or runtime is required.

## Building

```bash
cargo build --release
```

The release binary is at `target/release/apicraft.exe`.

### Prerequisites

- Rust 1.88+ (edition 2024, `let` chains)
- Windows (primary target), macOS and Linux should work where the Rune GUI stack supports them

## Running

```bash
cargo run
```

Or run the built binary directly:

```bash
.\target\release\apicraft.exe
```

## Configuration

Network settings (proxy, SSL, timeouts, limits) are available via **Settings** in the top bar and persisted automatically.

State is saved to `%APPDATA%\APICraft\state.json` on Windows (override with `APICRAFT_DATA` environment variable).

## Testing

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## Project Structure

```
docs/
  ROADMAP.md      # Project plan, gap analysis and milestones
src/
  main.rs         # Application entry
  app.rs          # Scenes, lifecycle, root view, keyboard shortcuts
  codegen/        # Per-language code generators (14 languages + raw HTTP message)
  curl.rs         # cURL import/export from the canonical request spec
  openapi.rs      # OpenAPI 3.x / Swagger 2.0 import
  postman.rs      # Postman Collection v2.1 import/export
  runner.rs       # Sequential collection runner over the canonical request model
  store.rs        # Versioned JSON persistence (workspaces, settings, cookies, history)
  util.rs         # Shared utilities (base64)
  net/
    client.rs     # hyper client with proxy routing & TLS
    tls.rs        # rustls configuration (native roots, no-verify, mTLS)
    mod.rs        # Shared tokio runtime
  state/
    mod.rs        # PostmanState: workspaces, environments, actions, cookie session
    spec.rs       # Canonical RequestSpec/CompiledRequest model and compilation pipeline
    draft.rs      # Editable request widgets, scripts, cookies, history
    http.rs       # HTTP execution, redirects, pre/post scripts, substitution
    method.rs     # HTTP methods
    settings.rs   # Network settings
    tree.rs       # Collection tree
  ui/
    app_bar.rs    # Top app bar, environment & codegen target pickers
    dialog.rs     # Modal dialogs
    request.rs    # Request tabs, URL bar, Headers/Params/Body/Script/Auth/Tests/Variables
    response.rs   # Response panel (headers + body by content type)
    sidebar.rs    # Left sidebar (workspace, tree, history, environments)
    context_menu.rs
    pickers.rs
    mod.rs        # Shared UI helpers (status tones, history list, icon buttons)
  tests/
    mod.rs        # Headless test server & runtime helpers
    features.rs   # Proxy, settings, cURL, streaming, cookies, redirects
    http.rs       # HTTP request & script tests
    ui.rs         # Layout and interaction tests
    workspace.rs  # Workspace management tests
    regressions.rs# Compilation, binary upload, replay, codegen, import regressions
    runner.rs     # Collection runner and variable sharing tests
assets/
  icons/          # Application icons (api-launch.ico, api-launch.png, ...)
```

## Contributing

Contributions are welcome! Please open issues or pull requests on GitHub.

## License

MIT License. See [LICENSE](LICENSE) for details.
