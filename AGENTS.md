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
4. **Kolaborasi paralel multi-agent (wajib terisolasi):** Jika 2+ agent berjalan bersamaan, tiap agent wajib memakai `git worktree` + branch terpisah dengan kepemilikan file *disjoint* (tanpa overlap, `Cargo.toml` beku), cache Cargo terpisah atau non-bentrok (`target/.cargo-lock`), dan giliran E2E port live (`4196`/`5173`) tidak bersamaan — gabung ke `main` lalu jalankan `npm run test:fast` 1× di akhir (lihat [`MULTI-AGENT-COLLABORATION.md`](docs/agents/MULTI-AGENT-COLLABORATION.md)).

---

## 3. Rujukan Terperinci (Baca Sesuai Area Tugas)

* **Indeks seluruh dokumentasi:** [`docs/README.md`](docs/README.md)

Rincian teknis dipisahkan agar file ini tetap ringkas — buka dokumen yang sesuai saja:

* **Peta Repo, Ground-Truth Benchmarks, & Isolasi Path:** [`docs/agents/REPO-MAP-AND-BENCHMARKS.md`](docs/agents/REPO-MAP-AND-BENCHMARKS.md)
* **Workflow Efisien, Cache Cargo, & Mode Build:** [`docs/agents/EFFICIENT-WORKFLOW.md`](docs/agents/EFFICIENT-WORKFLOW.md)
* **Kolaborasi Multi-Agent Paralel (Worktree, Ownership, Lock & Port):** [`docs/agents/MULTI-AGENT-COLLABORATION.md`](docs/agents/MULTI-AGENT-COLLABORATION.md)
* **Definisi Selesai (Gate Statis, E2E Checklist, Kebersihan Diff):** [`docs/agents/DEFINITION-OF-DONE.md`](docs/agents/DEFINITION-OF-DONE.md)
* **Standar Kode Modular, React/TS, & Rust Engine:** [`docs/agents/CODING-STANDARDS.md`](docs/agents/CODING-STANDARDS.md)
* **Sistem Desain UI & Paket Skill `.aetheria/skills/mg-*`:** [`docs/agents/UI-AND-SKILLS.md`](docs/agents/UI-AND-SKILLS.md)
* **Visi Proyek Final & Pipeline Produksi Film:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md`](docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md)
* **Dokumen implementasi per fase Final Project (Pipeline Film Utuh, Fase 0–7):** [`docs/architecture/final-project/README.md`](docs/architecture/final-project/README.md)
* **Ekstensi Blueprint Chickxel (Pilar 9-16, Bahasa Indonesia):** [`docs/architecture/chickxel-extension/AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md`](docs/architecture/chickxel-extension/AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md)
* **Dokumen implementasi per fase Fase 0–8 (Pilar 9–16, contoh kode referensi Chickxel):** [`docs/architecture/chickxel-extension/README.md`](docs/architecture/chickxel-extension/README.md)
* **Roadmap Character Motion Engine (audit + Fase 0–11):** [`docs/architecture/gerak/README.md`](docs/architecture/gerak/README.md)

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

`Selesai` hanya boleh dipakai bila seluruh gate di [`DEFINITION-OF-DONE.md`](docs/agents/DEFINITION-OF-DONE.md) lulus dan permintaan terpenuhi sepenuhnya. Jika ada gate yang gagal akibat kode pre-existing, buktikan pada baseline sebelumnya, laporkan di *Temuan di luar scope*, dan jangan memperbaikinya diam-diam di luar scope.
