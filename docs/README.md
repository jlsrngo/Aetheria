# Dokumentasi AetheriaNexus

Seluruh dokumentasi lama telah dibersihkan agar repositori fokus pada satu visi dan satu arah pengerjaan.

## Dokumen Aktif

1. [Visi & Arah Final Proyek](VISI-DAN-ARAH-PROYEK.md) — tujuan produk akhir (**Animation Film Editor / Pembuat Film Animasi berbasis LLM**), arsitektur 4 lapisan, dan disiplin urutan pengerjaan (Fase 1 → 3).
2. [Aturan & Arah Pengerjaan Forma Core](ARAH-PENGERJAAN-FORMA.md) — pedoman permanen pengembangan internal kernel `core/forma-core` + `core/forma-lang` (7 pilar modeling, larangan membuat geometry engine lain/paralel, kontrak Forma-Pipe/Forma-Lang/grammar tetap utuh).
3. [Aturan & Arah Pengerjaan Aetheria Motion](ARAH-PENGERJAAN-MOTION.md) — pedoman permanen arsitektur kernel-native `core/motion-core` + `core/motion-lang` (Motion Kernel, Motion Grammar/IR, Physics Kernel, Constraint Solver, Simulation World, dan integrasi Forma).
4. [Aturan & Arah Pengerjaan Aetheria Rig](ARAH-PENGERJAAN-RIG.md) — pedoman permanen kernel rigging komposisional `core/rig-core` + `core/rig-lang` + `grammar/aetheria_rig.gbnf` (arbitrary skeleton DAG bebas preset humanoid, constraints/drivers/IK, dan DQS/LBS skinning langsung ke `forma-core::PolyMesh`).
