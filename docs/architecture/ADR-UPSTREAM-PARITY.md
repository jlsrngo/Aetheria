# ADR-001 — Keputusan Arsitektur Paritas Referensi Upstream

- **Tanggal:** 2026-12-03
- **Status:** Accepted (Clean-Room Boundary) · Kandidat Ekstra berlabel *Proposed Deferred (Menunggu Persetujuan Owner)*
- **Baseline:** Commit `1682bb8` (`autonomy/docs-closure`)
- **Rujukan:** [`AUDIT-DOCS-CODE-REFERENCE-2026-12-03.md`](AUDIT-DOCS-CODE-REFERENCE-2026-12-03.md)

---

## Konteks

Repository Aetheria memiliki enam kelompok referensi eksternal ([`modly-adaptation/`](modly-adaptation/README.md), [`spine-runtimes/`](../references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md), [`motion2mixamorig/`](../references/motion2mixamorig/MOTION2MIXAMORIG-AUDIT.md), [`agent-asset-pipelines/`](../references/agent-asset-pipelines/AGENT-ASSET-PIPELINES-IMPLEMENTATION-REPORT.md), [`raster-360/`](raster-360/RASTER-TO-360-RESEARCH.md), dan [`chickxel-extension/`](chickxel-extension/README.md)). Seluruh implementasi di Aetheria harus tetap mematuhi lisensi `GPL-3.0-or-later`, Windows-first offline safety, dan zero non-commercial / proprietary contamination.

---

## Keputusan per Referensi Upstream

| Referensi Upstream | Yang Diadopsi & Terverifikasi di Aetheria | Batas Lisensi / Clean-Room | Keputusan Paritas |
|---|---|---|---|
| **Modly** | `mesh_process.rs` (allowlist modifier `subsurf`/`solidify`/`cloth_folds`/`shrinkwrap`/`curve_ribbon`, non-destructive new `.glb`, `contains_path`), `capability_catalog()` + `validate_schema_value`, `PlanExecutor` | Clean-room Rust; menolak overwrite & skin/UV loss secara eksplisit | **Subset by Design (Implemented)**. *Proposed Deferred (Butuh Persetujuan Owner):* generic extensible `MeshOpsRegistry` dinamis & plugin external adapter (Fase 6 Modly, membutuhkan threat model keamanan). |
| **Spine Runtimes (`4.2`)** | `animation_state.rs`, `constraints.rs` (`Transform`, `Slider`, `PathChain`), `skin25d.rs` (DQS & geometric clipping), fitur opsional `--features spine-importer` | Esoteric Spine runtime berlisensi custom non-OSS; dilarang menyalin atau membundel runtime Spine atau parser `.skel` biner proprietary | **Clean-Room Subset (Implemented & Teruji 28/28)**. *Out of Scope (License):* runtime SDK Esoteric penuh, format `.skel` biner. *Proposed Deferred (Owner):* rantai `mixingFrom` multi-level & listener lengkap C#/TS (`HOLD_MIX`). |
| **Motion2MixamoRig** | `bvh_retarget.rs` (`hysteresis_stance_mask`, dual heel+toe `ToeL/ToeR`, Dykstra 2-ball `hip_reach_delta_two_balls`, quaternion hemisphere continuity), `gltf_clip_retarget.rs` (`measure_model_anatomical_axes`, `canonical_finger_key`), `marker_tracker.py` (`stabilize_lr_swaps`) | `GVHMR`/`SMPL-X` non-commercial; `YOLOv8` AGPL-3.0; aset Adobe Mixamo terikat ToU; dilarang dibundel ke repo | **Clean-Room Algorithmic Subset (Implemented)**. *Out of Scope (License):* bundling `GVHMR`, `SMPL-X`, `YOLOv8`, dan checkpoint inferensi non-commercial. *Proposed Deferred (Owner):* fixture benchmark lintas-bahasa 1:1 & skor kiralitas chest terhadap data SMPL-X. |
| **Agent Asset Pipelines (`spine-animation-ai`, `klad`, `anymove`, `reference-to-game`)** | `asset_manifest.rs` (`SHA-256`, `STALE_SOURCE_HASH`), `sheet_split.rs`, `cutout_assist.rs` (propose & reversible ledger), `motion_qa.rs` (`MotionQaGateReport`, `requiresVisualReview: true`), `job_ledger.rs` (`idempotent payloadHash`), `rig_pipeline_cmds.rs` | `spine-animation-ai` & `klad` berlisensi PolyForm Noncommercial/Internal Use; zero source/model reuse | **Clean-Room Offline Pipeline (Implemented)**. *Out of Scope (License):* model inpainting/hidden-part inference komersial eksternal tanpa izin owner. |
| **Raster-360 & Character Sheet** | `raster_vectorize.rs` (OKLab), `turnaround_bake.rs`, `visual_hull.rs` (Surface Nets + `autoMirror` + IoU), `sdf_extrude.rs`, `auto_rig_hull.rs`, `cutout_rig.rs` (5-view), tool `image_to_3d.rs` (bridge opsional HTTP sidecar) | Pipeline native deterministik di Rust; sidecar AI 3D eksternal (`Pixal3D`/`Hunyuan3D`/`TripoSR`) opsional & terisolasi | **Implemented Offline + Optional Sidecar Bridge**. Single-view 2.5D dilarang diklaim sebagai rekonstruksi 3D punggung penuh tanpa multi-view atau sidecar eksternal. |
| **Chickxel (`1000Pro-1997/Chickxel`)** | Pilar 9–16 (`project_context`, `capability`, `plan_executor`, `visual_eval`, `transaction`, `reference_search`, `ai_benchmark`), plus `aetheria-motion.js` (`extractSubjectMatte`, `drawWindPuppet`, `drawWindParticles`, `pixelateCanvas`) | Clean-room Rust + JS/WebGL2 + HTML5 Canvas | **Implemented & Parity Core Verified** (`chickxel_pilar9_16_integration`, `test-raster-vectorize-e2e.mjs`); live multi-turn model bergantung kuota provider LLM pengguna. |

---

## Konsekuensi

1. Tidak ada modul non-komersial atau proprietary upstream yang diizinkan masuk ke `Cargo.toml` atau build binary Aetheria.
2. Seluruh dokumen audit/laporan wajib menyebut adaptasi eksternal sebagai **clean-room subset** dengan cakupan uji terukur pada kode Aetheria sendiri.
3. Item berlabel *Proposed Deferred* tidak akan dikerjakan tanpa persetujuan eksplisit owner (atau kebutuhan terukur pada arsitektur native).
