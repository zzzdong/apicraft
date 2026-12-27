# APICraft Roadmap

Re-planned from the current implementation (post-unification `RequestSpec`/`CompiledRequest`
architecture). The goal is to reach feature parity with mainstream API clients (Postman,
Hoppscotch, Bruno, Insomnia) where it matters most for everyday work, while keeping the codebase
clean and modular.

## Principles

- **One canonical request model.** `RequestSpec` → `CompiledRequest` is the single path for
  sending, cURL export, code generation and collection runners. New features extend this pipeline
  instead of adding parallel representations.
- **Core is UI-independent.** Execution, scripting, cookies, runner, import/export and code
  generation are pure Rust modules under `src/` that can be tested headlessly and reused by a
  future CLI.
- **Small, focused modules.** Each language generator has its own module; the collection runner
  is its own module and reports plain data results.
- **Non-blocking UI.** Network and runner work runs on Rune's `Latest` worker pool; state updates
  land on the UI thread.
- **Quality gates.** `cargo test`, `cargo clippy --all-targets`, `cargo fmt --check`, no unsafe
  code (`#![forbid(unsafe_code)]`).

## Current status

Implemented and covered by the headless test suite (125 tests):

- **Requests:** 9 HTTP methods; params, headers, auth (Basic, Bearer, API Key, Digest); bodies
  (none, urlencoded, multipart with binary files, JSON, raw text); `{{var}}` substitution
  including dynamic variables (`{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$guid}}`,
  `{{$randomInt}}`); import of URL query strings into the Params table.
- **Transport & safety:** hyper HTTP/1.1 + HTTP/2, TLS via rustls/native roots, opt-in invalid
  cert ignore, mTLS client certificates, system/custom proxy with CONNECT tunneling, timeouts,
  response size cap, streaming large responses to disk, in-flight cancellation.
- **Scripts & variables:** sandboxed pre-request scripts (`setHeader`, `setQuery`, `getEnv`),
  post-response assertions (`pm.assert`), response variable extraction (JSON path, regex,
  header) shared with later requests and the collection runner.
- **Collections & execution:** workspaces, folders, drag-and-drop ordering, clone/rename/delete,
  request tabs, collection search/filter, **collection runner** with per-request status/tests and
  shared variables/cookies.
- **Persistence:** auto-save, versioned state, cookies and request history persisted, workspace
  JSON import/export, **Postman Collection v2.1 export** and improved import (JSON body
  detection, structured query params, collection variables → environment).
- **Response viewing:** format-aware pretty printing (JSON/XML/HTML), Raw/Headers/Test Results
  tabs, copy active view, save response (streamed or in-memory), status/time/size metrics.
- **Interop & codegen:** cURL import/export, OpenAPI 3.x / Swagger 2.0 import, Postman import,
  code generation dialog with copy for 8 targets: cURL, Python, Node.js, Go, PowerShell, Java,
  C#, Rust.
- **Cookies:** RFC 6265-style jar (domain/path/secure/expiry), cookie manager dialog to inspect
  and delete cookies.
- **Usability:** Cancel button while sending, Ctrl/Cmd+Enter send, Ctrl/Cmd+N new request,
  Ctrl/Cmd+W close tab, sidebar environment edit/delete and "No environment" selection.

## Gap analysis vs. mainstream clients

| Area | Postman / Hoppscotch / Bruno / Insomnia | APICraft today | Priority |
| --- | --- | --- | --- |
| Request auth | OAuth 2.0, AWS SigV4, Hawk, etc. | Basic, Bearer, API Key, Digest | P1 |
| Body types | Raw with content-type picker (XML/HTML/JS), binary file body, GraphQL | JSON + text; form types | P0 |
| Collections | Folder/collection auth & scripts inheritance, per-folder variables | Flat requests + runner | P0 |
| Collection runner | Iterations, data files, parallel, live progress, stop | Sequential, async, full summary | P1 |
| OpenAPI import | Generated examples from schemas, `$ref`, security schemes, servers → env | Operations/params/example bodies | P0 |
| Response viewing | Image preview, binary hex view, response search, saved examples | Text formats + test results | P0 |
| Scripting API | Full `pm.*` API (env/variables/request/response/test/expect) | `setHeader`/`setQuery`/`getEnv`, `pm.assert`, response variables | P1 |
| Code generation | 15+ languages/frameworks, editable output | 8 languages in a dialog | P1 |
| Environments | Multiple envs/globs, secrets, dynamic vars, edit from sidebar | Per-workspace envs, edit/delete, dynamic vars | P0 done |
| Cookies | Manager, persisted, import/export | Manager, persisted | P1 |
| History | Persisted, searchable, replay | Persisted + replay | P1 |
| Workspaces | Git-friendly files, cloud sync | JSON workspace export/import | P2 |
| Protocols | WebSocket, SSE, gRPC, GraphQL subscriptions | HTTP only | P2 |

## Milestones

### M1 — Everyday completeness (done in this iteration)

Collection runner, cookie manager + persistence, Postman v2.1 export + import improvements,
dynamic variables, URL query import into Params, 8 codegen targets with copy dialog, cancel
in-flight requests, save in-memory responses, sidebar search, environment management in sidebar,
keyboard shortcuts, per-language codegen modules.

### M2 — Collection modeling & API exploration (next)

1. **Folder/collection-level auth and pre-request scripts** with request-level override.
2. **OpenAPI import v2:** resolve `$ref`, synthesize body examples from schemas, map
   `securitySchemes` to `AuthSpec`, create an environment from `servers`, group by tags.
3. **Body types & content types:** raw body content-type picker (XML, HTML, JavaScript, YAML),
   binary file body, GraphQL body mode.
4. **Response viewer:** image preview for image content types, binary/hex notice, body search.
5. **Request metadata UI:** description and tags editing/surfacing in the sidebar.
6. **History UX:** search/filter, per-workspace history, delete single entry, copy/export.

### M3 — Runner, scripting & automation

1. **Runner UX:** progress/cancel, iterations and JSON/CSV data files, global assertions summary,
   export run report.
2. **Script API compatibility layer:** `pm.environment.get/set`, `pm.variables`,
   `pm.response.json()`, `pm.test`, `pm.expect` basics, post-response variables; keep the
   sandbox limits.
3. **CLI / headless runner** reusing `src/runner.rs` and the collection importers.
4. **Per-request settings override:** timeout, redirect policy, TLS verify, proxy.
5. **OAuth 2.0 helper:** authorization code + client credentials token fetch/cache.

### M4 — Interop & protocols

1. Codegen expansion: Ruby, PHP, Dart, Kotlin, Swift, C (libcurl), raw HTTP message.
2. Collection import: Insomnia export, HAR import, Postman environment export/import.
3. Workspace as git-friendly collection files (Bruno-style) alongside JSON auto-save.
4. WebSocket / Server-Sent Events client tab, GraphQL request mode.
5. gRPC (reflection + proto import) as a separate protocol module.

### M5 — Team & scale (exploratory)

Cloud/workspace sync, shared environments with secret masking, mock server, CI/Action runner
integration, plugin/scripting extensions.

## Definition of done for each feature

- Core logic in a UI-independent module with unit tests where possible.
- Headless UI interaction test for each new dialog/action (`Runtime` click/find).
- Workspace/state round-trip test when persisted fields are added (backward-compatible serde
  defaults, no state version bump that rejects old files).
- `cargo test`, `cargo clippy --all-targets`, `cargo fmt --check` clean.
