# Unify Image-to-3D Workflows Under Aetheria AI Artist + Forma

**Status:** **Terimplementasi & Terverifikasi pada Single-Path Forma + Rigged GLB Pipeline** (`studio::visual_understanding`, `studio::construction_ir`, `studio::image_to_3d_workflow`, `tool::image_to_3d`, `aetheria_rig::rigged_glb`).  
**Prinsip Akhir:** **ONE AI ARTIST, ONE UNIVERSAL CONSTRUCTION IR, ONE FORMA GEOMETRY ENGINE, MULTIPLE INTELLIGENT WORKFLOW TOOLS.**

## Tujuan Utama

Merefaktor Aetheria agar **Image-to-Character** bukan lagi engine independen, bukan sistem geometri terpisah, dan bukan generator mesh khusus — melainkan **AI Workflow Tool** yang diorkestrasi oleh **Aetheria AI Artist** menggunakan **Forma sebagai Single Source of Truth untuk seluruh konstruksi geometri 3D**.

> [!IMPORTANT]
> Dokumen ini bukan sekadar rename modul. Implementasi nyata harus mengubah arsitektur dan jalur eksekusi hingga seluruh konstruksi geometri melewati satu Construction IR universal dan satu kernel Forma.

## Indeks Fase

| Fase | Dokumen | Cakupan |
| :--- | :--- | :--- |
| **Fase 1** | [`FASE-1-AUDIT-DAN-DEKOPEL-TOOL.md`](./FASE-1-AUDIT-DAN-DEKOPEL-TOOL.md) | Audit 17 subsistem pada `HEAD` + Refaktor Image-to-Character menjadi AI Workflow Tool (11 langkah) |
| **Fase 2** | [`FASE-2-VISUAL-UNDERSTANDING.md`](./FASE-2-VISUAL-UNDERSTANDING.md) | Kemampuan Visual Understanding reusable lintas aset + semantik anatomi karakter & representasi ketidakpastian oklusi |
| **Fase 3** | [`FASE-3-CONSTRUCTION-IR-DAN-FORMA.md`](./FASE-3-CONSTRUCTION-IR-DAN-FORMA.md) | Universal Construction IR (JSON terstruktur) + Routing 100% geometri melalui Forma |
| **Fase 4** | [`FASE-4-MIGRASI-DAN-RIGGING.md`](./FASE-4-MIGRASI-DAN-RIGGING.md) | Penghapusan generator geometri karakter duplikat (sambil menjaga analisis/rigging) + batas tanggung jawab Rigging & Animasi Aetheria |
| **Fase 5** | [`FASE-5-MULTI-WORKFLOW-DAN-WASM.md`](./FASE-5-MULTI-WORKFLOW-DAN-WASM.md) | Kesiapan multi-workflow (`Image-to-*`, `Text-to-3D`), validasi + targeted repair, dan eksekusi Browser-First (Forma Rust/WASM) |
| **Fase 6 & DoD** | [`FASE-6-TESTING-DOD-DAN-LAPORAN.md`](./FASE-6-TESTING-DOD-DAN-LAPORAN.md) | Integration tests wajib, Strict Rules, 11-poin Definition of Done, dan Format Laporan Akhir |
