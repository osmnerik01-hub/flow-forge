fn main() {
    // On the GNU Windows target, tauri-build uses embed-resource, which looks
    // for `windres` on PATH. The local MinGW-w64 toolchain provides it in the
    // same directory as the configured C compiler (CC in .cargo/config.toml),
    // so make that directory visible for the duration of this build script.
    if std::env::var("TARGET")
        .map(|target| target.contains("windows-gnu"))
        .unwrap_or(false)
    {
        if let Ok(cc) = std::env::var("CC") {
            if let Some(bin) = std::path::Path::new(&cc).parent() {
                let bin = bin.to_string_lossy();
                let current = std::env::var("PATH").unwrap_or_default();
                if !current
                    .split(';')
                    .any(|entry| entry.eq_ignore_ascii_case(&bin))
                {
                    std::env::set_var("PATH", format!("{bin};{current}"));
                }
            }
        }
    }
    tauri_build::build()
}
