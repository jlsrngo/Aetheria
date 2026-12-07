//! Clean-room Asset Manifest, Review State & SHA-256 Provenance Contract (P0.1).
//!
//! Ensures assets cannot claim `"accepted"` status without:
//! - Existing non-escaping `runtimePath`
//! - Recorded `provenance` (`generator`, `license`)
//! - Matching fresh SHA-256 `sourceHash` in both `assets.json` and `review.json`

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Computes lowercase hex SHA-256 digest (RFC 6234) without extra crate dependencies.
pub fn compute_sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let next = [a, b, c, d, e, f, g, hh];
        for i in 0..8 {
            h[i] = h[i].wrapping_add(next[i]);
        }
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetRepresentation {
    Sprite,
    Cutout,
    Mesh,
    Hybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetLifecycleStatus {
    Planned,
    Generated,
    Accepted,
    Rejected,
    Deferred,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetPivotSpec {
    pub name: String,
    pub norm_x: f32,
    pub norm_y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetSocketSpec {
    pub name: String,
    pub parent_bone: String,
    #[serde(default)]
    pub offset: [f32; 3],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetQualityConstraints {
    #[serde(default)]
    pub max_height_variance_pct: Option<f32>,
    #[serde(default)]
    pub max_baseline_drift_px: Option<f32>,
    #[serde(default)]
    pub min_views: Option<usize>,
    #[serde(default)]
    pub require_alpha_mask: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetProvenanceSpec {
    pub generator: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub prompt_summary: Option<String>,
    pub license: String,
    #[serde(default)]
    pub generated_at_utc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetEntrySpec {
    pub id: String,
    #[serde(default)]
    pub role: String,
    pub representation: AssetRepresentation,
    #[serde(default)]
    pub required_views: Vec<String>,
    #[serde(default)]
    pub pivots: Vec<AssetPivotSpec>,
    #[serde(default)]
    pub sockets: Vec<AssetSocketSpec>,
    #[serde(default = "default_collision_role")]
    pub collision_role: String,
    #[serde(default)]
    pub quality_constraints: Option<AssetQualityConstraints>,
    pub status: AssetLifecycleStatus,
    #[serde(default)]
    pub runtime_path: Option<String>,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub source_hash: Option<String>,
    #[serde(default)]
    pub provenance: Option<AssetProvenanceSpec>,
}

fn default_collision_role() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetManifestDoc {
    pub schema: String,
    #[serde(default)]
    pub project: String,
    pub assets: Vec<AssetEntrySpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewVerdict {
    Pending,
    Approved,
    Rejected,
    NeedsFix,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCheckEntry {
    pub asset_id: String,
    pub verdict: ReviewVerdict,
    pub reviewed_source_hash: String,
    #[serde(default)]
    pub metrics_summary: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetReviewDoc {
    pub schema: String,
    pub reviews: Vec<ReviewCheckEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetValidationIssue {
    pub asset_id: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetValidationReport {
    pub ok: bool,
    pub checked_assets: usize,
    pub accepted_assets: usize,
    pub stale_hashes: usize,
    pub issues: Vec<AssetValidationIssue>,
}

fn resolve_safe_rel_path(workspace_root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel.trim());
    if rel.trim().is_empty() || p.is_absolute() {
        return Err(format!(
            "Path '{rel}' harus berupa relative path di dalam workspace."
        ));
    }
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::Prefix(_) | Component::RootDir
        ) {
            return Err(format!("Path '{rel}' keluar dari batas workspace."));
        }
    }

    let root = workspace_root.canonicalize().map_err(|e| {
        format!(
            "Workspace '{}' tidak dapat di-resolve: {e}",
            workspace_root.display()
        )
    })?;
    let candidate = root.join(p);
    let resolved = match candidate.canonicalize() {
        Ok(path) => path,
        Err(_) => {
            // Preserve missing-file reporting while resolving existing parent symlinks.
            let mut existing = candidate.as_path();
            let mut tail = Vec::new();
            while !existing.exists() {
                let name = existing
                    .file_name()
                    .ok_or_else(|| format!("Path '{rel}' tidak valid."))?;
                tail.push(name.to_os_string());
                existing = existing
                    .parent()
                    .ok_or_else(|| format!("Path '{rel}' tidak valid."))?;
            }
            let mut resolved = existing
                .canonicalize()
                .map_err(|e| format!("Path '{rel}' tidak dapat di-resolve: {e}"))?;
            for name in tail.into_iter().rev() {
                resolved.push(name);
            }
            resolved
        }
    };
    if !resolved.starts_with(&root) {
        return Err(format!(
            "Path '{rel}' keluar dari batas workspace melalui symlink."
        ));
    }
    Ok(resolved)
}

/// Validates `assets.json` against `review.json` and live workspace files/SHA-256 hashes.
pub fn validate_asset_manifest_and_review(
    workspace_root: &Path,
    manifest: &AssetManifestDoc,
    review: &AssetReviewDoc,
) -> AssetValidationReport {
    let mut issues = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_reviews = HashSet::new();
    let mut accepted_assets = 0usize;
    let mut stale_hashes = 0usize;

    if manifest.schema != "aetheria.assets.v1" {
        issues.push(AssetValidationIssue {
            asset_id: String::new(),
            code: "INVALID_MANIFEST_SCHEMA".into(),
            message: format!(
                "[PERIKSA] Schema manifest '{}' tidak didukung.",
                manifest.schema
            ),
        });
    }
    if review.schema != "aetheria.review.v1" {
        issues.push(AssetValidationIssue {
            asset_id: String::new(),
            code: "INVALID_REVIEW_SCHEMA".into(),
            message: format!(
                "[PERIKSA] Schema review '{}' tidak didukung.",
                review.schema
            ),
        });
    }

    for r in &review.reviews {
        if !seen_reviews.insert(r.asset_id.as_str()) {
            issues.push(AssetValidationIssue {
                asset_id: r.asset_id.clone(),
                code: "DUPLICATE_REVIEW".into(),
                message: format!(
                    "[PERIKSA] Duplikat entri review untuk asset '{}'.",
                    r.asset_id
                ),
            });
        }
    }

    for asset in &manifest.assets {
        if !seen_ids.insert(asset.id.as_str()) {
            issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "DUPLICATE_ASSET".into(),
                message: format!("[PERIKSA] Duplikat id asset '{}'.", asset.id),
            });
            continue;
        }
        if asset.status != AssetLifecycleStatus::Accepted {
            continue;
        }
        accepted_assets += 1;

        match asset.runtime_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "MISSING_RUNTIME_PATH".into(),
                message: format!("[PERIKSA] Asset '{}' berstatus accepted tanpa runtimePath.", asset.id),
            }),
            Some(rel) => match resolve_safe_rel_path(workspace_root, rel) {
                Err(e) => issues.push(AssetValidationIssue {
                    asset_id: asset.id.clone(),
                    code: "INVALID_RUNTIME_PATH".into(),
                    message: format!("[PERIKSA] {e}"),
                }),
                Ok(full) => match std::fs::metadata(&full) {
                    Ok(meta) if meta.is_file() && meta.len() > 0 => {}
                    _ => issues.push(AssetValidationIssue {
                        asset_id: asset.id.clone(),
                        code: "MISSING_RUNTIME_FILE".into(),
                        message: format!("[PERIKSA] File runtime '{}' untuk asset '{}' tidak ditemukan atau kosong.", rel, asset.id),
                    }),
                },
            },
        }

        match &asset.provenance {
            Some(p) if !p.generator.trim().is_empty() && !p.license.trim().is_empty() => {}
            _ => issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "MISSING_PROVENANCE".into(),
                message: format!("[PERIKSA] Asset '{}' berstatus accepted wajib memiliki provenance (generator & license).", asset.id),
            }),
        }

        let Some(rev) = review.reviews.iter().find(|r| r.asset_id == asset.id) else {
            issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "MISSING_REVIEW".into(),
                message: format!("[PERIKSA] Asset '{}' berstatus accepted belum memiliki entri review di review.json.", asset.id),
            });
            continue;
        };

        if rev.verdict != ReviewVerdict::Approved {
            issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "UNAPPROVED_REVIEW".into(),
                message: format!(
                    "[PERIKSA] Asset '{}' berstatus accepted tetapi verdict review masih '{:?}'.",
                    asset.id, rev.verdict
                ),
            });
        }

        let Some(src_rel) = asset
            .source_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "MISSING_SOURCE_PATH".into(),
                message: format!("[PERIKSA] Asset '{}' berstatus accepted wajib memiliki sourcePath agar freshness hash bisa diverifikasi.", asset.id),
            });
            continue;
        };
        let declared_hash = asset.source_hash.as_deref().unwrap_or("").trim();
        let reviewed_hash = rev.reviewed_source_hash.trim();
        if declared_hash.is_empty() || reviewed_hash.is_empty() || declared_hash != reviewed_hash {
            stale_hashes += 1;
            issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "STALE_SOURCE_HASH".into(),
                message: format!(
                    "[PERIKSA] sourceHash asset '{}' ('{}') tidak cocok dengan reviewedSourceHash ('{}').",
                    asset.id, declared_hash, reviewed_hash
                ),
            });
            continue;
        }

        match resolve_safe_rel_path(workspace_root, src_rel) {
            Err(e) => issues.push(AssetValidationIssue {
                asset_id: asset.id.clone(),
                code: "INVALID_SOURCE_PATH".into(),
                message: format!("[PERIKSA] {e}"),
            }),
            Ok(src_full) => match std::fs::read(&src_full) {
                Err(e) => issues.push(AssetValidationIssue {
                    asset_id: asset.id.clone(),
                    code: "MISSING_SOURCE_FILE".into(),
                    message: format!(
                        "[PERIKSA] Gagal membaca sourcePath '{}' untuk asset '{}': {e}",
                        src_rel, asset.id
                    ),
                }),
                Ok(bytes) => {
                    let actual_hash = compute_sha256_hex(&bytes);
                    if actual_hash != reviewed_hash {
                        stale_hashes += 1;
                        issues.push(AssetValidationIssue {
                            asset_id: asset.id.clone(),
                            code: "STALE_SOURCE_HASH".into(),
                            message: format!(
                                "[PERIKSA] File sumber '{}' berubah (hash aktual {}, review {}); review ulang diperlukan.",
                                src_rel, actual_hash, reviewed_hash
                            ),
                        });
                    }
                }
            },
        }
    }

    AssetValidationReport {
        ok: issues.is_empty(),
        checked_assets: manifest.assets.len(),
        accepted_assets,
        stale_hashes,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_and_resolves_internal_symlink() {
        use std::os::unix::fs::symlink;
        let tmp =
            std::env::temp_dir().join(format!("aetheria_asset_symlink_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let ws = tmp.join("workspace");
        let outside = tmp.join("outside");
        std::fs::create_dir_all(ws.join("assets/internal-dir")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.bin"), b"outside").unwrap();
        std::fs::write(ws.join("assets/internal-dir/inside.bin"), b"inside").unwrap();
        symlink(&outside, ws.join("assets/escape")).unwrap();
        symlink(
            ws.join("assets/internal-dir"),
            ws.join("assets/internal-link"),
        )
        .unwrap();

        assert!(resolve_safe_rel_path(&ws, "assets/escape/secret.bin").is_err());
        assert_eq!(
            std::fs::read(resolve_safe_rel_path(&ws, "assets/internal-link/inside.bin").unwrap())
                .unwrap(),
            b"inside"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_junction_escape_and_resolves_internal_junction() {
        use std::process::Command;
        let tmp =
            std::env::temp_dir().join(format!("aetheria_asset_junction_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let ws = tmp.join("workspace");
        let outside = tmp.join("outside");
        let internal = ws.join("assets/internal-dir");
        std::fs::create_dir_all(&internal).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.bin"), b"outside").unwrap();
        std::fs::write(internal.join("inside.bin"), b"inside").unwrap();
        for (link, target) in [
            (ws.join("assets/escape"), &outside),
            (ws.join("assets/internal-link"), &internal),
        ] {
            let link_arg = link.to_string_lossy().replace('\'', "''");
            let target_arg = target.to_string_lossy().replace('\'', "''");
            let command = format!(
                "New-Item -ItemType Junction -Path '{link_arg}' -Target '{target_arg}' | Out-Null"
            );
            let output = Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", &command])
                .output()
                .expect("powershell New-Item Junction");
            assert!(
                output.status.success(),
                "junction creation failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert!(resolve_safe_rel_path(&ws, "assets/escape/secret.bin").is_err());
        assert_eq!(
            std::fs::read(resolve_safe_rel_path(&ws, "assets/internal-link/inside.bin").unwrap())
                .unwrap(),
            b"inside"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sha256_matches_nist_standard_vectors() {
        assert_eq!(
            compute_sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            compute_sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rejects_accepted_asset_with_stale_hash_or_missing_runtime() {
        let tmp =
            std::env::temp_dir().join(format!("aetheria_asset_manifest_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("assets/chars")).unwrap();
        let src_bytes_v1 = b"hero_sheet_v1";
        let hash_v1 = compute_sha256_hex(src_bytes_v1);
        std::fs::write(tmp.join("assets/chars/hero.glb"), b"glb-bytes").unwrap();
        std::fs::write(tmp.join("assets/chars/sheet.png"), src_bytes_v1).unwrap();

        let manifest = AssetManifestDoc {
            schema: "aetheria.assets.v1".into(),
            project: "demo".into(),
            assets: vec![AssetEntrySpec {
                id: "hero".into(),
                role: "character".into(),
                representation: AssetRepresentation::Mesh,
                required_views: vec!["front".into(), "side".into()],
                pivots: vec![AssetPivotSpec {
                    name: "foot".into(),
                    norm_x: 0.5,
                    norm_y: 1.0,
                }],
                sockets: vec![],
                collision_role: "capsule".into(),
                quality_constraints: None,
                status: AssetLifecycleStatus::Accepted,
                runtime_path: Some("assets/chars/hero.glb".into()),
                source_path: Some("assets/chars/sheet.png".into()),
                source_hash: Some(hash_v1.clone()),
                provenance: Some(AssetProvenanceSpec {
                    generator: "aetheria-visual-hull".into(),
                    model: None,
                    seed: Some(42),
                    prompt_summary: None,
                    license: "Project-Owned".into(),
                    generated_at_utc: None,
                }),
            }],
        };
        let review = AssetReviewDoc {
            schema: "aetheria.review.v1".into(),
            reviews: vec![ReviewCheckEntry {
                asset_id: "hero".into(),
                verdict: ReviewVerdict::Approved,
                reviewed_source_hash: hash_v1,
                metrics_summary: Some("heightVar=0.4%, drift=0.5px".into()),
                notes: "ok".into(),
            }],
        };

        let ok_rep = validate_asset_manifest_and_review(&tmp, &manifest, &review);
        assert!(ok_rep.ok, "fresh manifest must pass: {:?}", ok_rep.issues);

        // Mutate source image without updating review -> must detect stale hash!
        std::fs::write(tmp.join("assets/chars/sheet.png"), b"hero_sheet_v2_edited").unwrap();
        let stale_rep = validate_asset_manifest_and_review(&tmp, &manifest, &review);
        assert!(!stale_rep.ok);
        assert_eq!(stale_rep.stale_hashes, 1);
        assert!(stale_rep
            .issues
            .iter()
            .any(|i| i.code == "STALE_SOURCE_HASH"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
