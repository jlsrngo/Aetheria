//! Burn-in / metadata stamp (`scene_core::stamp`, K-WF13;
//! Blender `R_STAMP_*` flags).
//!
//! Builds stamp text lines from a render context for the 17 stamp
//! flags and embeds them as PNG `tEXt` chunks (metadata path of
//! the spec's "text chunks and/or burn-in overlay" — pixel burn-in
//! rendering is deferred, documented). CRC32 is the standard PNG
//! CRC over chunk type + data.

use serde::{Deserialize, Serialize};

/// Stamp flags (K-WF13, Blender `R_STAMP_*` set, canonical order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StampFlag {
    Frame,
    Time,
    Date,
    Rendertime,
    Memory,
    Hostname,
    Filename,
    Scene,
    Camera,
    CameraLens,
    Marker,
    SeqStrip,
    StripMeta,
    FrameRange,
    Note,
    HideLabels,
    All,
}

/// Stamp configuration (K-WF13).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StampSettings {
    pub flags: Vec<StampFlag>,
    #[serde(default)]
    pub note: String,
}

impl StampSettings {
    pub fn new(flags: Vec<StampFlag>) -> Self {
        Self {
            flags,
            note: String::new(),
        }
    }

    /// All value flags enabled (the `All` meta-flag).
    pub fn all() -> Self {
        Self {
            flags: vec![StampFlag::All],
            note: String::new(),
        }
    }

    pub fn enabled(&self, flag: StampFlag) -> bool {
        if matches!(flag, StampFlag::All | StampFlag::HideLabels) {
            return self.flags.contains(&flag);
        }
        self.flags.contains(&StampFlag::All) || self.flags.contains(&flag)
    }

    pub fn hide_labels(&self) -> bool {
        self.flags.contains(&StampFlag::HideLabels)
    }
}

/// Render context values consumed by stamp lines (K-WF13).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StampContext {
    pub frame: i64,
    pub fps: f32,
    pub date: String,
    pub rendertime_s: f32,
    pub memory_mb: f64,
    pub hostname: String,
    pub filename: String,
    pub scene: String,
    pub camera: String,
    pub camera_lens_mm: f32,
    pub marker: String,
    pub seq_strip: String,
    pub strip_meta: String,
    pub frame_range: (i32, i32),
}

fn format_time(frame: i64, fps: f32) -> String {
    let fps = if fps.is_finite() && fps > 0.0 { fps } else { 24.0 };
    let total = (frame as f32 / fps).max(0.0);
    let h = (total / 3600.0).floor();
    let m = ((total - h * 3600.0) / 60.0).floor();
    let s = (total - h * 3600.0 - m * 60.0).floor();
    format!("{h:02}:{m:02}:{s:02}")
}

/// Builds stamp lines in canonical flag order (K-WF13).
/// `HideLabels` suppresses the `Label:` prefixes; the NOTE line
/// appears only when the note is non-empty.
pub fn build_stamp_lines(settings: &StampSettings, ctx: &StampContext) -> Vec<String> {
    let hide = settings.hide_labels();
    let mut lines: Vec<String> = Vec::new();
    let mut push = |label: &str, value: String| {
        if value.is_empty() {
            return;
        }
        if hide {
            lines.push(value);
        } else {
            lines.push(format!("{label}: {value}"));
        }
    };
    if settings.enabled(StampFlag::Frame) {
        push("Frame", ctx.frame.to_string());
    }
    if settings.enabled(StampFlag::Time) {
        push("Time", format_time(ctx.frame, ctx.fps));
    }
    if settings.enabled(StampFlag::Date) {
        push("Date", ctx.date.clone());
    }
    if settings.enabled(StampFlag::Rendertime) {
        push("Rendertime", format!("{:.2}s", ctx.rendertime_s));
    }
    if settings.enabled(StampFlag::Memory) {
        push("Memory", format!("{:.0} MB", ctx.memory_mb));
    }
    if settings.enabled(StampFlag::Hostname) {
        push("Hostname", ctx.hostname.clone());
    }
    if settings.enabled(StampFlag::Filename) {
        push("Filename", ctx.filename.clone());
    }
    if settings.enabled(StampFlag::Scene) {
        push("Scene", ctx.scene.clone());
    }
    if settings.enabled(StampFlag::Camera) {
        push("Camera", ctx.camera.clone());
    }
    if settings.enabled(StampFlag::CameraLens) {
        push("CameraLens", format!("{:.1}mm", ctx.camera_lens_mm));
    }
    if settings.enabled(StampFlag::Marker) {
        push("Marker", ctx.marker.clone());
    }
    if settings.enabled(StampFlag::SeqStrip) {
        push("SeqStrip", ctx.seq_strip.clone());
    }
    if settings.enabled(StampFlag::StripMeta) {
        push("StripMeta", ctx.strip_meta.clone());
    }
    if settings.enabled(StampFlag::FrameRange) {
        push("FrameRange", format!("{}-{}", ctx.frame_range.0, ctx.frame_range.1));
    }
    if settings.enabled(StampFlag::Note) {
        push("Note", settings.note.clone());
    }
    lines
}

/// Standard PNG CRC32 (IEEE) over chunk type + data.
fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for n in 0..256u32 {
        let mut c = n;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
        }
        table[n as usize] = c;
    }
    let mut crc = 0xFFFFFFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFFFFFF
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 12);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input: Vec<u8> = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// Inserts a PNG `tEXt` chunk (Latin-1 `key\0text`) before IEND
/// (K-WF13 metadata embedding). Invalid PNGs are `[CHECK]`.
pub fn embed_png_text(png: &[u8], key: &str, text: &str) -> Result<Vec<u8>, String> {
    if png.len() < 8 || &png[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("[CHECK] stamp embed: not a PNG file".into());
    }
    if key.is_empty() || key.len() > 79 || key.contains('\0') {
        return Err(format!("[CHECK] stamp embed: invalid tEXt key '{key}'"));
    }
    // Locate IEND (last chunk); require a well-formed chunk walk.
    let mut pos = 8usize;
    let mut iend_at: Option<usize> = None;
    while pos + 8 <= png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &png[pos + 4..pos + 8];
        if pos + 12 + len > png.len() {
            return Err("[CHECK] stamp embed: truncated PNG chunk".into());
        }
        if kind == b"IEND" {
            iend_at = Some(pos);
            break;
        }
        pos += 12 + len;
    }
    let iend_at = iend_at.ok_or("[CHECK] stamp embed: PNG has no IEND chunk")?;
    let mut payload: Vec<u8> = Vec::new();
    payload.extend_from_slice(key.as_bytes());
    payload.push(0);
    payload.extend_from_slice(text.as_bytes());
    let chunk = png_chunk(b"tEXt", &payload);
    let mut out: Vec<u8> = Vec::with_capacity(png.len() + chunk.len());
    out.extend_from_slice(&png[..iend_at]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&png[iend_at..]);
    Ok(out)
}

/// Stamps a PNG file on disk in place with all enabled lines as a
/// single `Stamp` tEXt chunk (K-WF13). No lines = file untouched.
pub fn stamp_png_file(
    path: &std::path::Path,
    settings: &StampSettings,
    ctx: &StampContext,
) -> Result<usize, String> {
    let lines = build_stamp_lines(settings, ctx);
    if lines.is_empty() {
        return Ok(0);
    }
    let png = std::fs::read(path)
        .map_err(|e| format!("[CHECK] stamp read {} failed: {e}", path.display()))?;
    let stamped = embed_png_text(&png, "Stamp", &lines.join("\n"))?;
    std::fs::write(path, stamped)
        .map_err(|e| format!("[CHECK] stamp write {} failed: {e}", path.display()))?;
    Ok(lines.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> StampContext {
        StampContext {
            frame: 3723,
            fps: 25.0,
            date: "2026-12-13".into(),
            rendertime_s: 1.25,
            memory_mb: 512.0,
            hostname: "rendernode-7".into(),
            filename: "shot010_3723.png".into(),
            scene: "Final".into(),
            camera: "camA".into(),
            camera_lens_mm: 35.0,
            marker: "peak_action".into(),
            seq_strip: "hero_v2".into(),
            strip_meta: "take3".into(),
            frame_range: (1, 250),
        }
    }

    #[test]
    fn stamp_lines_all_flags_and_hide_labels() {
        let mut all = StampSettings::all();
        all.note = "director approved".into();
        let lines = build_stamp_lines(&all, &ctx());
        // 15 value lines in canonical order.
        assert_eq!(lines.len(), 15, "{lines:?}");
        assert_eq!(lines[0], "Frame: 3723");
        assert_eq!(lines[1], "Time: 00:02:28");
        assert_eq!(lines[2], "Date: 2026-12-13");
        assert_eq!(lines[3], "Rendertime: 1.25s");
        assert_eq!(lines[4], "Memory: 512 MB");
        assert_eq!(lines[12], "StripMeta: take3");
        assert_eq!(lines[13], "FrameRange: 1-250");
        assert_eq!(lines[14], "Note: director approved");
        // HideLabels: values only.
        let hidden = StampSettings {
            flags: vec![StampFlag::Frame, StampFlag::HideLabels],
            note: String::new(),
        };
        assert_eq!(build_stamp_lines(&hidden, &ctx()), vec!["3723"]);
        // Empty settings -> no lines; empty context values skipped.
        assert!(build_stamp_lines(&StampSettings::default(), &ctx()).is_empty());
        let sparse = build_stamp_lines(
            &StampSettings::all(),
            &StampContext { fps: 25.0, frame: 0, ..Default::default() },
        );
        assert!(!sparse.iter().any(|l| l.contains("Hostname")), "{sparse:?}");
    }

    #[test]
    fn png_text_embed_roundtrip() {
        // CRC32 known vector: CRC32("123456789") == 0xCBF43926.
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
        // Build a tiny PNG through the image-sequence writer.
        let dir = std::env::temp_dir().join(format!("aetheria_stamp_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = crate::compositor::FloatImage {
            width: 2,
            height: 1,
            data: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0],
        };
        let path = dir.join("frame.png");
        crate::video_export::write_image_file(&path, crate::video_export::ImageSequenceFormat::Png16, &img).unwrap();
        let mut settings = StampSettings::all();
        settings.note = "dailies".into();
        let n = stamp_png_file(&path, &settings, &ctx()).unwrap();
        assert_eq!(n, 15);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("tEXt") && text.contains("Frame: 3723") && text.contains("Note: dailies"), "embedded stamp text");
        // Still a valid PNG for the image crate.
        let decoded = image::open(&path).unwrap();
        assert_eq!(decoded.width(), 2);
        // Invalid inputs rejected; empty settings leave file alone.
        assert!(embed_png_text(b"not png", "Stamp", "x").is_err());
        assert!(embed_png_text(&bytes, "", "x").is_err());
        let before = std::fs::read(&path).unwrap();
        assert_eq!(stamp_png_file(&path, &StampSettings::default(), &ctx()).unwrap(), 0);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
