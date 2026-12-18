# FlowForge

Visual Workflow Automation Studio — a local-first Windows desktop app built with
Tauri 2, React + TypeScript (Vite) and a Rust workflow execution engine.

## Structure

```
flow-forge/
├─ Cargo.toml                  # Rust workspace
├─ rust-toolchain.toml         # pinned to the GNU host toolchain
├─ .cargo/
│  └─ config.toml.example      # example local MinGW-w64 toolchain configuration
├─ release/                    # prebuilt Windows release artifacts
├─ docs/RELEASE.md             # release guide and checklist
├─ plugins/example-tools/      # example developer plugin
├─ frontend/                   # React + Vite studio UI
│  └─ src/
│     ├─ App.tsx              # shell: dashboard, editor, library, executions, templates, settings
│     ├─ engine.ts            # browser execution mirror + graph validation/topo sort
│     ├─ nodeLibrary.ts       # node catalog shared by palette, inspector and library
│     ├─ storage.ts           # local persistence (workflows, executions, settings)
│     ├─ templates.ts         # starter workflows
│     ├─ types.ts             # typed DTOs mirroring the Rust contracts
│     └─ components/          # Canvas, Inspector, Editor, Executions
└─ src-tauri/                 # Rust core + Tauri shell
   └─ src/
      ├─ domain.rs            # Workflow / NodeInstance / Edge / Port / schema version
      ├─ graph.rs             # validation, cycle detection, topological levels
      ├─ registry.rs          # NodeDefinition + NodeExecutor contract + registry
      ├─ nodes.rs             # built-in node library
      ├─ execution.rs         # scheduler, retries, timeout, cancellation, events
      ├─ context.rs           # envelopes, execution state, cancellation, events
      ├─ persistence.rs       # SQLite (SQLx) workflow + execution history repository
      ├─ plugins.rs           # plugin manifest, discovery, compatibility, enable/disable
      ├─ scripting.rs         # subprocess script runtimes with limits and policy
      ├─ commands.rs          # typed Tauri command contract
      └─ lib.rs               # app entry point + test suite
```

## Architecture principles

- **The canvas is only the editor.** Execution lives in Rust; the workflow
  document is a domain model independent from canvas coordinates (positions are
  an optional presentation hint).
- **Typed contracts.** The UI and backend share versioned DTOs
  (`schema_version`, port data types, envelope metadata).
- **Node-agnostic engine.** `NodeExecutor` is the only contract the engine
  knows; node types are resolved through `NodeRegistry`.
- **Observable execution.** Every run produces a state machine result
  (`queued/running/succeeded/failed/skipped/cancelled/timed_out`) plus streamed
  `ExecutionEvent`s and per-node records (timings, attempts, outputs, errors).
- **Safe by default.** File nodes are sandboxed to the workspace root with
  lexical path-traversal protection; outputs are size-limited; workflows are
  schema-checked before execution.

## Built-in nodes

Trigger (manual) · Data (set variable, JSON parse, JSON get, merge, filter) ·
Logic (if, switch, delay) · File (read, write, list directory, copy/move) ·
Utility (UUID, date/time, string ops, number ops).

## Development

Frontend:

```bash
cd frontend
npm install
npm run dev        # Vite dev server
npm run build      # production build to frontend/dist
npm test           # Vitest unit/component tests
npm run test:e2e   # Playwright editor flow (starts Vite when E2E_BASE_URL is unset)
```

Rust core and desktop shell:

```bash
cargo build
cargo test
```

Windows installer (NSIS):

```powershell
# from the repository root
.\frontend\node_modules\.bin\tauri build --bundles nsis
```

The project builds with the GNU host toolchain and requires a complete
MinGW-w64 toolchain (linker, assembler, `dlltool`, `windres`, `ar`, `ranlib`).
If those tools are not on `PATH`, copy `.cargo/config.toml.example` to
`.cargo/config.toml` (git-ignored) and adjust the paths for your machine.
Rust tests, frontend tests and the Playwright suite all run locally.

## Install and data

Run `release/FlowForge_<version>_x64-setup.exe` (per-user install), or extract
`release/FlowForge_<version>_x64-portable.zip` for a portable build. Workflows
and execution history are stored in
`%APPDATA%\com.flowforge.studio\flowforge.db`, which is preserved across
reinstalls and uninstalls. See `release/README.md` and `docs/RELEASE.md` for
artifact details, the release checklist, installer configuration and known
issues.

## Status

Implemented across the development plan: project foundation, design system and
app shell, visual node editor, workflow domain model and SQLite persistence,
execution engine with retries/timeouts/cancellation, built-in node library
(including HTTP, bounded Loop, SQLite Query, Code and Plugin nodes), execution
monitor, plugin discovery/management, templates and import/export, frontend
component tests, Playwright E2E coverage, Rust security/performance tests and
the Windows NSIS packaging configuration.
