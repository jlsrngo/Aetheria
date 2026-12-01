# Fase 3 — Universal Motion Runtime Lintas-Domain (`aetheria-motion`)

Dokumen rencana dan spesifikasi teknis untuk **Fase 3** (Area F: Cross-Domain Interpreter 55% → 100% — prioritas arsitektur tertinggi).

## 1. Arsitektur Target
```text
Universal Motion JSON (aetheria.universal-motion/v1)
        │
        ▼
UniversalMotionRuntime (core/aetheria-motion/src/runtime.rs)
  Parse · Validate · Resolve Targets · Schedule Dependencies · Blend
        │
        ├──▶ Character / Rig Adapter   (core/aetheria-rig)
        ├──▶ Object / Physics Adapter  (ResolvedWorldTransform + AttachmentGraph)
        ├──▶ Camera / Scene Adapter    (Track / Orbit / Easing / FOV)
        ├──▶ 2D / HTML / SVG Adapter   (kompilasi deterministik ke window.AM)
        ├──▶ Text / Shape Adapter      (kompilasi deterministik ke window.AM)
        └──▶ Effects / Shader Adapter  (parameter post-process / blur / painterly)
```

## 2. Rencana Implementasi
1. **Interface `DomainEvaluator` (`runtime.rs`):**
   - Trait `DomainEvaluator: Send + Sync` dengan `domain() -> UniversalDomain` dan `evaluate(&self, ctx: &EvalContext) -> Result<DomainFrameOutput, String>`.
   - `UniversalMotionRuntime` memegang `ChannelRegistry`, `AttachmentGraph`, daftar `DomainEvaluator`, serta penjadwalan urutan evaluasi deterministik (`Object/Anchor -> Camera -> Rig -> 2D/HTML/SVG/Text/Shape -> Effects`).
2. **Adapter Rig (`core/aetheria-rig`):**
   - Membaca `UniversalMotionDoc` (atau adapter dari `RigFilmSpec`) dan mengembalikan state pose/transform karakter tanpa memaksa domain lain bergantung pada `aetheria-rig`.
3. **Adapter 2D/HTML/SVG/Text/Shape/Effects:**
   - Mengompilasi track & timeline domain 2D menjadi payload frame/track deterministik yang siap dikonsumsi runtime `window.AM` (`apps/public/script/aetheria-motion.js`).
4. **Endpoint / Integrasi Engine:**
   - Mengekspos evaluasi/validasi `UniversalMotionDoc` lintas-domain di engine Rust tanpa memecah kompatibilitas `rig-film.json` maupun `story.json` yang sudah ada.

## 3. Kriteria Verifikasi 100%
- **Multi-domain integration test:** 1 file JSON (`aetheria.universal-motion/v1`) menggerakkan **Rig karakter + Object prop + Camera + 2D Text/Shape/Effects** dalam 1 timeline yang sama secara sinkron dan deterministik.
- Seluruh tes lama (`aetheria-rig`, `aetheria-engine`, Vitest) tetap lulus tanpa regresi.
