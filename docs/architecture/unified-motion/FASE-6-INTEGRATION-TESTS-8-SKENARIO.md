# FASE 6 — Uji Integrasi 8 Skenario Wajib & Laporan Implementasi

> **Status:** Implemented (`core/aetheria-engine/tests/unified_motion_orchestration_e2e.rs` — **8 passed; 0 failed** + [`UNIFIED-MOTION-IMPLEMENTATION-REPORT.md`](../../audit/UNIFIED-MOTION-IMPLEMENTATION-REPORT.md))  
> **Ketergantungan:** Fase 1–5 terimplementasi & terhubung ke preview/timeline/render  
> **Target:** `core/aetheria-engine/tests/unified_motion_orchestration_e2e.rs` (+ Playwright / visual check) & [`UNIFIED-MOTION-IMPLEMENTATION-REPORT.md`](../../audit/UNIFIED-MOTION-IMPLEMENTATION-REPORT.md)

## 1. Tujuan & Definisi Selesai

Membuktikan secara end-to-end (tanpa mock pada lapisan yang diubah) bahwa **Unified Motion Orchestrator & Intelligent Feature Selection** memilih fitur minimal yang tepat, mengombinasikan specialized engines tanpa konflik ownership, menyinkronkan timeline, dan menghasilkan output konsisten pada seluruh **8 skenario wajib**.

## 2. Matriks 8 Skenario Uji Integrasi Wajib

| # | Skenario | Fitur yang Wajib Terpilih | Fitur yang Wajib Tidak Dipilih / Aman | Verifikasi Kriteria Lulus |
|---|---|---|---|---|
| **1** | **Satu karakter berjalan dengan secondary motion** | `locomotion`, `gait_blending`, `foot_ik`, `secondary_spring`/`cloth` | `rigid_physics_ragdoll`, `facial_lipsync` | Tidak ada foot-sliding berlebih (`qa_channels` lulus); rambut/pakaian tertinggal halus pasca gerak |
| **2** | **Karakter berlari, melompat, dan mendarat** | `locomotion`, `trajectory_prediction`, `ik`, `ballistic_physics`, `landing_recovery` | `dialogue_lipsync`, `kinetic_typography` | Fase lari -> lepas landas -> udara -> mendarat mulus tanpa snap mendadak atau tembus lantai |
| **3** | **Dua karakter berinteraksi** | `multi_actor_choreography`, `interaction_graph`, `contact_ik`, `collision_handling` | `single_actor_turntable` | Transfer prop (`PartnerHandoffSpec`) & jarak kontak dalam toleransi; tidak saling tembus |
| **4** | **Dialog dengan ekspresi wajah dan lip-sync** | `facial_expression`, `gaze`, `blinking`, `lipsync` (`.levels.json`), `body_language_overlay` | `locomotion_sprint` | Mulut terbuka/tertutup berkorelasi dengan segmen vokal `levels.json` dan tenang saat hening |
| **5** | **Mocap yang perlu dibersihkan dan di-retarget** | `mocap_import`, `lr_swap_cleanup`, `skeleton_retarget`, `hysteresis_foot_lock` | `procedural_walk_override` | Bebas L/R flip pada tulang ekstrem; quaternion kontinu; kontak kaki ter-lock di stance |
| **6** | **Gerakan kamera yang mengikuti karakter** | `camera_tracking`, `camera_3d`, `camera_fit_framing` | `static_locked_camera` | Bounding box aktor terjaga dalam batas NDC aman sepanjang gerak; patuh aturan sumbu 180° |
| **7** | **Satu adegan gabungan: mocap + IK + physics + procedural** | `mocap_retarget`, `two_bone_ik`, `rapier_physics`, `procedural_overlay` + **Coordinator Rules** | `Irrelevant` domains | Lolos Conflict Coordinator (`0` double-override); tangan IK memegang prop lalu `Release` ke simulasi physics rapi |
| **8** | **Motion graphics bersama animasi karakter** | `html2d_svg_text_shape`, `path_or_easing`, `masking_effects` + `rig_actor_composite` | `ragdoll` | Teks/grafis HTML5 `window.AM` & karakter `RigScene` bergerak sinkron pada timestamp identik `t` dalam 1 stage/render |

## 3. Deliverables & Penutupan

- Jalankan full verification gate sesuai [`DEFINITION-OF-DONE.md`](../../agents/DEFINITION-OF-DONE.md):
  `cargo check --workspace --tests`, `cargo test --workspace`, `cargo test -p aetheria-rig --features spine-importer`, `npm run typecheck`, `npm run build`, `(cd apps && npx vitest run)`, `node scripts/run-visual-regression.mjs`, dan spec Playwright relevan.
- Isi lengkap [`UNIFIED-MOTION-IMPLEMENTATION-REPORT.md`](../../audit/UNIFIED-MOTION-IMPLEMENTATION-REPORT.md) hanya dengan bukti hasil yang benar-benar diamati.
