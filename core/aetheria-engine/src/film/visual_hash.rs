//! Zero-ML 256-bit Silhouette + Top-64 Palette Visual Fingerprinting & Search (Pilar 7A).
//!
//! Computes deterministic perceptual fingerprints (`[u64; 4]` 16x16 tight opaque bbox occupancy
//! bitmask + top-64 ARGB palette + aspect ratio) and ranks workspace/skill reference assets
//! via hardware `popcnt` (`count_ones()`), bidirectional RGB palette distance, and optional BM25.
//! Never touches `benchmarks/` directories (`AGENTS.md §1 & §4`).

use crate::paths::{contains_path, project_root};
use crate::studio::asset_registry::load_asset_manifest;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

#[derive(Serialize, Deserialize)]
struct CachedVisualFingerprint {
    modified_ns: u128,
    fingerprint: VisualFingerprint,
}

static VISUAL_HASH_CACHE: OnceLock<Mutex<HashMap<String, CachedVisualFingerprint>>> =
    OnceLock::new();

fn visual_fingerprint_for_path(path: &Path, workspace_root: &Path) -> Option<VisualFingerprint> {
    if has_benchmarks_component(path) {
        return None;
    }
    let canonical = path.canonicalize().ok()?;
    let canonical_workspace = workspace_root.canonicalize().ok()?;
    let canonical_skills = project_root().join(".aetheria").canonicalize().ok()?;
    if !contains_path(&canonical_workspace, &canonical)
        && !contains_path(&canonical_skills, &canonical)
    {
        return None;
    }
    let metadata = std::fs::metadata(&canonical).ok()?;
    let modified_ns = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let key = canonical.to_string_lossy().to_lowercase();
    let cache_path = workspace_root.join(".aetheria/visual-hash-cache.json");
    if !contains_path(&canonical_workspace, &cache_path) {
        return None;
    }
    let cache = VISUAL_HASH_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut entries = cache.lock().ok()?;
    if let Some(entry) = entries
        .get(&key)
        .filter(|entry| entry.modified_ns == modified_ns)
    {
        return Some(entry.fingerprint.clone());
    }
    if let Some(entry) = std::fs::read(&cache_path)
        .ok()
        .and_then(|bytes| {
            serde_json::from_slice::<HashMap<String, CachedVisualFingerprint>>(&bytes).ok()
        })
        .and_then(|entries| {
            entries
                .into_iter()
                .find(|(cached_key, entry)| cached_key == &key && entry.modified_ns == modified_ns)
                .map(|(_, entry)| entry)
        })
    {
        let fingerprint = entry.fingerprint.clone();
        entries.insert(key, entry);
        return Some(fingerprint);
    }
    let bytes = std::fs::read(&canonical).ok()?;
    let fingerprint = compute_visual_fingerprint_bytes(&bytes)?;
    entries.insert(
        key,
        CachedVisualFingerprint {
            modified_ns,
            fingerprint: fingerprint.clone(),
        },
    );
    let workspace_entries: HashMap<_, _> = entries
        .iter()
        .filter(|(cached_path, _)| contains_path(&canonical_workspace, Path::new(cached_path)))
        .collect();
    if let Ok(serialized) = serde_json::to_vec(&workspace_entries) {
        if let Some(parent) = cache_path.parent() {
            if std::fs::create_dir_all(parent).is_ok()
                && contains_path(&canonical_workspace, &cache_path)
            {
                let _ = std::fs::write(&cache_path, serialized);
            }
        }
    }
    Some(fingerprint)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualFingerprint {
    pub hash_words: [u64; 4],
    pub hash_hex: String,
    pub aspect: f64,
    pub palette_top64: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualSearchHit {
    pub path: String,
    pub source: String,
    pub visual_sim: f64,
    pub silhouette_dist: f64,
    pub palette_dist: f64,
    pub bm25_score: f64,
    pub score: f64,
    pub visual_hash_256: String,
}

/// Computes a 256-bit tight opaque silhouette hash and top-64 ARGB palette from raw RGBA8 pixels.
pub fn compute_visual_fingerprint_rgba(w: u32, h: u32, rgba: &[u8]) -> Option<VisualFingerprint> {
    if w == 0 || h == 0 || rgba.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let wi = w as usize;
    let hi = h as usize;

    let mut min_x = wi;
    let mut min_y = hi;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut counts: HashMap<u32, u32> = HashMap::new();
    let mut opaque_total = 0usize;

    for y in 0..hi {
        for x in 0..wi {
            let i = (y * wi + x) * 4;
            let a = rgba[i + 3];
            if a > 16 {
                opaque_total += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                let argb = ((a as u32) << 24)
                    | ((rgba[i] as u32) << 16)
                    | ((rgba[i + 1] as u32) << 8)
                    | (rgba[i + 2] as u32);
                *counts.entry(argb).or_insert(0) += 1;
            }
        }
    }

    if opaque_total == 0 {
        return None;
    }

    // Tight opaque bounding box
    let bx0 = min_x;
    let by0 = min_y;
    let bw = (max_x - min_x + 1).max(1);
    let bh = (max_y - min_y + 1).max(1);
    let aspect = (bw as f64) / (bh as f64);

    // Top-64 ARGB palette sorted deterministically by (count desc, argb asc)
    let mut sorted: Vec<(u32, u32)> = counts.into_iter().collect();
    sorted.sort_by(|(c_a, cnt_a), (c_b, cnt_b)| cnt_b.cmp(cnt_a).then_with(|| c_a.cmp(c_b)));
    let palette_top64: Vec<u32> = sorted.into_iter().take(64).map(|(c, _)| c).collect();

    // 16x16 occupancy bitmask packed big-endian across 4x u64
    let mut hash_words = [0u64; 4];
    for cy in 0..16usize {
        let y0 = by0 + (cy * bh) / 16;
        let y1 = (by0 + ((cy + 1) * bh).div_ceil(16))
            .min(by0 + bh)
            .max(y0 + 1);
        for cx in 0..16usize {
            let x0 = bx0 + (cx * bw) / 16;
            let x1 = (bx0 + ((cx + 1) * bw).div_ceil(16))
                .min(bx0 + bw)
                .max(x0 + 1);
            let mut total = 0usize;
            let mut opq = 0usize;
            for py in y0..y1 {
                for px in x0..x1 {
                    total += 1;
                    if rgba[(py * wi + px) * 4 + 3] > 16 {
                        opq += 1;
                    }
                }
            }
            if total > 0 && opq * 2 >= total {
                let bit = cy * 16 + cx;
                let word = bit / 64;
                let shift = 63 - (bit % 64);
                hash_words[word] |= 1u64 << shift;
            }
        }
    }

    let hash_hex = format!(
        "{:016x}{:016x}{:016x}{:016x}",
        hash_words[0], hash_words[1], hash_words[2], hash_words[3]
    );
    Some(VisualFingerprint {
        hash_words,
        hash_hex,
        aspect,
        palette_top64,
    })
}

pub fn compute_visual_fingerprint_bytes(bytes: &[u8]) -> Option<VisualFingerprint> {
    let (w, h, rgba) = aetheria_render::decode_rgba_image(bytes).ok()?;
    compute_visual_fingerprint_rgba(w, h, &rgba)
}

pub fn parse_hash_hex(hex: &str) -> Option<[u64; 4]> {
    let s = hex.trim();
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u64; 4];
    for (i, word) in out.iter_mut().enumerate() {
        let chunk = s.get(i * 16..(i + 1) * 16)?;
        *word = u64::from_str_radix(chunk, 16).ok()?;
    }
    Some(out)
}

pub fn hamming_distance_256(a: &[u64; 4], b: &[u64; 4]) -> u32 {
    (0..4).map(|i| (a[i] ^ b[i]).count_ones()).sum()
}

pub fn silhouette_distance(a: &[u64; 4], aspect_a: f64, b: &[u64; 4], aspect_b: f64) -> f64 {
    let h_norm = hamming_distance_256(a, b) as f64 / 256.0;
    let ar_a = aspect_a.max(1e-3);
    let ar_b = aspect_b.max(1e-3);
    let aspect_pen = ((ar_a / ar_b).ln().abs() / 4.0f64.ln()).min(1.0);
    0.8 * h_norm + 0.2 * aspect_pen
}

fn one_way_palette_dist(x: &[u32], y: &[u32]) -> f64 {
    if x.is_empty() || y.is_empty() {
        return if x.is_empty() && y.is_empty() {
            0.0
        } else {
            1.0
        };
    }
    let max_rgb_dist = (3.0f64 * 255.0 * 255.0).sqrt();
    let mut acc = 0.0f64;
    for &c in x {
        let r1 = ((c >> 16) & 0xff) as f64;
        let g1 = ((c >> 8) & 0xff) as f64;
        let b1 = (c & 0xff) as f64;
        let mut min_d = f64::INFINITY;
        for &d in y {
            let dr = r1 - ((d >> 16) & 0xff) as f64;
            let dg = g1 - ((d >> 8) & 0xff) as f64;
            let db = b1 - (d & 0xff) as f64;
            min_d = min_d.min((dr * dr + dg * dg + db * db).sqrt());
        }
        acc += min_d / max_rgb_dist;
    }
    acc / (x.len() as f64)
}

pub fn bidirectional_palette_distance(pal_a: &[u32], pal_b: &[u32]) -> f64 {
    0.5 * (one_way_palette_dist(pal_a, pal_b) + one_way_palette_dist(pal_b, pal_a))
}

pub fn visual_similarity(a: &VisualFingerprint, b: &VisualFingerprint) -> (f64, f64, f64) {
    let d_sil = silhouette_distance(&a.hash_words, a.aspect, &b.hash_words, b.aspect);
    let d_pal = bidirectional_palette_distance(&a.palette_top64, &b.palette_top64);
    let sim = (1.0 - 0.5 * (d_pal + d_sil)).clamp(0.0, 1.0);
    (sim, d_sil, d_pal)
}

fn has_benchmarks_component(p: &Path) -> bool {
    p.components().any(|c| {
        c.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("benchmarks")
    })
}

fn collect_raster_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if !dir.is_dir() || has_benchmarks_component(dir) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if has_benchmarks_component(&p) {
            continue;
        }
        if p.is_dir() {
            collect_raster_files(&p, out);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp"
            ) {
                out.push(p);
            }
        }
    }
}

fn tokenize_text(s: &str) -> Vec<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(str::to_string)
        .collect()
}

fn simple_bm25(
    query_terms: &[String],
    doc_tokens: &[String],
    avg_len: f64,
    doc_freqs: &HashMap<String, usize>,
    total_docs: usize,
) -> f64 {
    if query_terms.is_empty() || doc_tokens.is_empty() {
        return 0.0;
    }
    let k1 = 1.2f64;
    let b = 0.75f64;
    let dl = doc_tokens.len() as f64;
    let n = total_docs.max(1) as f64;
    let mut tf_map: HashMap<&str, usize> = HashMap::new();
    for tok in doc_tokens {
        *tf_map.entry(tok.as_str()).or_insert(0) += 1;
    }
    let mut score = 0.0f64;
    for q in query_terms {
        let tf = tf_map.get(q.as_str()).copied().unwrap_or(0) as f64;
        if tf == 0.0 {
            continue;
        }
        let df = doc_freqs.get(q.as_str()).copied().unwrap_or(0) as f64;
        let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln().max(0.0);
        let num = tf * (k1 + 1.0);
        let den = tf + k1 * (1.0 - b + b * (dl / avg_len.max(1.0)));
        score += idf * (num / den.max(1e-9));
    }
    score
}

/// Searches workspace assets (`assets.json`, `ref/extracted/frames/`, `img/`) and `.aetheria/skills/*/assets/`
/// (strictly never indexing `benchmarks/`) using 256-bit visual similarity + optional BM25 keyword blend.
pub fn search_visual_references(
    workspace_root: &Path,
    query_image: Option<&Path>,
    query_text: Option<&str>,
    limit: usize,
) -> Result<Vec<VisualSearchHit>, String> {
    let query_fp = if let Some(qp) = query_image {
        let canon = qp
            .canonicalize()
            .map_err(|e| format!("Failed locating query image '{}': {}", qp.display(), e))?;
        let canon_ws = workspace_root
            .canonicalize()
            .unwrap_or_else(|_| workspace_root.to_path_buf());
        if !contains_path(&canon_ws, &canon)
            && !contains_path(&project_root().join(".aetheria"), &canon)
        {
            return Err(
                "Query image path escapes isolated workspace/skills directories".to_string(),
            );
        }
        Some(
            visual_fingerprint_for_path(&canon, workspace_root).ok_or_else(|| {
                "Query image has no opaque pixels, unsupported format, or unreadable metadata"
                    .to_string()
            })?,
        )
    } else {
        None
    };

    let mut candidates: Vec<(String, String, VisualFingerprint, String)> = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    // 1. Pre-hashed records in workspace assets.json
    let manifest = load_asset_manifest(workspace_root);
    for rec in &manifest.assets {
        if let (Some(ref hhex), false) = (
            &rec.visual_hash_256,
            has_benchmarks_component(Path::new(&rec.path)),
        ) {
            if let Some(words) = parse_hash_hex(hhex) {
                let abs = workspace_root.join(&rec.path);
                if contains_path(workspace_root, &abs) {
                    seen_paths.insert(abs);
                    let search_txt = format!(
                        "{} {} {}",
                        rec.id,
                        rec.path,
                        rec.query.as_deref().unwrap_or("")
                    );
                    candidates.push((
                        rec.path.clone(),
                        "workspace:assets".to_string(),
                        VisualFingerprint {
                            hash_words: words,
                            hash_hex: hhex.clone(),
                            aspect: rec.aspect_ratio.max(0.05),
                            palette_top64: rec.palette_top64.clone(),
                        },
                        search_txt,
                    ));
                }
            }
        }
    }

    // 2. Scan workspace ref/extracted/frames & img/
    let mut scan_roots: Vec<(PathBuf, &str)> = vec![
        (
            workspace_root.join("ref").join("extracted").join("frames"),
            "workspace:ref_frames",
        ),
        (workspace_root.join("img"), "workspace:img"),
    ];
    let skills_root = project_root().join(".aetheria").join("skills");
    if skills_root.is_dir() {
        if let Ok(ents) = std::fs::read_dir(&skills_root) {
            for ent in ents.flatten() {
                let assets_dir = ent.path().join("assets");
                if assets_dir.is_dir() && !has_benchmarks_component(&assets_dir) {
                    scan_roots.push((assets_dir, "skills:assets"));
                }
            }
        }
    }

    for (dir, source_tag) in scan_roots {
        let mut files = Vec::new();
        collect_raster_files(&dir, &mut files);
        for f in files {
            if seen_paths.contains(&f) || has_benchmarks_component(&f) {
                continue;
            }
            if source_tag.starts_with("workspace") && !contains_path(workspace_root, &f) {
                continue;
            }
            if let Some(fp) = visual_fingerprint_for_path(&f, workspace_root) {
                let display_rel = if source_tag.starts_with("workspace") {
                    f.strip_prefix(workspace_root)
                        .unwrap_or(&f)
                        .to_string_lossy()
                        .replace('\\', "/")
                } else {
                    f.strip_prefix(&project_root())
                        .unwrap_or(&f)
                        .to_string_lossy()
                        .replace('\\', "/")
                };
                seen_paths.insert(f);
                candidates.push((display_rel.clone(), source_tag.to_string(), fp, display_rel));
            }
        }
    }

    let query_terms = query_text.map(tokenize_text).unwrap_or_default();
    let doc_token_lists: Vec<Vec<String>> =
        candidates.iter().map(|c| tokenize_text(&c.3)).collect();
    let total_docs = doc_token_lists.len().max(1);
    let avg_len = doc_token_lists.iter().map(|d| d.len() as f64).sum::<f64>() / (total_docs as f64);
    let mut doc_freqs: HashMap<String, usize> = HashMap::new();
    for doc in &doc_token_lists {
        let uniq: HashSet<&str> = doc.iter().map(String::as_str).collect();
        for tok in uniq {
            *doc_freqs.entry(tok.to_string()).or_insert(0) += 1;
        }
    }

    let raw_bm25: Vec<f64> = doc_token_lists
        .iter()
        .map(|doc| simple_bm25(&query_terms, doc, avg_len, &doc_freqs, total_docs))
        .collect();
    let top_bm25 = raw_bm25.iter().copied().fold(0.0f64, f64::max);

    let mut hits: Vec<VisualSearchHit> = candidates
        .into_iter()
        .enumerate()
        .map(|(i, (path, source, fp, _))| {
            let (visual_sim, silhouette_dist, palette_dist) = match query_fp {
                Some(ref qfp) => visual_similarity(qfp, &fp),
                None => (0.5, 0.5, 0.5),
            };
            let bm25_score = raw_bm25[i];
            let score = if !query_terms.is_empty() && top_bm25 > 1e-9 && query_fp.is_some() {
                0.65 * (bm25_score / top_bm25) + 0.35 * visual_sim
            } else if query_fp.is_some() {
                visual_sim
            } else if top_bm25 > 1e-9 {
                bm25_score / top_bm25
            } else {
                0.0
            };
            VisualSearchHit {
                path,
                source,
                visual_sim,
                silhouette_dist,
                palette_dist,
                bm25_score,
                score,
                visual_hash_256: fp.hash_hex,
            }
        })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.truncate(limit.clamp(1, 50));
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_fingerprint_identical_near_zero_and_distinguishes_color_and_shape() {
        let mk_box = |w: u32, h: u32, rx0: u32, ry0: u32, rx1: u32, ry1: u32, col: [u8; 4]| {
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for y in ry0..ry1 {
                for x in rx0..rx1 {
                    let i = ((y * w + x) * 4) as usize;
                    rgba[i..i + 4].copy_from_slice(&col);
                }
            }
            compute_visual_fingerprint_rgba(w, h, &rgba).expect("fp")
        };

        // Square block A (red) vs same shape moved in canvas B (tight bbox invariant!)
        let fp_a = mk_box(64, 64, 4, 4, 24, 24, [240, 30, 30, 255]);
        let fp_b = mk_box(64, 64, 30, 30, 50, 50, [240, 30, 30, 255]);
        let (sim_ab, d_sil_ab, d_pal_ab) = visual_similarity(&fp_a, &fp_b);
        assert!(
            sim_ab > 0.99,
            "translation-invariant tight bbox expected ~1.0, got {sim_ab}"
        );
        assert!(d_sil_ab < 1e-6);
        assert!(d_pal_ab < 1e-6);

        // Tall cyan bar C differs strongly in both shape/aspect and palette
        let fp_c = mk_box(64, 64, 20, 4, 28, 60, [20, 220, 240, 255]);
        let (sim_ac, _, _) = visual_similarity(&fp_a, &fp_c);
        assert!(
            sim_ac < sim_ab - 0.25,
            "different silhouette+palette expected much lower score: sim_ac={sim_ac}"
        );
    }

    #[test]
    fn parse_hash_roundtrips_and_never_indexes_benchmarks() {
        let mut rgba = vec![0u8; 32 * 32 * 4];
        for y in 0..32 {
            for x in 0..16 {
                let i = (y * 32 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[200, 120, 40, 255]);
            }
        }
        let fp = compute_visual_fingerprint_rgba(32, 32, &rgba).unwrap();
        assert_eq!(parse_hash_hex(&fp.hash_hex), Some(fp.hash_words));
        assert!(has_benchmarks_component(Path::new(
            "foo/benchmarks/frame.png"
        )));
        assert!(!has_benchmarks_component(Path::new(
            "workspace/img/hero.png"
        )));
    }
}
