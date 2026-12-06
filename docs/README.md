# Dokumentasi AetheriaNexus

Seluruh dokumentasi lama telah dibersihkan agar repositori fokus pada satu visi dan satu arah pengerjaan.

## Dokumen Aktif

1. [Visi & Arah Final Proyek](VISI-DAN-ARAH-PROYEK.md) — tujuan produk akhir (**Animation Film Editor / Pembuat Film Animasi berbasis LLM**), arsitektur 4 lapisan, dan disiplin urutan pengerjaan (Fase 1 → 3).
2. [Aturan & Arah Pengerjaan Forma Core](ARAH-PENGERJAAN-FORMA.md) — pedoman permanen pengembangan internal kernel `core/forma-core` + `core/forma-lang` (7 pilar modeling, larangan membuat geometry engine lain/paralel, kontrak Forma-Pipe/Forma-Lang/grammar tetap utuh).
3. [Aturan & Arah Pengerjaan Aetheria Motion](ARAH-PENGERJAAN-MOTION.md) — pedoman permanen arsitektur kernel-native `core/motion-core` + `core/motion-lang` (Motion Kernel, Motion Grammar/IR, Physics Kernel, Constraint Solver, Simulation World, dan integrasi Forma).
4. [Aturan & Arah Pengerjaan Aetheria Rig](ARAH-PENGERJAAN-RIG.md) — pedoman permanen kernel rigging komposisional `core/rig-core` + `core/rig-lang` + `grammar/aetheria_rig.gbnf` (arbitrary skeleton DAG bebas preset humanoid, constraints/drivers/IK, dan DQS/LBS skinning langsung ke `forma-core::PolyMesh`).
5. [Aturan & Arah Pengerjaan Aetheria Render](ARAH-PENGERJAAN-RENDER.md) — pedoman permanen GPU renderer & lookdev multi-style `core/aetheria-render` (prioritas #1 Anime Film Halus ala Genshin Impact, lalu 3D Stylized Pixar/Disney & Semi-Realistis; colored thin outline, warm terminator, hair specular, dan layered anime `face_atlas`).
6. [Aturan & Arah Pengerjaan Aetheria Material](ARAH-PENGERJAAN-MATERIAL.md) — pedoman permanen Material & Texture Engine generik `core/material-core` + `core/material-lang` + `grammar/aetheria_material.gbnf` (Material IR, baker 3D berbasis `surface_signals` Forma, konvensi ORM/TBN glTF, bebas hardcoded object nouns).
