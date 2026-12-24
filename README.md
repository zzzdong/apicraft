# APICraft

A modern HTTP client for API testing and debugging, built on **Rune**, **anomaly-rune-ui**, **tokio** and **hyper**.

![APICraft screenshot](docs/screenshot.png)

## Features

- **HTTP requests**: GET, HEAD, POST, PUT, DELETE, PATCH, OPTIONS, TRACE, CONNECT via hyper
- **Body types**: none, `application/x-www-form-urlencoded`, `multipart/form-data`, `application/json`, plain text
- **Params tab**: URL query parameters, always appended to the request URL
- **Pre-request scripts**: Sandboxed rune-psychoscript VM with `setHeader`, `setQuery`, `getEnv` (250 ms CPU / 64 MiB memory limits)
- **Environment variables**: `{{name}}` substitution in URL, headers and body
- **Proxy**: System environment (`HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`), direct, or custom HTTP proxy with CONNECT tunneling for HTTPS
- **TLS**: Native root certificates via rustls, with optional opt-in SSL error ignoring
- **Timeouts & limits**: Connect timeout, request timeout, in-memory body limit, max response size cap; large bodies stream to disk
- **cURL**: Import from cURL commands and export requests as cURL
- **Workspaces**: Multiple workspaces with request folders, environments, import/export JSON
- **Auto-save**: State is automatically persisted to disk
- **Request tabs**: Multiple concurrent requests, each with independent in-flight state

## Building

```bash
cargo build --release
```

The release binary is at `target/release/apicraft.exe`.

### Prerequisites

- Rust 1.82+ (edition 2024)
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
```

## Project Structure

```
src/
  main.rs         # Application entry
  app.rs          # Scenes, lifecycle, root view
  curl.rs         # cURL import/export
  store.rs        # Versioned JSON persistence
  util.rs         # Shared utilities (base64)
  net/
    client.rs     # hyper client with proxy routing & TLS
    tls.rs        # rustls configuration
    mod.rs        # Shared tokio runtime
  state/
    mod.rs        # PostmanState: workspaces, environments, actions
    draft.rs      # Request draft, body types, params, send/poll
    http.rs       # HTTP execution, pre-request scripts, variable substitution
    method.rs     # HTTP methods
    settings.rs   # Network settings
    tree.rs       # Collection tree
  ui/
    app_bar.rs    # Top app bar
    dialog.rs     # Modal dialogs
    request.rs    # Request tabs, URL bar, Params/Body/Script panels
    response.rs   # Response panel (headers + body by content type)
    sidebar.rs    # Left sidebar (workspace, tree, environments)
    context_menu.rs
    pickers.rs
    mod.rs
tests/
  features.rs     # Integration tests (proxy, settings, cURL, streaming, timeouts)
  http.rs         # HTTP request tests
  ui.rs           # UI interaction tests
  workspace.rs    # Workspace management tests
  mod.rs          # Test server & runtime helpers
assets/
  icons/          # Application icons (api-launch.ico, api-launch.png, ...)
```

## Contributing

Contributions are welcome! Please open issues or pull requests on GitHub.

## License

MIT License. See [LICENSE](LICENSE) for details.
