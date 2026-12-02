# Panduan Pengerjaan Efisien (Build, Cache, & Scope)

> Rujukan terperinci dari [`AGENTS.md`](../../AGENTS.md). Ikuti panduan ini untuk mencegah rebuild Windows 5–12 menit yang berulang.

## 1. Disiplin Scope & Batching

1. **1 Tugas = 1–2 Topik Terfokus:** Jangan menumpuk refactor 6–8 area lintas crate dalam satu eksekusi tanpa verifikasi per langkah. Pecah pekerjaan besar menjadi sub-topik berurutan, uji crate yang disentuh per topik, lalu lanjutkan ke topik berikutnya.
2. **Jangan Ulangi Audit di Luar Scope:** File yang sudah dibaca atau dicatat tidak perlu diaudit ulang penuh. Cari lokasi persis lewat grep lalu baca bagian relevan saja.

## 2. Build Mode: Debug Harian vs Rilis Penuh

`Cargo.toml` mengatur `[profile.release]` dengan `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, dan `strip = true` (~18 menit build/link). Gunakan jalur yang tepat:

| Kebutuhan | Perintah | Mode & Kapan Dipakai |
|---|---|---|
| Cek kompilasi & test lintas workspace cepat | `cargo check --workspace --tests` | **Tanpa linking (`~15–20 detik` setelah cache hangat)**. Wajib dijalankan setelah edit besar sebelum memanggil `npm run test:fast` agar error kompilasi unit/integrasi test tertangkap instan. |
| Compile & tes harian engine (`core/`) | `npm run build:engine` / `npm run dev:engine` / `npm run check:rs` (atau `npm run dev:desktop` / `npm run dev:app`) | **Debug incremental (`~4.6 detik` setelah cache dependensi)**. Pakai ini untuk iterasi coding, bugfix, dan tes API/Playwright (`e2e/live-stack.mjs` otomatis memilih biner terbaru di `target/debug` atau `target/release`). |
| Verifikasi desktop Tauri harian (`src-tauri/` + UI) | `npm run tauri:dev` | **Debug + Vite HMR (`devUrl`)**. Menjalankan shell desktop Tauri mode debug tanpa full release link maupun re-embed `apps/dist`. |
| Full rilis / `.exe` portable & installer | `npm run bundle:prepare` (atau `npm run tauri:build`, `npm run start`) | **Release penuh (`--release`, LTO `thin`, `codegen-units = 1`)**. Hanya dijalankan untuk `tauri:build`, `bundle:prepare`, dan pengukuran performa. |
| Iterasi selektif berbasis `git diff` | `npm run test:changed` (atau `-- --no-build` / `-- --base <ref>` / `-- --dry-run`) | **Terarah otomatis** — hanya menguji crate/frontend/E2E yang terdampak perubahan (`docs/*.md` nol build; `apps/` tanpa Rust; `aetheria-rig` tanpa rebuild tes `engine`/`desktop`). |
| Gate final terpadu lintas-lapisan | `npm run test:fast` (atau `-- --allow-dirty` sebelum commit) | **Terorkestrasi** (paralel `cargo test --workspace` ‖ `vite build`, lalu `typecheck` ‖ `vitest` ‖ `build:engine` → 2× social E2E + `visual-regression`). |

* **Aturan keras agent:** Dilarang memakai `--release` untuk dev/E2E (`npm run bundle:prepare`, `npm run tauri:build`, `npm run start`, atau `cargo build/run --release`). Jalur release hanya boleh dijalankan untuk `tauri:build`, `bundle:prepare`, dan pengukuran performa saat diminta eksplisit.

## 3. Anti-Invalidasi Cache & Waktu Compile Windows

1. **Bekukan tree saat build/test berjalan:** Jangan mengedit atau meng-commit file di `core/`, `src-tauri/`, atau `Cargo.toml` ketika `cargo test` / `build:engine` / `test:fast` sedang berjalan — satu edit di tengah jalan memaksa rebuild ulang.
2. **Jangan jalankan dua perintah Cargo paralel:** Dua `cargo` / `rustc` bersamaan saling menunggu `target/.cargo-lock`. Jalankan Cargo secara sekuensial atau serahkan paralelisasi ke `fast-gate.mjs`.
3. **Iterasi harian pakai tes terarah:** Selama coding maupun gate antara pada rangkaian multi-topik, gunakan `npm run test:changed` (atau `npm run test:changed -- --no-build`) / jalankan hanya crate yang berubah (`npm run test:engine`, `cargo test -p aetheria-motion`, atau `cargo test -p aetheria-rig`) + `npm run build:engine` + E2E topik — tunda `cargo test --workspace`, `-p aetheria-desktop`, dan `npm run test:fast` sampai topik terakhir / seluruh edit selesai.
4. **Jangan sentuh `Cargo.toml` tanpa alasan tugas:** Mengubah profil, feature, atau dependensi meng-invalidasi seluruh cache crate pihak ketiga (`wgpu`, `windows`, dll.).
5. **Hindari cold `git worktree` rebuild sebarangan:** Membuat worktree sementara untuk mengetes `HEAD` lama tanpa shared cache meng-compile ulang `wgpu`/`windows` dari nol (~5–6 menit). Periksa dulu `git show` / `git log` pada file pemicu sebelum membangun worktree dingin.
6. **Gate final gunakan `npm run test:fast` 1× di akhir:** Hindari menjalankan `typecheck` → `build` → `vitest` → `cargo test --workspace` → `build:engine` → `visual-regression` secara serial berulang-ulang ketika kode masih berubah.
7. **Rekomendasi lokal Windows:** Mengaktifkan `lld-link` / `rust-lld` dan `sccache` pada konfigurasi Cargo lokal mempercepat proses linking biner Rust (`aetheria-engine` & `aetheria-desktop`) 3–5× tanpa mengubah `Cargo.toml` repo.
