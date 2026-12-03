# FASE 3 — Intelligent Feature Selector Kontekstual

> **Status:** Implemented (`core/aetheria-engine/src/studio/feature_selector.rs` — `cargo test -p aetheria-engine --lib feature_selector`: 4 passed, 0 failed)  
> **Ketergantungan:** Fase 1 (`motion_registry`) & Fase 2 (`MotionConflictCoordinator`)  
> **Target Crate:** `core/aetheria-engine/src/studio/feature_selector.rs`

## 1. Tujuan & Definisi Selesai

Membangun engine pemilih fitur cerdas yang menerjemahkan deskripsi kebutuhan adegan dari LLM (`SceneMotionIntent`) menjadi **rencana pemilihan fitur minimalis & tepat sasaran**: menandai fitur `Required`, `Optional`, `Irrelevant`, dan `Unavailable` berdasarkan konteks nyata adegan—bukan menyalakan seluruh solver sekaligus.

## 2. Desain `SceneMotionIntent` -> `FeatureSelectionPlan`

Input dari LLM (AI Chat / Director / Pre-Production):
- `summary`: deskripsi tindakan adegan
- `actors`: daftar karakter & kondisi (`speechActive`, `clothingOrHair`, `emotion`, `hasMocapRef`, `personality`)
- `actions`: tag semantik terstruktur (`walk`, `run_jump_land`, `two_actor_interaction`, `emotional_dialogue`, `camera_follow`, `mocap_import`, `mograph_overlay`, `physics_impact`)
- `props`: objek berinteraksi (`carried`, `physicsBodies`, `collidable`)
- `camera_goal` & `mograph_elements`

Output deterministik `FeatureSelectionPlan`:
- `selected_engines`: sub-graf engine minimal terurut dependensinya dari `SpecializedEngineRegistry`
- `classification`: peta status tiap capability (`Required` | `Optional` | `Irrelevant` | `Unavailable`) + alasan singkat
- `conflict_resolution_rules`: aturan prioritas koordinasi (Fase 2) bila >= 2 engine aktif pada entitas yang sama
- `missing_inputs`: daftar input wajib yang belum lengkap (mis. dialog butuh `.wav`/`.levels.json` atau mocap butuh `.bvh`/`markerTrack`) agar agen melakukan pre-step yang tepat, bukan gagal diam-diam.

## 3. Acceptance Criteria & Pengujian

- Adegan "berjalan biasa" memilih `locomotion`, `gait_blending`, `foot_ik`, `secondary_spring` dan menandai `facial_lipsync` + `rigid_physics_ragdoll` sebagai `Irrelevant`.
- Adegan "berlari lalu melompat & mendarat" mengaktifkan `trajectory_prediction`, `ballistic_physics`, `ik`, `landing_recovery` dengan transisi phase bersih.
- Adegan "dialog emosional" memilih `facial_expression`, `gaze`, `blinking`, `lipsync`, `body_language` tanpa mengaktifkan solver lari/ragdoll.
- Adegan meminta fitur `Unavailable` (mis. FBX importer atau Remotion) mengembalikan status `Unavailable` dengan fallback lokal yang sah, tidak pernah berhalusinasi.
- Unit test `cargo test -p aetheria-engine --lib feature_selector` lulus `0 failed`.
