# FlowForge Release Guide

## Prerequisites

- Windows 11 with the WebView2 runtime
- Node.js 18+ (frontend)
- Rust stable with a working GNU linker/assembler toolchain (MinGW-w64
  `gcc`, `dlltool`, `windres`, `ar`, `ranlib`). If these tools are not on
  `PATH`, copy `.cargo/config.toml.example` to `.cargo/config.toml`
  (git-ignored) and set the paths for your machine.
- Tauri CLI 2 (installed as a frontend dev dependency: `@tauri-apps/cli`)

## Build and package

```powershell
# 1. Frontend production assets
cd frontend
npm install
npm run build

# 2. Rust core + desktop shell
cd ..
cargo build

# 3. Windows installer (NSIS) - run from the repository root
.\frontend\node_modules\.bin\tauri build --bundles nsis
```

The installer is written to:

```
target/release/bundle/nsis/FlowForge_<version>_x64-setup.exe
```


Use `.\frontend\node_modules\.bin\tauri build --debug --bundles nsis` for a
debug-profile bundle (artifact under `target/debug/bundle/nsis/`).

`src-tauri/tauri.conf.json` points `build.frontendDist` at `../frontend/dist`,
so step 1 must succeed before packaging. Copy the resulting installer into
`release/` before publishing a release.

When publishing binaries, build with local source paths remapped and symbols
stripped so machine-specific paths are not embedded in the executable, for
example:

```powershell
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=/build"
$env:CARGO_PROFILE_RELEASE_STRIP = "symbols"
```

Combine these with the `dlltool` rustflag when using a local MinGW-w64
configuration.

## Installer configuration

- Identifier: `com.flowforge.studio`
- Product name: `FlowForge`
- Bundle target: NSIS (`bundle.targets = ["nsis"]`); MSI can be enabled when the
  WiX toolset is available.
- Install mode: `currentUser`
- Icons: `src-tauri/icons/32x32.png`, `128x128.png`, `icon.ico`

## Data and log locations

| Item | Location |
| --- | --- |
| Workflow database | `%APPDATA%\com.flowforge.studio\flowforge.db` |
| Execution history | same SQLite database (`executions` table) |
| UI preferences / drafts | WebView local storage for the app origin |
| Crash logs | stderr of the app process; attach when filing issues |

The installer and uninstaller do not remove `%APPDATA%\com.flowforge.studio`,
so reinstalling or updating keeps workflows and execution history. Removing the
directory manually is the only way to reset the desktop data.

## Release checklist

- [ ] `npm run build` passes in `frontend`
- [ ] `npm test` passes in `frontend` (unit/component tests)
- [ ] `npm run test:e2e` passes in `frontend` (Playwright editor flow)
- [ ] `cargo build` passes at the workspace root and in `src-tauri`
- [ ] `cargo test` passes at the workspace root and in `src-tauri`
- [ ] Manual smoke test: create workflow → add/connect nodes → validate → run →
      inspect outputs → save → reopen
- [ ] Import/export round-trip of a workflow JSON file
- [ ] NSIS installer produced and launches on a clean Windows 11 profile
- [ ] Reinstall keeps `flowforge.db` intact
- [ ] Version bumped consistently in `src-tauri/Cargo.toml`,
      `frontend/package.json` and `src-tauri/tauri.conf.json`
      (enforced by `frontend/src/version.test.ts`)
- [ ] Release notes updated

## Known issues

- The Rust build requires a complete linker/assembler toolchain. If the GNU
  target cannot find `as.exe` or `dlltool.exe`, install a full MinGW-w64
  toolchain and point the git-ignored `.cargo/config.toml` at it using
  `.cargo/config.toml.example` as a template.
- The HTTPS node is limited to plain HTTP in the desktop engine (TLS is not
  enabled in this build).
- Code node runtimes execute in a subprocess with a restrictive policy; they
  are not a hardened OS sandbox yet.
- The Playwright suite uses the installed Chrome channel and needs port 5173
  free (or an existing dev server on it).
