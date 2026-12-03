# FASE 4 — Unified Motion Orchestrator & Adapter Seluruh Workflow

> **Status:** Implemented (`core/aetheria-engine/src/studio/motion_orchestrator.rs`, `tool/universal_motion_tool.rs` — `cargo test -p aetheria-engine --lib -- motion_orchestrator universal_motion`: passed)  
> **Ketergantungan:** Fase 1–3 (`motion_registry`, `MotionConflictCoordinator`, `feature_selector`)  
> **Target Crate:** `core/aetheria-engine` (`src/studio/motion_orchestrator.rs` + adapters pada `tool/` & `studio/`)

## 1. Tujuan & Definisi Selesai

Menjadikan satu pusat **Unified Motion Orchestrator** sebagai jalur eksekusi resmi seluruh kebutuhan gerakan Aetheria—menggantikan keputusan ad-hoc terpisah antar tool tanpa menghapus UI atau tool yang masih berguna (memakai pola *adapter*).

## 2. Jalur yang Disatukan via Adapter

1. **AI Chat & Tool Calling ([`tool/universal_motion_tool.rs`](../../../core/aetheria-engine/src/tool/universal_motion_tool.rs) & [`tool/catalog.rs`](../../../core/aetheria-engine/src/tool/catalog.rs)):**
   - Tambahkan action/mode terpadu (`orchestrate_scene` / `select_features`) pada `universal_motion` (atau facade orchestrator terarah) sehingga LLM cukup mengirim `SceneMotionIntent`, lalu orchestrator memanggil Feature Selector -> Registry -> Coordinator -> menyusun `UniversalMotionDoc` + extensions yang siap dievaluasi.
2. **Storyboard / HTML Motion ([`tool/storyboard.rs`](../../../core/aetheria-engine/src/tool/storyboard.rs), [`tool/film_scaffold.rs`](../../../core/aetheria-engine/src/tool/film_scaffold.rs)):**
   - Adapter menghasilkan atau menyinkronkan manifest HTML5 `film.json` / `index.html` dengan `UniversalMotionDoc` (`Html2d`/`Svg`/`Text`/`Shape`/`Effects`) sehingga motion graphics & karakter berbagi jam adegan yang sama.
3. **Rig Studio & Physics Intent ([`tool/rig_studio.rs`](../../../core/aetheria-engine/src/tool/rig_studio.rs), [`tool/physics_intent_tool.rs`](../../../core/aetheria-engine/src/tool/physics_intent_tool.rs)):**
   - Adapter menyambungkan output simulasi `physics_intent` dan `rig_studio` langsung sebagai *specialized execution pass* pada `UniversalMotionDoc` / `ShotSchema`, bukan JSON terisolasi tanpa preview.
4. **Motion Capture ([`core/ref_extractor/`](../../../core/ref_extractor/), `bvh_retarget.rs`, `marker_solver.rs`):**
   - Ketika adegan membutuhkan mocap atau cleanup, orchestrator menjadwalkan pass cleanup (`stabilize_lr_swaps`, hysteresis foot-lock) sebelum `RigScene` evaluation.

## 3. Batasan Arsitektur

- **Dilarang membuat orchestrator kedua atau runtime kedua.** Seluruh adapter bermuara ke satu pipeline: `SceneMotionIntent -> FeatureSelectionPlan -> UniversalMotionDoc -> Coordinate/Compile -> Domain Evaluators`.
- **Audio Engine tetap tidak diubah:** [`core/voicebox/`](../../../core/voicebox/) & `film_audio.rs` dipanggil sebagai sumber track/`.levels.json` oleh adapter `facial_lipsync` & timeline audio 4-bus.

## 4. Acceptance Criteria & Pengujian

- Panggilan melalui tool AI `universal_motion`, `produce_video`, `rig_studio`, dan `physics_intent` terhubung ke jalur orkestrator yang sama dan menghasilkan koordinat waktu `t` yang konsisten.
- Tidak ada duplikasi kode solver; semua perhitungan tetap dieksekusi oleh `aetheria-motion`, `aetheria-rig`, dan `window.AM`.
