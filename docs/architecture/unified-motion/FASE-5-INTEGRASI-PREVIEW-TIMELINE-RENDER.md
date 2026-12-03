# FASE 5 — Integrasi Timeline, Browser Preview, QC & Export

> **Status:** Implemented (`studio/film_project/schema.rs`, `studio/render_cache.rs`, `studio/film_qc.rs`, HTTP `/api/studio/motion/{capabilities,orchestrate}` — `render_cache` & `film_qc` tests passed)  
> **Ketergantungan:** Fase 4 (`motion_orchestrator`)  
> **Target:** `core/aetheria-engine/src/studio/`, `core/aetheria-engine/src/studio/film_qc.rs`, `apps/src/components/studio/`

## 1. Tujuan & Definisi Selesai

Memastikan hasil orkestrasi multi-engine benar-benar tampil di **Timeline, Preview Browser-First, Evaluasi QC, Partial Render Cache, dan Final Export MP4/WebM** sebagai satu kesatuan jam adegan (*scene clock*).

## 2. Titik Integrasi Nyata

1. **Timeline & Shot Contract ([`film_project/`](../../../core/aetheria-engine/src/studio/film_project/mod.rs), [`Timeline.tsx`](../../../apps/src/components/studio/Timeline.tsx)):**
   - Setiap `ShotSchema` menyimpan hasil orkestrasi (`universal_motion`, daftar `selected_engines`, dan `render_cache_hash`), tersinkron ke `FilmTimeline` + `AudioArrangementSchema` 4 track (`dialogue`, `music`, `ambient`, `sfx`).
   - Kurva UI `motionCurveMath.ts` (F-Curves, NLA Strips, Drivers) tersambung deterministik terhadap frame yang sama.
2. **Browser-First Live Preview ([`StudioPreview.tsx`](../../../apps/src/components/studio/StudioPreview.tsx), [`HtmlFilmStage.tsx`](../../../apps/src/components/studio/HtmlFilmStage.tsx), [`SceneAudioSync.tsx`](../../../apps/src/components/studio/SceneAudioSync.tsx)):**
   - Preview menayangkan gabungan layer HTML5/`window.AM` (motion graphics, teks kinetik, partikel angin, sprite/2D) sekaligus layer/overlay frame dari `aetheria-rig` (`RigScene`) yang tersinkron dengan `AudioArrangement` & lip-sync tanpa Remotion.
3. **Evaluasi QC & Render Partial Cache ([`render_cache.rs`](../../../core/aetheria-engine/src/studio/render_cache.rs), [`film_qc.rs`](../../../core/aetheria-engine/src/studio/film_qc.rs), [`renderer.rs`](../../../core/aetheria-engine/src/studio/renderer.rs)):**
   - `compute_shot_render_hash` turut meng-hash `selected_engines` + `extensions` agar revisi physics/mocap/mograph menginvalidasi hanya shot yang berubah.
   - `evaluate_film_qc` mengecek konflik orkestrator, foot-sliding/joint snap, blank frame, lip-sync RMS, clipping audio, dan mengarahkan koreksi terarah ke shot terkait.

## 3. Acceptance Criteria & Pengujian

- Menggeser scrub frame (`t`) pada Preview menggerakkan rig 3D/2.5D, prop physics ter-bake, animasi HTML5/`window.AM`, kamera tracking, dan audio 4-bus secara sinkron pada frame identik.
- Revisi pada 1 parameter motion graphics atau 1 key IK di Shot 2 tidak me-render ulang Shot lainnya (`cache_hits >= N-1`).
- Seluruh suite Studio existing (`studio-toolbar-layout`, `studio-motion-editor`, `gelombang1-security-studio`, `run-visual-regression.mjs`) tetap lulus `0 failed`.
