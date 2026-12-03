# Motion Engine — Research, Reuse & Native Integration

**Status:** Fase 0–1 Implemented (`AETHERIA_MOTION_ENGINE_REUSE_AUDIT.md`, `AETHERIA_MOTION_ENGINE_ARCHITECTURE.md`, `AETHERIA_CANONICAL_MOTION_SCHEMA.md`, `studio/motion_registry.rs`). Dokumen sumber dipecah dari prompt root `aetheria-motion-engine-research-and-implementation-prompt.md`.

## Tujuan

Audit dan kembangkan Motion Engine Aetheria dengan mempelajari komponen open-source yang benar-benar berguna dari Prompt2Rig, VideoIntoBlenderModel, Motion2MixamoRig, Anny, dan anny-js. Jangan rewrite besar dan jangan integrasikan dependency sebelum kode, kompatibilitas, performa, serta lisensinya diverifikasi.

## Instruksi utama

- Mulai dari arsitektur dan implementasi terbaru di repository, bukan dokumentasi lama.
- LLM adalah designer/planner yang menghasilkan **Motion Blueprint JSON**; Aetheria mengeksekusi lewat engine, solver, rig, scene, dan animation runtime sendiri.
- LLM tidak menulis JavaScript/Rust/Python per-frame sebagai hasil utama.
- Blender/Remotion bukan runtime wajib; model AI eksternal hanya adapter opsional.
- Hasil motion harus dipakai karakter/rig Aetheria, bukan hanya demo/Mixamo.
- **Jangan coding sebelum audit selesai.** Buat laporan temuan, mapping reuse, risiko, dan rencana.

## Indeks dokumen

1. [Referensi eksternal & audit Aetheria](01-RESEARCH-AND-REFERENCES.md) — Prompt2Rig, v2bm, Motion2MixamoRig, Anny/anny-js, klasifikasi status, deliverable audit.
2. [Target arsitektur, canonical motion, modul, registry](02-TARGET-ARCHITECTURE.md) — diagram dua jalur motion, prinsip desain, schema canonical, 5 modul inti, capability registry, MCP.
3. [Performa, lisensi, fase, testing, larangan](03-IMPLEMENTATION-AND-GATES.md) — resource strategy, license/security gate, Phase 0–6, test matrix, larangan, deliverable akhir.

## Deliverable akhir

- `docs/audits/AETHERIA_MOTION_ENGINE_REUSE_AUDIT.md`
- `docs/architecture/AETHERIA_MOTION_ENGINE_ARCHITECTURE.md`
- `docs/architecture/AETHERIA_CANONICAL_MOTION_SCHEMA.md`
- Dependency/model/license inventory.
- Implementasi bertahap + test + laporan eksekusi.
- Dokumentasi Text-to-Motion dan Video-to-Motion.
- Daftar fitur belum selesai + alasan teknis.

## Hubungan dengan dokumen lain

- Roadmap karakter motion yang sudah ada: [`../gerak/README.md`](../gerak/README.md).
- Pipeline film/audio/timeline: [`../final-project/README.md`](../final-project/README.md).
- Referensi mesh/XPBD/Chiffon: [`../../references/mesh-avatar-chiffon/README.md`](../../references/mesh-avatar-chiffon/README.md).
