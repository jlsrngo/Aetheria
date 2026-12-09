//! External binary discovery helpers for FFmpeg, Python, and yt-dlp.

use crate::paths::{aetheria_dot_dir, home_dir, project_root};
use std::path::PathBuf;

/// Collects candidate Windows `AppData\Local` directories, including fallbacks via `APPDATA`
/// and `USERNAME` so isolated test harnesses that override `LOCALAPPDATA` still locate
/// host-installed FFmpeg binaries.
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

/// Locates an `ffmpeg` executable without relying on Node.js.
/// Checks `AETHERIA_FFMPEG`, `PATH`, user `.aetheria/bin`, repo/app `bin/`, and common Windows installs.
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

    let bin_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let root = project_root();
    let mut fixed = vec![
        aetheria_dot_dir().join("bin").join(bin_name),
        root.join("bin").join(bin_name),
        root.join(bin_name),
    ];

    if cfg!(windows) {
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
                    let pkg_name = pkg.file_name().to_string_lossy().to_lowercase();
                    if pkg_name.contains("ffmpeg") {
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
        let user = home_dir();
        fixed.push(user.join("scoop").join("shims").join("ffmpeg.exe"));
        fixed.push(PathBuf::from("C:\\ffmpeg\\bin\\ffmpeg.exe"));
    }

    fixed.push(user_fallback_dir().join(bin_name));

    let existing: Vec<PathBuf> = fixed.into_iter().filter(|p| p.is_file()).collect();
    if let Some(capable) = existing.iter().find(|p| ffmpeg_supports_libx264(p)) {
        return Some(capable.clone());
    }
    existing.into_iter().next()
}

/// Checks whether the FFmpeg binary at `bin` reports `libx264` encoder support.
pub fn ffmpeg_supports_libx264(bin: &std::path::Path) -> bool {
    let mut cmd = std::process::Command::new(bin);
    cmd.args(["-hide_banner", "-encoders"]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout.contains("libx264")
        }
        Err(_) => false,
    }
}

#[inline]
fn user_fallback_dir() -> PathBuf {
    home_dir().join("AppData").join("Local")
}

fn find_executable_in_path_or_dirs(names: &[&str], extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    for dir in extra_dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Locates Python executable with preference for explicit `AETHERIA_PYTHON`,
/// workspace/user virtual environments (`.venv`), then `PATH`.
pub fn locate_python_binary() -> PathBuf {
    if let Ok(explicit) = std::env::var("AETHERIA_PYTHON") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return p;
            }
        }
    }

    let root = project_root();
    let dot_dir = aetheria_dot_dir();
    let venv_candidates = if cfg!(windows) {
        [
            root.join(".venv").join("Scripts").join("python.exe"),
            dot_dir.join("venv").join("Scripts").join("python.exe"),
            dot_dir.join(".venv").join("Scripts").join("python.exe"),
        ]
    } else {
        [
            root.join(".venv").join("bin").join("python"),
            dot_dir.join("venv").join("bin").join("python"),
            dot_dir.join(".venv").join("bin").join("python"),
        ]
    };
    if let Some(found) = venv_candidates.into_iter().find(|p| p.is_file()) {
        return found;
    }

    let names: &[&str] = if cfg!(windows) {
        &["python.exe", "python3.exe"]
    } else {
        &["python3", "python"]
    };
    find_executable_in_path_or_dirs(names, &[dot_dir.join("bin"), root.join("bin")])
        .unwrap_or_else(|| PathBuf::from("python"))
}

/// Locates `yt-dlp` binary when installed for downloading full reference videos (e.g. YouTube).
pub fn locate_ytdlp_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("AETHERIA_YTDLP") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let root = project_root();
    let names: &[&str] = if cfg!(windows) {
        &["yt-dlp.exe", "yt-dlp"]
    } else {
        &["yt-dlp"]
    };
    find_executable_in_path_or_dirs(
        names,
        &[
            aetheria_dot_dir().join("bin"),
            root.join("bin"),
            root.clone(),
        ],
    )
}
