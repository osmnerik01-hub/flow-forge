# FlowForge 0.1.0 — Windows x64

## Artifacts

| File | Description |
| --- | --- |
| `FlowForge_0.1.0_x64-setup.exe` | NSIS installer (per-user install) |
| `FlowForge_0.1.0_x64-portable.zip` | Portable folder with `FlowForge.exe` and `WebView2Loader.dll` |
| `SHA256SUMS.txt` | SHA-256 checksums for the release files |

## Install

Run `FlowForge_0.1.0_x64-setup.exe` and follow the installer. The app installs
for the current user and requires the Microsoft Edge WebView2 runtime.

For the portable build, extract `FlowForge_0.1.0_x64-portable.zip` and run
`FlowForge\FlowForge.exe`. Keep `WebView2Loader.dll` next to the executable.

## Data location

Workflows and execution history are stored in:

```
%APPDATA%\com.flowforge.studio\flowforge.db
```

Reinstalling or updating keeps this database. Removing the
`%APPDATA%\com.flowforge.studio` directory resets the desktop data.

## Verification

```powershell
Get-FileHash -Algorithm SHA256 .\FlowForge_0.1.0_x64-setup.exe
Get-FileHash -Algorithm SHA256 .\FlowForge_0.1.0_x64-portable.zip
```

Compare the output with `SHA256SUMS.txt`.
