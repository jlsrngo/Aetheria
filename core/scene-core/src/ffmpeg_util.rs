//! Self-contained FFmpeg binary discovery & hidden-console process helper for `scene-core`.
//!
//! Keeps `scene-core` completely free of dependencies on `llm-runtime` or `studio-host`.

use std::path::PathBuf;

/// Prevents spawning visible console windows on Windows when invoking FFmpeg subprocesses.
pub fn configure_hidden_std_command(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

#[cfg(windows)]
fn windows_local_appdata_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !p.as_os_str().is_empty() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app.trim();
        if !trimmed.is_empty() {
            push_unique(PathBuf::from(trimmed));
        }
    }
    if let Ok(roaming) = std::env::var("APPDATA") {
        let trimmed = roaming.trim();
        if !trimmed.is_empty() {
            if let Some(parent) = PathBuf::from(trimmed).parent() {
                push_unique(parent.join("Local"));
            }
        }
    }
    if let Ok(username) = std::env::var("USERNAME") {
        let user_trimmed = username.trim();
        if !user_trimmed.is_empty() {
            let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
            push_unique(
                PathBuf::from(format!("{}\\", sys_drive.trim_end_matches('\\')))
                    .join("Users")
                    .join(user_trimmed)
                    .join("AppData")
                    .join("Local"),
            );
        }
    }
    dirs
}

fn ffmpeg_supports_libx264(bin: &std::path::Path) -> bool {
    let mut cmd = std::process::Command::new(bin);
    cmd.args(["-hide_banner", "-encoders"]);
    configure_hidden_std_command(&mut cmd);
    match cmd.output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout).contains("libx264"),
        Err(_) => false,
    }
}

/// Locates a local `ffmpeg` executable without relying on Node.js.
/// Checks `AETHERIA_FFMPEG`, `PATH`, `.aetheria/bin`, `bin/`, and standard Windows installs.
pub fn locate_ffmpeg_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("AETHERIA_FFMPEG") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    let bin_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let mut fixed = Vec::new();
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let h = PathBuf::from(&home);
        fixed.push(h.join(".aetheria").join("bin").join(bin_name));
    }
    if let Ok(cwd) = std::env::current_dir() {
        fixed.push(cwd.join("bin").join(bin_name));
        fixed.push(cwd.join(bin_name));
    }

    #[cfg(windows)]
    {
        for local in windows_local_appdata_dirs() {
            fixed.push(
                local
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links")
                    .join("ffmpeg.exe"),
            );
            let winget_pkgs = local.join("Microsoft").join("WinGet").join("Packages");
            if let Ok(pkgs) = std::fs::read_dir(&winget_pkgs) {
                for pkg in pkgs.flatten() {
                    if pkg
                        .file_name()
                        .to_string_lossy()
                        .to_lowercase()
                        .contains("ffmpeg")
                    {
                        let direct = pkg.path().join("bin").join("ffmpeg.exe");
                        if direct.is_file() {
                            fixed.push(direct);
                        }
                        if let Ok(subs) = std::fs::read_dir(pkg.path()) {
                            for sub in subs.flatten() {
                                let nested = sub.path().join("bin").join("ffmpeg.exe");
                                if nested.is_file() {
                                    fixed.push(nested);
                                }
                            }
                        }
                    }
                }
            }
            let capcut_apps = local.join("CapCut").join("Apps");
            if let Ok(entries) = std::fs::read_dir(&capcut_apps) {
                let mut capcut_bins: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path().join("ffmpeg.exe"))
                    .filter(|p| p.is_file())
                    .collect();
                capcut_bins.sort();
                capcut_bins.reverse();
                fixed.extend(capcut_bins);
            }
        }
        if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
            fixed.push(PathBuf::from(home).join("scoop").join("shims").join("ffmpeg.exe"));
        }
        fixed.push(PathBuf::from("C:\\ffmpeg\\bin\\ffmpeg.exe"));
    }

    let existing: Vec<PathBuf> = fixed.into_iter().filter(|p| p.is_file()).collect();
    if let Some(capable) = existing.iter().find(|p| ffmpeg_supports_libx264(p)) {
        return Some(capable.clone());
    }
    existing.into_iter().next()
}
