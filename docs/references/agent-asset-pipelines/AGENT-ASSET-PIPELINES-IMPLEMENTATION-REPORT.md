# Agent Asset Pipelines — Implementation Report (P0–P2)

Laporan implementasi clean-room untuk rekomendasi dari audit:
- [`REFERENCE-TO-GAME-KLAD-ANYMOVE-AUDIT.md`](REFERENCE-TO-GAME-KLAD-ANYMOVE-AUDIT.md)
- [`SPINE-ANIMATION-AI-AUDIT.md`](SPINE-ANIMATION-AI-AUDIT.md)

## Batasan Lisensi & Arsitektur (Clean-Room)

- **Tidak ada kode, model, atau dependensi** yang disalin dari repo rujukan (`spine-animation-ai` / PolyForm Noncommercial, `klad` / PolyForm Internal Use, `anymove`, atau `reference-to-game`).
- Seluruh implementasi ditulis ulang dari nol secara clean-room di `core/aetheria-rig` dan `core/aetheria-engine` tanpa menambah crate eksternal pada `Cargo.toml`.

## Ringkasan Modul & Kontrak yang Diimplementasikan

| Fase | Fitur Clean-Room | Lokasi Kode | Aksi `rig_studio` |
|---|---|---|---|
| **P0.1** | Asset Manifest (`aetheria.assets.v1`), Review Contract (`aetheria.review.v1`), SHA-256 `compute_sha256_hex`, dan validator status `accepted` + deteksi hash usang (`STALE_SOURCE_HASH`) | [`core/aetheria-rig/src/asset_manifest.rs`](../../../core/aetheria-rig/src/asset_manifest.rs) | `asset_validate` |
| **P0.2** | Ekstensi kontrak metrik `SheetSplitManifest` (`pixelsPerMeter`, `sourceHash`, `ortho`, `axisConvention`, `masks/<name>.png`) + validator toleransi `validate_sheet_split_manifest` di `visual_hull` | [`core/aetheria-rig/src/sheet_split.rs`](../../../core/aetheria-rig/src/sheet_split.rs), [`core/aetheria-engine/src/tool/rig_studio.rs`](../../../core/aetheria-engine/src/tool/rig_studio.rs) | `sheet_split`, `visual_hull` |
| **P1.1** | Proposal posisi & urutan Z topologis (overlap depth graph) non-destruktif (`cutout-proposal.json` + `cutout_proposal_overlay.png`) + Reversible Adjustment Ledger (`cutout-adjustments.json`) | [`core/aetheria-rig/src/cutout_assist.rs`](../../../core/aetheria-rig/src/cutout_assist.rs), [`core/aetheria-engine/src/tool/rig_pipeline_cmds.rs`](../../../core/aetheria-engine/src/tool/rig_pipeline_cmds.rs) | `cutout_propose`, `cutout_adjust` |
| **P1.2** | `MotionQaGateReport` (`aetheria.motion_qa_gate.v1`) dengan metrik `shortlistPass`, `requiresVisualReview: true`, disclaimer eksplisit, `loopSeamPosErrM`, `loopSeamRotErrDeg`, `viewAgreementScore` | [`core/aetheria-rig/src/motion_qa.rs`](../../../core/aetheria-rig/src/motion_qa.rs) | `qa` (`gateReport`) |
| **P2** | Idempotent Generation Job Ledger (`aetheria.job_ledger.v1`), deduplikasi `payloadHash`, penolakan retry status in-flight ambigu, pelacakan `model`/`seed`/`license`/`costUsd` | [`core/aetheria-rig/src/job_ledger.rs`](../../../core/aetheria-rig/src/job_ledger.rs) | `job_ledger` |

## Verifikasi

- `cargo test -p aetheria-rig --lib asset_manifest` — lolos (vektor NIST SHA-256 & invalidasi hash usang)
- `cargo test -p aetheria-rig --lib sheet_split` — lolos (masker biner `masks/*.png`, `pixelsPerMeter`, `sourceHash`, `validate_sheet_split_manifest`)
- `cargo test -p aetheria-rig --lib cutout_assist` — lolos (recovery offset `(x, y)` + Z-order overlap back/front + apply/revert ledger)
- `cargo test -p aetheria-rig --lib job_ledger` — lolos (deduplikasi job selesai + blokir retry ambigu)
- `cargo test -p aetheria-rig --lib motion_qa` — lolos (`MotionQaGateReport` + penolakan `viewAgreement` rendah)
- `cargo test -p aetheria-engine rig_pipeline_cmds` — lolos (seluruh aksi `rig_studio` + isolasi workspace)

## Batasan Kejujuran (Non-Goals & Scope Limits)

1. `cutout_propose` menggunakan matching template RGBA/siluet CPU deterministik + overlap error scoring pada gambar rakitan (`assembledImagePath`), dan **tidak** mengklaim inferensi bagian tersembunyi berbasis model AI eksternal.
2. `MotionQaGateReport` hanya menghasilkan `shortlistPass` numerik; `requiresVisualReview` selalu bernilai `true` karena angka tidak menggantikan inspeksi visual frame.
3. Tidak ada integrasi API eksternal berbayar atau CDN web player; pipeline tetap bekerja offline & lokal di dalam workspace terisolasi.

## Verifikasi Ulang (`autonomy/docs-closure`, Topik `T007`)

- `cargo test -p aetheria-rig --features spine-importer --lib -- asset_manifest sheet_split cutout_assist job_ledger motion_qa animation_state constraints skin25d spine_importer` -> **28 passed; 0 failed**.
- `cargo test -p aetheria-engine --lib rig_pipeline_cmds` -> **1 passed; 0 failed**.
