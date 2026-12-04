# Aetheria Documentation Index

Indeks dokumentasi repository. **Kode dan perilaku runtime menjadi sumber kebenaran implementasi.** Blueprint/roadmap menyatakan tujuan dan proposal, bukan bukti fitur tersedia.

## Struktur dokumentasi

| Direktori | Fungsi | Titik masuk |
|---|---|---|
| [`agents/`](agents/) | Aturan agent, workflow, coding standards, kolaborasi, dan verifikasi | [`AGENTS.md`](../AGENTS.md) · [Repo map](agents/REPO-MAP-AND-BENCHMARKS.md) · [Definition of done](agents/DEFINITION-OF-DONE.md) · [Prompt autonomous loop](agents/AUTONOMOUS-MAIN-AGENT-PROMPT.md) · [Backlog](agents/AUTONOMOUS-BACKLOG.md) |
| [`architecture/chickxel-extension/`](architecture/chickxel-extension/) | Clean-room blueprint Pilar 0–8, ekstensi AI tooling Pilar 9–16, fase dan gap audit | [Indeks ekstensi](architecture/chickxel-extension/README.md) |
| [`architecture/modly-adaptation/`](architecture/modly-adaptation/) | Audit source Modly, audit arsitektur Aetheria, pemetaan clean-room, target architecture, roadmap bertahap | [Indeks riset](architecture/modly-adaptation/README.md) |
| [`architecture/final-project/`](architecture/final-project/) | Visi film studio dan roadmap pipeline produksi | [Visi](architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md) · [Indeks fase](architecture/final-project/README.md) |
| [`architecture/gerak/`](architecture/gerak/) | Character Motion Engine, Universal Motion, dan gerbang Prompt 23 (`MAKSUD`) | [Indeks gerak](architecture/gerak/README.md) · [Contract spec](architecture/gerak/UNIVERSAL-MOTION-SPEC.md) · [MAKSUD-GERBANG](architecture/gerak/qa/MAKSUD-GERBANG.md) |
| [`architecture/unified-motion/`](architecture/unified-motion/) | Spesifikasi & implementasi bertahap Unified Motion Orchestration + Intelligent Feature Selection (Fase 1–6 terimplementasi; lihat audit) | [Spesifikasi utama](architecture/UNIFIED-MOTION-ORCHESTRATION.md) · [Audit jalur](audit/UNIFIED-MOTION-ORCHESTRATION-AUDIT.md) · [Indeks fase](architecture/unified-motion/README.md) |
| [`physics/`](physics/) | Audit fisika referensi Blender, arsitektur Simulation Core (`sim_core`, XPBD cloth, soft body), dan roadmap Fase 0–8 | [Audit Blender](physics/BLENDER_REFERENCE_AUDIT.md) · [Arsitektur](physics/SIMULATION_CORE_ARCHITECTURE.md) · [Roadmap](physics/PHYSICS_IMPLEMENTATION_ROADMAP.md) |
| [`architecture/karakter/`](architecture/karakter/) | Pipeline lembar model karakter → blueprint 3D (Prompt 24) dan tracker sisa Prompt 23–24 | [TEMPLATE-GERBANG](architecture/karakter/TEMPLATE-GERBANG.md) · [Sisa Prompt 23 & 24](architecture/karakter/PROMPT-23-24-REMAINING.md) |
| [`architecture/raster-360/`](architecture/raster-360/) | Riset raster → rotasi 360°: batas informasi, opsi non-AI, model image-to-3D, dan rekomendasi pipeline | [Laporan riset](architecture/raster-360/RASTER-TO-360-RESEARCH.md) · [Laporan implementasi](architecture/raster-360/RASTER-TO-360-IMPLEMENTATION-REPORT.md) · [Sheet karakter → 3D bergerak](architecture/raster-360/CHARACTER-SHEET-TO-ANIMATABLE-3D.md) · [Laporan implementasi sheet](architecture/raster-360/CHARACTER-SHEET-IMPLEMENTATION-REPORT.md) |
| [`architecture/motion-engine/`](architecture/motion-engine/) | Riset reuse Motion Engine: Prompt2Rig, v2bm, Motion2MixamoRig, Anny, canonical motion, registry, lisensi, fase | [Indeks](architecture/motion-engine/README.md) · [Referensi & audit](architecture/motion-engine/01-RESEARCH-AND-REFERENCES.md) · [Target arsitektur](architecture/motion-engine/02-TARGET-ARCHITECTURE.md) · [Fase & gate](architecture/motion-engine/03-IMPLEMENTATION-AND-GATES.md) |
| [`architecture/asset-engine/`](architecture/asset-engine/) | Universal Asset Engine & AI creative control: audit image/asset/AI/3D/security, arsitektur, fase, testing | [Indeks](architecture/asset-engine/README.md) · [Audit](architecture/asset-engine/01-AUDIT.md) · [Arsitektur & fase](architecture/asset-engine/02-ARCHITECTURE-AND-PHASES.md) · [Testing & laporan](architecture/asset-engine/03-TESTING-AND-REPORTING.md) |
| [`references/spine-runtimes/`](references/spine-runtimes/) | Riset adopsi Spine Runtimes: arsitektur playback, lisensi, gap Aetheria, dan usulan `AnimationState` | [Laporan adopsi](references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md) · [Laporan implementasi](references/spine-runtimes/SPINE-ADOPTION-IMPLEMENTATION-REPORT.md) |
| [`references/agent-asset-pipelines/`](references/agent-asset-pipelines/) | Audit pipeline aset/gerak agentik: kontrak bukti, authoring 2D, motion capture, dan lisensi | [Audit reference-to-game, klad, anymove](references/agent-asset-pipelines/REFERENCE-TO-GAME-KLAD-ANYMOVE-AUDIT.md) · [Audit spine-animation-ai](references/agent-asset-pipelines/SPINE-ANIMATION-AI-AUDIT.md) · [Laporan implementasi](references/agent-asset-pipelines/AGENT-ASSET-PIPELINES-IMPLEMENTATION-REPORT.md) |
| [`references/motion2mixamorig/`](references/motion2mixamorig/) | Audit retargeting video-to-Mixamo, kalibrasi kiralitas T-pose, foot-lock tumit/bola kaki, dan lisensi upstream | [Audit & adopsi Motion2MixamoRig](references/motion2mixamorig/MOTION2MIXAMORIG-AUDIT.md) |
| [`references/mesh-avatar-chiffon/`](references/mesh-avatar-chiffon/) | Riset source code Mesh Avatar Studio + Chiffon: layer/mesh/rig/hair/cloth, XPBD, collision, skinning, arsitektur terpadu | [Indeks](references/mesh-avatar-chiffon/README.md) · [Mesh Avatar Studio](references/mesh-avatar-chiffon/01-MESH-AVATAR-STUDIO.md) · [Chiffon](references/mesh-avatar-chiffon/02-CHIFFON.md) · [Audit & arsitektur](references/mesh-avatar-chiffon/03-AETHERIA-AUDIT-AND-ARCHITECTURE.md) |
| [`legal/`](legal/) | Lisensi data gerak/model dan atribusi | [Kredit gerak](legal/CREDITS-GERAK.md) · [Lisensi data](legal/LISENSI-DATA-GERAK.md) · [Lisensi model](legal/LISENSI-MODEL-KARAKTER.md) |

## Baca berdasarkan tugas

- **Aturan kerja agent:** mulai [`AGENTS.md`](../AGENTS.md), lalu dokumen yang relevan di `agents/`.
- **AI tooling / project context / evaluasi:** baca blueprint ekstensi Chickxel dan [indeks fasenya](architecture/chickxel-extension/README.md). Clean-room blueprint adalah fondasi teknis terpisah.
- **Pipeline produksi film penuh:** baca [visi final](architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md), lalu [fase final-project](architecture/final-project/README.md).
- **Keputusan paritas referensi upstream (ADR):** baca [ADR-001 Upstream Parity](architecture/ADR-UPSTREAM-PARITY.md).
- **Rotasi 360° dari karakter raster / batas pipeline 2.5D:** baca [laporan riset raster → 360°](architecture/raster-360/RASTER-TO-360-RESEARCH.md).
- **Sheet karakter multi-view → aset bergerak:** baca [analisis sheet karakter → 3D animatable](architecture/raster-360/CHARACTER-SHEET-TO-ANIMATABLE-3D.md). Mencakup tiga jalur (2.5D cutout, visual hull, image-to-3D), gap `sheet_split`/auto-rig, dan QA.
- **Referensi runtime animasi eksternal / adopsi Spine:** baca [laporan adopsi Spine Runtimes](references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md). Fokusnya bukan menyalin kode Spine, melainkan konsep playback, lisensi, dan gap `AnimationState` di Aetheria.
- **Pipeline aset/gerak agentik / audit repo eksternal:** baca [audit reference-to-game, klad, anymove](references/agent-asset-pipelines/REFERENCE-TO-GAME-KLAD-ANYMOVE-AUDIT.md). Mencakup kontrak bukti aset, rig 2D, motion capture dua-view, lisensi, dan rekomendasi adopsi.
- **Runtime gerak / rig / kamera / motion graphics:** baca [roadmap gerak](architecture/gerak/README.md) dan [Universal Motion contract](architecture/gerak/UNIVERSAL-MOTION-SPEC.md). Source of truth implementation ada di `core/aetheria-motion/`.
- **Unified Motion Orchestration & Feature Selection (desain):** baca [spesifikasi utama](architecture/UNIFIED-MOTION-ORCHESTRATION.md), [audit jalur motion](audit/UNIFIED-MOTION-ORCHESTRATION-AUDIT.md), dan [roadmap per fase](architecture/unified-motion/README.md).
- **Lisensi dan atribusi:** gunakan dokumen di `legal/` dan root `LICENSE`.

## Status dokumen dan perubahan

- Dokumen fase berstatus **roadmap/proposal** sampai kode terintegrasi dan acceptance criteria diuji.
- Persentase awal di roadmap bersifat historis; jangan gunakan sebagai readiness terkini tanpa audit pada commit target.
- Audit mencatat baseline commit dan gate yang benar-benar dijalankan. Temuan audit lama perlu diperiksa terhadap `HEAD`.
- Bila link/claim berbeda dari source code, catat konflik dan perbaiki rujukan. Jangan mengarang status implementasi, test, benchmark, atau kualitas artistik.
- Hindari salinan spesifikasi: visi mendefinisikan tujuan, blueprint menentukan persyaratan, indeks fase mengarahkan urutan kerja, kode menentukan perilaku aktual.
