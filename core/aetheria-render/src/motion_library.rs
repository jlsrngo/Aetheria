//! Closed motion-clip vocabulary (`motion_library.json`), LLM-safe projection
//! (`id`, `tag`, `durasiDetik` only), and strict `[PERIKSA]` validator rejecting
//! unknown clip IDs, wild tags, or disallowed license sources (L1/L3/L4).

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const ALLOWED_SOURCES: &[&str] = &["S1", "S2", "S3"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MotionClipEntry {
    pub id: String,
    pub sumber: String,
    pub lisensi: String,
    pub atribusi: String,
    pub berkas: String,
    pub durasi_detik: f32,
    pub fps: f32,
    pub in_place: bool,
    pub loopable: bool,
    pub tag: Vec<String>,
}

/// Minimal LLM-visible view: strictly `id`, `tag`, and `durasiDetik` (never raw paths or joint angles).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlmClipView {
    pub id: String,
    pub tag: Vec<String>,
    pub durasi_detik: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionLibrary {
    pub allowed_tags: Vec<String>,
    pub clips: Vec<MotionClipEntry>,
}

impl MotionLibrary {
    pub fn from_json_str(text: &str) -> Result<Self, String> {
        let lib: Self = serde_json::from_str(text)
            .map_err(|e| format!("[PERIKSA] Gagal parse motion_library.json: {}", e))?;
        lib.validate_library()?;
        Ok(lib)
    }

    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("[PERIKSA] Gagal baca '{}': {}", path.display(), e))?;
        Self::from_json_str(&text)
    }

    /// Loads and validates the embedded closed-vocabulary metadata (`motion_library.json`).
    pub fn load_embedded() -> Result<Self, String> {
        Self::from_json_str(include_str!("../motion_library.json"))
    }

    /// Resolves a validated clip's local `.bvh` file path (never embedded in git; fetched into cache).
    pub fn resolve_clip_file(
        entry: &MotionClipEntry,
        project_root: Option<&Path>,
    ) -> Result<PathBuf, String> {
        let rel = entry.berkas.trim();
        if rel.is_empty() || rel.contains("..") || Path::new(rel).is_absolute() {
            return Err(format!(
                "[PERIKSA] Path berkas tidak aman untuk klip '{}': '{}'",
                entry.id, rel
            ));
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(env_root) = std::env::var("AETHERIA_MOTION_CACHE_DIR") {
            let trimmed = env_root.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                let stripped = rel.strip_prefix("data/motion-cache/").unwrap_or(rel);
                candidates.push(p.join(stripped));
                candidates.push(p.join(rel));
            }
        }
        if let Some(root) = project_root {
            candidates.push(root.join(rel));
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join(rel));
            for anc in cwd.ancestors().skip(1).take(3) {
                candidates.push(anc.join(rel));
            }
        }
        for c in &candidates {
            if c.is_file() {
                return Ok(c.clone());
            }
        }
        Err(format!(
            "[PERIKSA] Berkas klip '{}' ('{}') belum tersedia di cache lokal; jalankan `node scripts/fetch-motion-samples.mjs`",
            entry.id, rel
        ))
    }

    /// `[PERIKSA]` validates schema integrity, L1/L3/L4 source & attribution gates, and closed tags.
    pub fn validate_library(&self) -> Result<(), String> {
        if self.allowed_tags.is_empty() {
            return Err("[PERIKSA] allowedTags tidak boleh kosong".to_string());
        }
        let mut allowed: HashSet<&str> = HashSet::new();
        for t in &self.allowed_tags {
            let trimmed = t.trim();
            if trimmed.is_empty() || trimmed != t {
                return Err(format!("[PERIKSA] Tag izin tidak valid: '{}'", t));
            }
            if !allowed.insert(trimmed) {
                return Err(format!("[PERIKSA] Tag izin duplikat: '{}'", trimmed));
            }
        }
        if self.clips.is_empty() {
            return Err("[PERIKSA] Daftar klip motion_library.json kosong".to_string());
        }

        let mut seen_ids: HashSet<&str> = HashSet::new();
        for clip in &self.clips {
            if clip.id.trim().is_empty() || !seen_ids.insert(clip.id.as_str()) {
                return Err(format!(
                    "[PERIKSA] ID klip kosong atau duplikat: '{}'",
                    clip.id
                ));
            }
            if !ALLOWED_SOURCES.contains(&clip.sumber.as_str()) {
                return Err(format!(
                    "[PERIKSA] Sumber '{}' pada klip '{}' ditolak gerbang L4 (hanya S1/S2/S3)",
                    clip.sumber, clip.id
                ));
            }
            if clip.lisensi.trim().is_empty() {
                return Err(format!("[PERIKSA] Lisensi kosong pada klip '{}'", clip.id));
            }
            if (clip.sumber == "S2" || clip.sumber == "S3") && clip.atribusi.trim().is_empty() {
                return Err(format!(
                    "[PERIKSA] Atribusi wajib diisi untuk sumber {} pada klip '{}' (gerbang L3)",
                    clip.sumber, clip.id
                ));
            }
            if clip.berkas.trim().is_empty() || clip.berkas.contains("..") {
                return Err(format!(
                    "[PERIKSA] Path berkas tidak valid pada klip '{}'",
                    clip.id
                ));
            }
            if !clip.durasi_detik.is_finite() || clip.durasi_detik <= 0.0 {
                return Err(format!(
                    "[PERIKSA] durasiDetik tidak valid pada klip '{}'",
                    clip.id
                ));
            }
            if !clip.fps.is_finite() || clip.fps <= 0.0 {
                return Err(format!("[PERIKSA] fps tidak valid pada klip '{}'", clip.id));
            }
            if clip.tag.is_empty() {
                return Err(format!(
                    "[PERIKSA] Klip '{}' wajib memiliki minimal 1 tag",
                    clip.id
                ));
            }
            for t in &clip.tag {
                if !allowed.contains(t.as_str()) {
                    return Err(format!(
                        "[PERIKSA] Tag liar '{}' pada klip '{}' tidak ada di allowedTags",
                        t, clip.id
                    ));
                }
            }
        }
        Ok(())
    }

    /// Projects the library into the restricted LLM-visible vocabulary (`id`, `tag`, `durasiDetik` only).
    pub fn to_llm_catalog(&self) -> Vec<LlmClipView> {
        self.clips
            .iter()
            .map(|c| LlmClipView {
                id: c.id.clone(),
                tag: c.tag.clone(),
                durasi_detik: c.durasi_detik,
            })
            .collect()
    }

    /// `[PERIKSA]` validates an LLM clip selection: rejects unknown IDs, wild tags, or mismatched tags.
    pub fn validate_selection(
        &self,
        clip_id: &str,
        requested_tags: &[String],
    ) -> Result<&MotionClipEntry, String> {
        let allowed: HashSet<&str> = self.allowed_tags.iter().map(String::as_str).collect();
        for t in requested_tags {
            if !allowed.contains(t.as_str()) {
                return Err(format!(
                    "[PERIKSA] Tag liar '{}' ditolak (tidak ada di kosakata tertutup)",
                    t
                ));
            }
        }
        let clip = self.clips.iter().find(|c| c.id == clip_id).ok_or_else(|| {
            format!(
                "[PERIKSA] ID klip '{}' tidak ada di motion_library.json",
                clip_id
            )
        })?;
        for t in requested_tags {
            if !clip.tag.iter().any(|ct| ct == t) {
                return Err(format!(
                    "[PERIKSA] Klip '{}' tidak memiliki tag '{}'",
                    clip_id, t
                ));
            }
        }
        Ok(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_motion_library_json_passes_periksa_and_hides_paths_from_llm() {
        let raw = include_str!("../motion_library.json");
        let lib =
            MotionLibrary::from_json_str(raw).expect("motion_library.json must pass [PERIKSA]");
        assert!(lib.clips.len() >= 6);

        // LLM view exposes strictly id, tag, durasiDetik (no berkas/sumber/atribusi/angles)
        let llm_view = lib.to_llm_catalog();
        let llm_json = serde_json::to_string(&llm_view).expect("serialize llm view");
        assert!(!llm_json.contains("berkas"));
        assert!(!llm_json.contains(".bvh"));
        assert!(!llm_json.contains("atribusi"));
        assert!(llm_json.contains("durasiDetik"));

        // Valid selection succeeds
        let picked = lib
            .validate_selection(
                "s2_walk_neutral",
                &["walk".to_string(), "neutral".to_string()],
            )
            .expect("valid selection");
        assert_eq!(picked.sumber, "S2");

        // Unknown ID rejected
        let err_id = lib.validate_selection("nonexistent_flip", &[]).unwrap_err();
        assert!(err_id.contains("[PERIKSA]"));

        // Wild tag rejected
        let err_tag = lib
            .validate_selection("s2_walk_neutral", &["flying_laser_backflip".to_string()])
            .unwrap_err();
        assert!(err_tag.contains("[PERIKSA]") && err_tag.contains("Tag liar"));
    }

    #[test]
    fn periksa_rejects_l4_forbidden_sources_and_missing_attribution() {
        let bad_l4 = r#"{
            "allowedTags": ["walk"],
            "clips": [{
                "id": "lafan_walk",
                "sumber": "S5",
                "lisensi": "CC-BY-NC-ND-4.0",
                "atribusi": "Ubisoft",
                "berkas": "s5/walk.bvh",
                "durasiDetik": 2.0,
                "fps": 30.0,
                "inPlace": false,
                "loopable": false,
                "tag": ["walk"]
            }]
        }"#;
        let err = MotionLibrary::from_json_str(bad_l4).unwrap_err();
        assert!(err.contains("gerbang L4"));

        let missing_attr = r#"{
            "allowedTags": ["walk"],
            "clips": [{
                "id": "s2_no_credit",
                "sumber": "S2",
                "lisensi": "CC-BY-4.0",
                "atribusi": "",
                "berkas": "s2/Neutral_FW.bvh",
                "durasiDetik": 4.0,
                "fps": 60.0,
                "inPlace": false,
                "loopable": false,
                "tag": ["walk"]
            }]
        }"#;
        let err2 = MotionLibrary::from_json_str(missing_attr).unwrap_err();
        assert!(err2.contains("gerbang L3"));
    }
}
