//! Headless render CLI plan (`scene_core::cli_render`, K-WF15).
//!
//! Blender-style argument semantics (`-b`, `-S`, `-s/-e/-j`,
//! `-f`, `-a`, `-o`, `-E`, `-F`, `-x`, `-t`, `--no-overwrite`,
//! `--placeholders`, `--disable-liboverride-auto-resync`) parsed
//! into a validated `RenderCliPlan` with stepped frame lists,
//! `######` output-pattern expansion, and JSONL progress lines
//! (structured logs + exit codes for render-farm drivers).
//! Frame execution itself is provider-injected
//! (`execute_plan_with_provider`); the `aetheria-engine` binary
//! uses the plan for its `-b` background mode and then serves the
//! HTTP render APIs.

use serde::{Deserialize, Serialize};

/// Validated headless render plan (K-WF15).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCliPlan {
    #[serde(default)]
    pub background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_start: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_end: Option<i32>,
    #[serde(default = "default_jump")]
    pub frame_jump: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_frame: Option<i32>,
    #[serde(default)]
    pub render_anim: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_pattern: Option<String>,
    #[serde(default = "default_engine")]
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default = "default_true_cli")]
    pub use_extension: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<u32>,
    #[serde(default)]
    pub no_overwrite: bool,
    #[serde(default)]
    pub placeholders: bool,
    #[serde(default)]
    pub disable_liboverride_auto_resync: bool,
}

fn default_jump() -> i32 {
    1
}
fn default_engine() -> String {
    "WGPU".to_string()
}
fn default_true_cli() -> bool {
    true
}

impl Default for RenderCliPlan {
    fn default() -> Self {
        Self {
            background: false,
            scene: None,
            frame_start: None,
            frame_end: None,
            frame_jump: 1,
            render_frame: None,
            render_anim: false,
            output_pattern: None,
            engine: default_engine(),
            format: None,
            use_extension: true,
            threads: None,
            no_overwrite: false,
            placeholders: false,
            disable_liboverride_auto_resync: false,
        }
    }
}

fn need_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    if *i + 1 >= args.len() {
        return Err(format!("[CHECK] flag {flag} requires a value"));
    }
    *i += 1;
    Ok(args[*i].as_str())
}

fn parse_i32(v: &str, flag: &str) -> Result<i32, String> {
    v.parse::<i32>()
        .map_err(|_| format!("[CHECK] flag {flag} expects an integer (got '{v}')"))
}

/// Parses Blender-style render CLI arguments (K-WF15). Unknown
/// flags are `[CHECK]` errors (no silent ignores).
pub fn parse_render_cli(args: &[String]) -> Result<RenderCliPlan, String> {
    let mut plan = RenderCliPlan::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        // Support --flag=value form.
        let (flag, inline_val): (&str, Option<String>) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with('-') => (f, Some(v.to_string())),
            _ => (arg, None),
        };
        let mut take = |i: &mut usize, flag: &str| -> Result<String, String> {
            if let Some(v) = &inline_val {
                return Ok(v.clone());
            }
            Ok(need_value(args, i, flag)?.to_string())
        };
        match flag {
            "-b" | "--background" => plan.background = true,
            "-S" | "--scene" => plan.scene = Some(take(&mut i, flag)?),
            "-s" | "--frame-start" => {
                plan.frame_start = Some(parse_i32(&take(&mut i, flag)?, flag)?)
            }
            "-e" | "--frame-end" => plan.frame_end = Some(parse_i32(&take(&mut i, flag)?, flag)?),
            "-j" | "--frame-jump" => plan.frame_jump = parse_i32(&take(&mut i, flag)?, flag)?,
            "-f" | "--render-frame" => {
                plan.render_frame = Some(parse_i32(&take(&mut i, flag)?, flag)?)
            }
            "-a" | "--render-anim" => plan.render_anim = true,
            "-o" | "--render-output" => plan.output_pattern = Some(take(&mut i, flag)?),
            "-E" | "--engine" => {
                let v = take(&mut i, flag)?.to_ascii_uppercase();
                if !matches!(v.as_str(), "WGPU" | "EEVEE" | "CYCLES") {
                    return Err(format!("[CHECK] engine must be WGPU|EEVEE|CYCLES (got '{v}')"));
                }
                plan.engine = v;
            }
            "-F" | "--render-format" => plan.format = Some(take(&mut i, flag)?),
            "-x" | "--use-extension" => plan.use_extension = true,
            "-t" | "--threads" => {
                let v = take(&mut i, flag)?;
                let t: u32 = v
                    .parse()
                    .map_err(|_| format!("[CHECK] threads must be a positive integer (got '{v}')"))?;
                if t == 0 {
                    return Err("[CHECK] threads must be > 0".into());
                }
                plan.threads = Some(t);
            }
            "--no-overwrite" => plan.no_overwrite = true,
            "--placeholders" => plan.placeholders = true,
            "--disable-liboverride-auto-resync" => plan.disable_liboverride_auto_resync = true,
            "--" => break,
            other => return Err(format!("[CHECK] unknown render flag '{other}'")),
        }
        i += 1;
    }
    plan.validate()?;
    Ok(plan)
}

impl RenderCliPlan {
    pub fn validate(&self) -> Result<(), String> {
        if self.frame_jump <= 0 {
            return Err(format!("[CHECK] frame jump must be > 0 (got {})", self.frame_jump));
        }
        if let (Some(s), Some(e)) = (self.frame_start, self.frame_end) {
            if e < s {
                return Err(format!("[CHECK] frame range {s}..={e} is inverted"));
            }
        }
        if self.render_frame.is_some() && self.render_anim {
            return Err("[CHECK] render-frame (-f) and render-anim (-a) are mutually exclusive".into());
        }
        Ok(())
    }

    /// Stepped frames to render: `-f` single, else start..=end by
    /// jump (defaults 1..=250 like Blender when unspecified —
    /// documented v1 default only when anim/range requested).
    pub fn frame_list(&self) -> Vec<i32> {
        if let Some(f) = self.render_frame {
            return vec![f];
        }
        let start = self.frame_start.unwrap_or(1);
        let end = self.frame_end.unwrap_or(250);
        let mut out = Vec::new();
        let mut f = start;
        while f <= end {
            out.push(f);
            f += self.frame_jump;
        }
        out
    }

    /// Expands the output pattern for a frame: any run of `#`
    /// becomes the zero-padded frame number; with `use_extension`
    /// and a format, the extension is appended when missing.
    pub fn output_path_for(&self, frame: i32) -> Option<String> {
        let pattern = self.output_pattern.as_ref()?;
        let mut out = String::new();
        let mut chars = pattern.chars().peekable();
        let mut replaced = false;
        while let Some(c) = chars.next() {
            if c == '#' {
                let mut width = 1usize;
                while chars.peek() == Some(&'#') {
                    chars.next();
                    width += 1;
                }
                out.push_str(&format!("{:0>width$}", frame, width = width));
                replaced = true;
            } else {
                out.push(c);
            }
        }
        if !replaced {
            out.push_str(&frame.to_string());
        }
        if self.use_extension {
            if let Some(fmt) = &self.format {
                let ext = format!(".{}", fmt.trim_start_matches('.').to_ascii_lowercase());
                if !out.to_ascii_lowercase().ends_with(&ext) {
                    out.push_str(&ext);
                }
            }
        }
        Some(out)
    }

    /// One JSONL plan line (K-WF15 structured output).
    pub fn to_jsonl_plan(&self) -> String {
        serde_json::json!({
            "event": "plan",
            "engine": self.engine,
            "scene": self.scene,
            "frames": self.frame_list(),
            "noOverwrite": self.no_overwrite,
            "placeholders": self.placeholders,
            "disableLiboverrideAutoResync": self.disable_liboverride_auto_resync,
        })
        .to_string()
    }
}

/// One JSONL progress line for a finished/failed frame (K-WF15).
pub fn progress_line(frame: i32, status: &str, done: usize, total: usize) -> String {
    let percent = if total == 0 {
        100.0
    } else {
        done as f32 * 100.0 / total as f32
    };
    serde_json::json!({
        "event": "frame",
        "frame": frame,
        "status": status,
        "done": done,
        "total": total,
        "percent": percent,
    })
    .to_string()
}

/// Process exit code (K-WF15): 0 clean, 1 frame failures, 2 usage.
pub fn exit_code(failed_frames: usize) -> i32 {
    if failed_frames == 0 {
        0
    } else {
        1
    }
}

/// Executes a plan through a caller provider (K-WF15), returning
/// JSONL lines + the failed frame list. Provider errors do not
/// stop later frames.
pub fn execute_plan_with_provider<F>(
    plan: &RenderCliPlan,
    mut provider: F,
) -> (Vec<String>, Vec<i32>)
where
    F: FnMut(i32) -> Result<(), String>,
{
    let frames = plan.frame_list();
    let total = frames.len();
    let mut lines = vec![plan.to_jsonl_plan()];
    let mut failed = Vec::new();
    for (idx, frame) in frames.iter().enumerate() {
        match provider(*frame) {
            Ok(()) => lines.push(progress_line(*frame, "done", idx + 1, total)),
            Err(e) => {
                failed.push(*frame);
                lines.push(
                    serde_json::json!({
                        "event": "frame",
                        "frame": frame,
                        "status": "failed",
                        "error": e,
                        "done": idx + 1,
                        "total": total,
                    })
                    .to_string(),
                );
            }
        }
    }
    lines.push(
        serde_json::json!({
            "event": "finished",
            "rendered": total - failed.len(),
            "failed": failed.len(),
            "exitCode": exit_code(failed.len()),
        })
        .to_string(),
    );
    (lines, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_blender_style_flags() {
        let plan = parse_render_cli(&args(&[
            "-b", "-S", "Final", "-s", "1", "-e", "100", "-j", "5", "-o", "/out/frame_######",
            "-E", "cycles", "-F", "PNG16", "-t", "8", "--no-overwrite", "--placeholders",
            "--disable-liboverride-auto-resync",
        ]))
        .unwrap();
        assert!(plan.background);
        assert_eq!(plan.scene.as_deref(), Some("Final"));
        assert_eq!(plan.frame_list().len(), 20);
        assert_eq!(plan.frame_list()[0], 1);
        assert_eq!(plan.frame_list()[19], 96);
        assert_eq!(plan.engine, "CYCLES");
        assert_eq!(plan.threads, Some(8));
        assert!(plan.no_overwrite && plan.placeholders && plan.disable_liboverride_auto_resync);
        // Output expansion: ###### -> 6 digits + format extension.
        assert_eq!(plan.output_path_for(7).as_deref(), Some("/out/frame_000007.png16"));
        assert_eq!(plan.output_path_for(12345).as_deref(), Some("/out/frame_012345.png16"));
        // --flag=value form + -f single frame.
        let plan2 = parse_render_cli(&args(&["--background", "--render-frame=42", "-o=out_##"])).unwrap();
        assert_eq!(plan2.frame_list(), vec![42]);
        assert_eq!(plan2.output_path_for(7).as_deref(), Some("out_07"));
        // Defaults: range 1..=250 step 1.
        let plan3 = parse_render_cli(&args(&["-a"])).unwrap();
        assert_eq!(plan3.frame_list().len(), 250);
        assert!(plan3.use_extension);
    }

    #[test]
    fn parse_validation_errors() {
        assert!(parse_render_cli(&args(&["-s"])).is_err(), "missing value");
        assert!(parse_render_cli(&args(&["-s", "x"])).is_err(), "non-integer");
        assert!(parse_render_cli(&args(&["-j", "0"])).is_err(), "jump > 0");
        assert!(parse_render_cli(&args(&["-s", "10", "-e", "5"])).is_err(), "inverted range");
        assert!(parse_render_cli(&args(&["-f", "3", "-a"])).is_err(), "f/a exclusive");
        assert!(parse_render_cli(&args(&["-E", "metropolis"])).is_err(), "engine whitelist");
        assert!(parse_render_cli(&args(&["-t", "0"])).is_err(), "threads > 0");
        assert!(parse_render_cli(&args(&["--bogus"])).is_err(), "unknown flag");
    }

    #[test]
    fn executor_jsonl_and_exit_codes() {
        let plan = parse_render_cli(&args(&["-b", "-f", "9", "-o", "x_#"])).unwrap();
        let (lines, failed) = execute_plan_with_provider(&plan, |f| {
            if f == 9 {
                Err("[CHECK] boom".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(failed, vec![9]);
        assert!(lines[0].contains("\"event\":\"plan\""), "{}", lines[0]);
        assert!(lines[1].contains("\"status\":\"failed\""), "{}", lines[1]);
        assert!(lines[2].contains("\"exitCode\":1"), "{}", lines[2]);
        assert_eq!(exit_code(0), 0);
        assert_eq!(exit_code(2), 1);
        let ok_plan = parse_render_cli(&args(&["-f", "1"])).unwrap();
        let (lines2, failed2) = execute_plan_with_provider(&ok_plan, |_f| Ok(()));
        assert!(failed2.is_empty());
        assert!(lines2[1].contains("\"percent\":100"), "{}", lines2[1]);
    }
}
