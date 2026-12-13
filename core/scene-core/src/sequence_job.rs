//! Crash-safe image-sequence render job (`scene_core::sequence_job`,
//! K-WF12, Blender `RE_RenderAnim` semantics).
//!
//! Frames render one by one through a caller provider. With
//! `placeholders` (`R_TOUCH`) an empty lock file is touched at the
//! target before rendering; the real frame is written to `.tmp`
//! and atomically renamed into place. With `no_overwrite`
//! (`R_NO_OVERWRITE`) frames whose target already exists *and*
//! validates (size > 0 + format header) are skipped. A
//! `render_job.json` manifest is rewritten atomically after every
//! frame so a crash resumes from the last unfinished frame.

use crate::compositor::FloatImage;
use crate::video_export::{write_image_file, ImageSequenceFormat};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Per-frame job status (K-WF12 manifest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameStatus {
    Pending,
    Placeholder,
    Rendering,
    Done,
    Failed,
}

/// Render job manifest (`render_job.json`) (K-WF12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderJobManifest {
    pub job_id: String,
    pub frame_start: i32,
    pub frame_end: i32,
    pub frame_step: i32,
    pub camera: String,
    pub engine: String,
    pub format: String,
    pub frames: BTreeMap<i32, FrameStatus>,
}

impl RenderJobManifest {
    pub fn new(
        job_id: impl Into<String>,
        frame_start: i32,
        frame_end: i32,
        frame_step: i32,
        camera: impl Into<String>,
        engine: impl Into<String>,
        format: impl Into<String>,
    ) -> Result<Self, String> {
        if frame_step <= 0 {
            return Err(format!("[CHECK] job frame step must be > 0 (got {frame_step})"));
        }
        if frame_end < frame_start {
            return Err(format!("[CHECK] job range {frame_start}..={frame_end} is inverted"));
        }
        let mut frames = BTreeMap::new();
        let mut f = frame_start;
        while f <= frame_end {
            frames.insert(f, FrameStatus::Pending);
            f += frame_step;
        }
        Ok(Self {
            job_id: job_id.into(),
            frame_start,
            frame_end,
            frame_step,
            camera: camera.into(),
            engine: engine.into(),
            format: format.into(),
            frames,
        })
    }

    pub fn status(&self, frame: i32) -> Option<FrameStatus> {
        self.frames.get(&frame).copied()
    }

    pub fn set_status(&mut self, frame: i32, status: FrameStatus) -> Result<(), String> {
        if !self.frames.contains_key(&frame) {
            return Err(format!("[CHECK] frame {frame} is not a stepped job frame"));
        }
        self.frames.insert(frame, status);
        Ok(())
    }

    /// Frames still `Pending` (never attempted), in order.
    pub fn pending_frames(&self) -> Vec<i32> {
        self.frames
            .iter()
            .filter(|(_, s)| **s == FrameStatus::Pending)
            .map(|(f, _)| *f)
            .collect()
    }

    /// Frames to (re)run on resume: Pending + Failed + Placeholder.
    pub fn remaining_frames(&self) -> Vec<i32> {
        self.frames
            .iter()
            .filter(|(_, s)| **s != FrameStatus::Done)
            .map(|(f, _)| *f)
            .collect()
    }

    pub fn next_pending(&self) -> Option<i32> {
        self.frames
            .iter()
            .find(|(_, s)| **s != FrameStatus::Done)
            .map(|(f, _)| *f)
    }

    pub fn is_complete(&self) -> bool {
        self.frames.values().all(|s| *s == FrameStatus::Done)
    }

    pub fn done_count(&self) -> usize {
        self.frames.values().filter(|s| **s == FrameStatus::Done).count()
    }
}

/// Job execution configuration (K-WF12).
#[derive(Debug, Clone)]
pub struct SequenceJobConfig {
    pub directory: PathBuf,
    pub format: ImageSequenceFormat,
    pub no_overwrite: bool,
    pub placeholders: bool,
}

/// Outcome of one `run_sequence_job` pass (K-WF12).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SequenceJobReport {
    pub rendered: Vec<i32>,
    pub skipped_valid: Vec<i32>,
    pub failed: Vec<i32>,
}

/// Final frame path for a frame number: `{frame:06}.{ext}`.
pub fn frame_file_path(directory: &Path, format: ImageSequenceFormat, frame: i32) -> PathBuf {
    directory.join(format!("{:06}.{}", frame, format.extension()))
}

fn tmp_path_for(final_path: &Path) -> PathBuf {
    // Insert `.tmp` before the extension so format-sniffing writers
    // (image crate `save`) still see the real format extension.
    let stem = final_path.file_stem().and_then(|s| s.to_str()).unwrap_or("frame");
    let ext = final_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match final_path.parent() {
        Some(dir) => dir.join(format!("{stem}.tmp.{ext}")),
        None => PathBuf::from(format!("{stem}.tmp.{ext}")),
    }
}

/// Header validation for an existing frame file (K-WF12
/// `R_NO_OVERWRITE`): size > 0 and format magic/signature present.
pub fn is_valid_existing_file(path: &Path, format: ImageSequenceFormat) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 {
        return false;
    }
    let mut header = [0u8; 16];
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let n = file.read(&mut header).unwrap_or(0);
    if n < 4 {
        return false;
    }
    match format {
        ImageSequenceFormat::Png16 => {
            &header[0..8] == b"\x89PNG\r\n\x1a\n" && header[12..16] == *b"IHDR"
        }
        ImageSequenceFormat::Exr => header[0..4] == [0x76, 0x2f, 0x31, 0x01],
        ImageSequenceFormat::Dpx => &header[0..4] == b"SDPX" && &header[4..8] == b"V2.0",
    }
}

/// `BLI_file_touch` equivalent (K-WF12 `R_TOUCH`): creates an empty
/// file when missing, never truncates an existing one.
pub fn touch_placeholder(path: &Path) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("[CHECK] placeholder touch {} failed: {e}", path.display()))?;
    Ok(())
}

fn manifest_path(directory: &Path) -> PathBuf {
    directory.join("render_job.json")
}

fn save_manifest_atomic(manifest: &RenderJobManifest, directory: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(manifest)
        .map_err(|e| format!("[CHECK] manifest serialize failed: {e}"))?;
    let tmp = tmp_path_for(&manifest_path(directory));
    std::fs::write(&tmp, json)
        .map_err(|e| format!("[CHECK] manifest write {} failed: {e}", tmp.display()))?;
    std::fs::rename(&tmp, manifest_path(directory))
        .map_err(|e| format!("[CHECK] manifest rename failed: {e}"))?;
    Ok(())
}

/// Loads a manifest written by a previous (crashed) run.
pub fn load_manifest(path: &Path) -> Result<RenderJobManifest, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("[CHECK] manifest read {} failed: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("[CHECK] manifest parse failed: {e}"))
}

/// Runs one crash-safe pass over the manifest's unfinished frames
/// (K-WF12): placeholder touch → provider render → `.tmp` write →
/// atomic rename → manifest checkpoint after every frame. Provider
/// failures mark the frame `Failed` and the pass continues.
pub fn run_sequence_job<F>(
    manifest: &mut RenderJobManifest,
    config: &SequenceJobConfig,
    mut provider: F,
) -> Result<SequenceJobReport, String>
where
    F: FnMut(i32) -> Result<FloatImage, String>,
{
    std::fs::create_dir_all(&config.directory).map_err(|e| {
        format!("[CHECK] sequence directory {} failed: {e}", config.directory.display())
    })?;
    let mut report = SequenceJobReport::default();
    for frame in manifest.remaining_frames() {
        let final_path = frame_file_path(&config.directory, config.format, frame);
        if config.no_overwrite && is_valid_existing_file(&final_path, config.format) {
            manifest.set_status(frame, FrameStatus::Done)?;
            report.skipped_valid.push(frame);
            save_manifest_atomic(manifest, &config.directory)?;
            continue;
        }
        if config.placeholders {
            touch_placeholder(&final_path)?;
            manifest.set_status(frame, FrameStatus::Placeholder)?;
            save_manifest_atomic(manifest, &config.directory)?;
        }
        manifest.set_status(frame, FrameStatus::Rendering)?;
        save_manifest_atomic(manifest, &config.directory)?;
        let outcome = provider(frame).and_then(|img| {
            if img.width == 0 || img.height == 0 {
                return Err(format!("[CHECK] provider returned zero-size frame {frame}"));
            }
            let tmp = tmp_path_for(&final_path);
            write_image_file(&tmp, config.format, &img)?;
            std::fs::rename(&tmp, &final_path)
                .map_err(|e| format!("[CHECK] atomic rename for frame {frame} failed: {e}"))?;
            Ok(())
        });
        match outcome {
            Ok(()) => {
                manifest.set_status(frame, FrameStatus::Done)?;
                report.rendered.push(frame);
            }
            Err(e) => {
                // Remove our own empty placeholder so a later valid
                // file is never mistaken for this frame.
                if config.placeholders {
                    if let Ok(meta) = std::fs::metadata(&final_path) {
                        if meta.len() == 0 {
                            let _ = std::fs::remove_file(&final_path);
                        }
                    }
                }
                manifest.set_status(frame, FrameStatus::Failed)?;
                report.failed.push(frame);
                eprintln!("[sequence-job] frame {frame} failed: {e}");
            }
        }
        save_manifest_atomic(manifest, &config.directory)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(v: f32) -> FloatImage {
        FloatImage {
            width: 2,
            height: 1,
            data: vec![v, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0],
        }
    }

    fn tempdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aetheria_seqjob_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn manifest_range_and_resume_lists() {
        let mut m = RenderJobManifest::new("job1", 0, 4, 2, "camA", "cycles", "png16").unwrap();
        assert_eq!(m.pending_frames(), vec![0, 2, 4]);
        assert_eq!(m.next_pending(), Some(0));
        assert!(RenderJobManifest::new("j", 0, 4, 0, "c", "e", "png16").is_err());
        assert!(RenderJobManifest::new("j", 4, 0, 1, "c", "e", "png16").is_err());
        m.set_status(0, FrameStatus::Done).unwrap();
        assert!(m.set_status(1, FrameStatus::Done).is_err(), "non-stepped frame rejected");
        assert_eq!(m.next_pending(), Some(2));
        assert_eq!(m.done_count(), 1);
        assert!(!m.is_complete());
    }

    #[test]
    fn run_job_no_overwrite_placeholders_and_failure() {
        let dir = tempdir("main");
        let cfg = SequenceJobConfig {
            directory: dir.clone(),
            format: ImageSequenceFormat::Png16,
            no_overwrite: true,
            placeholders: true,
        };
        // Pre-seed frame 1 with a valid PNG (must be skipped).
        std::fs::create_dir_all(&dir).unwrap();
        write_image_file(&frame_file_path(&dir, cfg.format, 1), cfg.format, &solid(0.25)).unwrap();

        let mut manifest =
            RenderJobManifest::new("job1", 1, 3, 1, "camA", "cycles", "png16").unwrap();
        let mut calls: Vec<i32> = Vec::new();
        let report = run_sequence_job(&mut manifest, &cfg, |f| {
            calls.push(f);
            if f == 2 {
                Err("[CHECK] simulated crash on frame 2".into())
            } else {
                Ok(solid(0.5))
            }
        })
        .unwrap();
        assert_eq!(calls, vec![2, 3], "frame 1 skipped via no_overwrite");
        assert_eq!(report.skipped_valid, vec![1]);
        assert_eq!(report.rendered, vec![3]);
        assert_eq!(report.failed, vec![2]);
        assert_eq!(manifest.status(1), Some(FrameStatus::Done));
        assert_eq!(manifest.status(2), Some(FrameStatus::Failed));
        assert_eq!(manifest.status(3), Some(FrameStatus::Done));
        // Failed placeholder removed; no .tmp leftovers.
        assert!(!frame_file_path(&dir, cfg.format, 2).exists());
        assert!(!tmp_path_for(&frame_file_path(&dir, cfg.format, 3)).exists());
        assert!(frame_file_path(&dir, cfg.format, 3).exists());
        // Manifest persisted and reloadable; resume lists frame 2.
        let loaded = load_manifest(&manifest_path(&dir)).unwrap();
        assert_eq!(loaded.job_id, "job1");
        assert_eq!(loaded.remaining_frames(), vec![2]);

        // Second pass with a healthy provider finishes frame 2.
        let report2 = run_sequence_job(&mut manifest, &cfg, |_f| Ok(solid(0.75))).unwrap();
        assert_eq!(report2.rendered, vec![2]);
        assert!(manifest.is_complete());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_existing_is_rerendered_and_header_checks() {
        let dir = tempdir("hdr");
        std::fs::create_dir_all(&dir).unwrap();
        let p = frame_file_path(&dir, ImageSequenceFormat::Png16, 7);
        // Empty file is not valid -> re-render path.
        std::fs::write(&p, b"").unwrap();
        assert!(!is_valid_existing_file(&p, ImageSequenceFormat::Png16));
        write_image_file(&p, ImageSequenceFormat::Png16, &solid(0.5)).unwrap();
        assert!(is_valid_existing_file(&p, ImageSequenceFormat::Png16));
        // Wrong format magic fails.
        assert!(!is_valid_existing_file(&p, ImageSequenceFormat::Exr));
        assert!(!is_valid_existing_file(&p, ImageSequenceFormat::Dpx));
        // Touch never truncates.
        touch_placeholder(&p).unwrap();
        assert!(is_valid_existing_file(&p, ImageSequenceFormat::Png16));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
