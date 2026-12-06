# AGENTS.md

Aturan umum untuk AI agent (dan manusia) pada repo ini (**Windows-first: Tauri v2 + Rust + React + mesin motion HTML5/JS**). Jika aturan bertabrakan dengan kenyataan di kode, **berhenti dan laporkan** — jangan memilih diam-diam dan jangan mengarang isi file yang tidak ada.

---

## 1. Prinsip Umum Kerja

1. **Pikir dulu.** Nyatakan asumsi. Jika ada beberapa tafsir atau ketidaksesuaian dengan setup yang ada, paparkan — jangan memilih diam-diam. Sebutkan solusi yang lebih sederhana bila ada.
2. **Sederhana & bedah.** Tulis kode minimum yang menyelesaikan masalah. Sentuh hanya yang perlu; jangan refactor atau menghapus kode/komentar/`any` warisan di luar permintaan (laporkan saja). Setiap baris diff harus dapat ditelusuri ke permintaan.
3. **Berorientasi tujuan & bukti nyata.** Reproduksi bug sebelum memperbaiki; verifikasi kriteria lewat uji nyata (tanpa mock pada lapisan yang diubah) sebelum menyatakan selesai.
4. **Isolasi Workspace (wajib).** Engine/IDE wajib terisolasi penuh dari `workspace/` pengguna lewat `contains_path` & `resolve_isolated_path`; jangan memuat aset `workspace/` atau `benchmarks/` secara statis ke dalam build engine.

---

## 2. Aturan Pengerjaan Efisien (Wajib)

1. **1 tugas = batch terfokus (1–2 topik).** Pecah tugas besar lintas crate/area menjadi sub-topik berurutan yang diuji terarah per sub-topik (`cargo test -p <crate>` + `vitest`), jangan menumpuk perubahan besar sebelum diuji.
2. **Preflight sebelum gate penuh.** Jalankan `cargo check --workspace --tests` (~15 detik, tanpa linking) sebelum memanggil `npm run test:fast` agar compile error tes lintas crate langsung tertangkap.
3. **Jangan membuang waktu build/cache:**
   - **Dilarang** memakai `--release` (`bundle:prepare`, `tauri:build`, `start`, `cargo --release`) untuk dev atau E2E; gunakan `npm run build:engine` / `dev:engine` / `tauri:dev`.
   - **Bekukan tree** (`core/`, `src-tauri/`, `Cargo.toml`) saat `cargo`/`build:engine` berjalan, dan **jangan jalankan dua perintah Cargo bersamaan** (`target/.cargo-lock`).
   - **Jangan sentuh `Cargo.toml`** tanpa alasan tugas (menginvalidasi seluruh cache dependensi Rust).
   - **Hindari cold `git worktree` rebuild** hanya untuk investigasi; periksa riwayat commit (`git show`/`git log`) lebih dulu.
   - Jalankan `npm run test:fast` (atau `-- --allow-dirty`) cukup **1× di akhir** pada tree beku (plus `node scripts/run-visual-regression.mjs` atau spec Playwright yang relevan).
4. **Kolaborasi paralel multi-agent (wajib terisolasi):** Jika 2+ agent berjalan bersamaan, tiap agent wajib memakai `git worktree` + branch terpisah dengan kepemilikan file *disjoint* (tanpa overlap, `Cargo.toml` beku), cache Cargo terpisah atau non-bentrok (`target/.cargo-lock`), dan giliran E2E port live (`4196`/`5173`) tidak bersamaan — gabung ke `main` lalu jalankan `npm run test:fast` 1× di akhir.

---

## 3. Arah Pengerjaan & Rujukan

* **Indeks dokumentasi:** [`docs/README.md`](docs/README.md)
* **Aturan & Arah Pengerjaan Forma Core (WAJIB):** [`docs/ARAH-PENGERJAAN-FORMA.md`](docs/ARAH-PENGERJAAN-FORMA.md)
  - Semua peningkatan kemampuan pemodelan 3D (organic modeling, advanced surface construction, Boolean, declarative sculpting, deformation, procedural geometry, topology management) **wajib** dikembangkan di dalam kernel `core/forma-core` yang sudah ada.
  - **Dilarang** membuat geometry engine alternatif, sistem paralel, generator mesh terpisah di luar Forma, atau menambah LLM baru.
  - Cara komunikasi LLM ↔ Forma, **Forma-Pipe**, **Forma-Lang**, **grammar GBNF**, dan mekanisme eksekusi transaksional **tidak diubah**.
* **Aturan & Arah Pengerjaan Aetheria Motion (WAJIB):** [`docs/ARAH-PENGERJAAN-MOTION.md`](docs/ARAH-PENGERJAAN-MOTION.md)
  - `core/motion-core` + `core/motion-lang` adalah Motion & Physics Kernel (Grammar/IR, Motion Kernel, FK/IK, Physics & Constraint Solver, Simulation World), bukan sekadar JSON interpreter/keyframe easing.
  - Universal Motion JSON & `grammar/aetheria_motion.gbnf` menjadi kontrak komunikasi LLM; renderer tidak menghitung fisika; batas tanggung jawab Forma (geometri) vs Rig (kerangka & skinning) vs Motion (gerak & fisika) wajib dijaga.
* **Aturan & Arah Pengerjaan Aetheria Rig (WAJIB):** [`docs/ARAH-PENGERJAAN-RIG.md`](docs/ARAH-PENGERJAAN-RIG.md)
  - `core/rig-core` + `core/rig-lang` + `grammar/aetheria_rig.gbnf` adalah Arbitrary Compositional Rigging & Skinning Kernel (pure CPU, bebas lock-in preset humanoid, transaksional penuh, DQS/LBS langsung ke `forma-core::PolyMesh`).
  - `core/aetheria-render` tetap sebagai GPU (`wgpu`) character renderer & glTF/VRM runtime; matematika rigging generik tidak boleh dicampur dengan kode GPU.
* **Aturan & Arah Pengerjaan Aetheria Material (WAJIB):** [`docs/ARAH-PENGERJAAN-MATERIAL.md`](docs/ARAH-PENGERJAAN-MATERIAL.md)
  - `core/material-core` + `core/material-lang` + `grammar/aetheria_material.gbnf` adalah Material & Texture Synthesis Kernel (Material IR DAG, 3D geometry-aware baker memakai `forma-core::enhanced::surface_signals`, JSON presets bebas nama objek, dan selektor transaksional).
* **Aturan & Arah Pengerjaan Aetheria Render (WAJIB):** [`docs/ARAH-PENGERJAAN-RENDER.md`](docs/ARAH-PENGERJAAN-RENDER.md)
  - `core/aetheria-render` adalah satu-satunya GPU renderer & lookdev multi-style (prioritas #1 **Anime Film Halus ala Genshin**, lalu 3D Stylized & Semi-Realistis) — dilarang menambah renderer kedua atau menghitung fisika/geometri/rigging di dalam renderer.

---

## 4. Laporan Penutup (Format Wajib)

```
Status: Selesai | Selesai sebagian | Terblokir
Berubah: <1–2 kalimat>
Diverifikasi: <perintah -> hasil>
E2E: <skenario -> hasil, commit yang diuji> | tidak berlaku — <alasan>
Tidak diverifikasi: <apa + alasannya> | tidak ada
Temuan di luar scope: <jika ada>
```

`Selesai` hanya boleh dipakai bila seluruh verifikasi yang relevan lulus dan permintaan terpenuhi sepenuhnya. Jika ada gate yang gagal akibat kode pre-existing, buktikan pada baseline sebelumnya, laporkan di *Temuan di luar scope*, dan jangan memperbaikinya diam-diam di luar scope.
