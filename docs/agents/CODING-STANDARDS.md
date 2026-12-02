# Standar Kode: Modular, React, dan Rust

> Rujukan terperinci dari [`AGENTS.md`](../../AGENTS.md).

## 1. Aturan Modular (Semua Bahasa)

1. **1 modul = 1 alasan untuk berubah.** Nama file menyebut tanggung jawabnya (`motion_linter.rs`, `useMotionPlayback.ts`). Jangan mencampur I/O, logika domain, dan presentasi dalam satu modul.
2. **Fitur baru = modul baru + sambungan tipis**, bukan menumpuk baris ke file besar. Pemicu tinjau (bukan batas keras): file baru atau yang kamu ubah melewati ±400 baris (TS/TSX) atau ±500 baris (Rust) → tulis alasan kohesinya di laporan, atau pecah. File yang sudah >600 baris (mis. `useWorkstationChat.ts` dan `AnalyticsPage.tsx`): jangan menambah fitur baru langsung ke dalamnya; taruh di modul baru lalu impor. Jangan memecah file lama kecuali memang itu tugasnya.
3. **Arah dependensi satu arah, tanpa siklus.** Frontend: `pages`/`components` → `hooks` → `lib`/`types` (`lib/` tidak mengimpor `components/`; jaga). Rust: handler/command → service domain → util. Modul domain tidak mengimpor handler atau UI.
4. **Pakai ulang sebelum menulis.** Cari util yang sudah ada (`lib/utils.ts`, `lib/api.ts`, `paths.rs`) sebelum membuat yang baru. Salinan ganda dari logika yang sama pernah merusak banyak titik panggil sekaligus (lihat komentar di `apps/src/lib/engine.ts`).
5. **Permukaan publik sekecil mungkin.** TS: `export` hanya yang dipakai modul lain. Rust: mulai dari privat, lalu `pub(crate)`; `pub` hanya bila dipakai crate lain.
6. Komentar menjelaskan *mengapa*, bukan *apa*.

## 2. Frontend — Best Practice React (`apps/src/`)

Stack: React 19, Vite, Tailwind 4, TanStack Query, TypeScript strict (`apps/tsconfig.json`). Repo **tidak punya ESLint**, jadi aturan hooks tidak ditegakkan alat — periksa sendiri.

**Struktur & tanggung jawab**
1. 1 komponen/hook = 1 tanggung jawab kohesif. Pecah bila mencampur lebih dari satu concern atau UI berat dengan efek samping; jangan memecah komponen kohesif hanya karena panjang.
2. Folder yang ada: `components/ui` (primitif), `components/layout`, `components/studio` (`HtmlMotionPlayer`, `HtmlFilmStage`, `SceneAudioSync`, `panels/`), `components/workstation`, `components/common`, `hooks/`, `lib/`, `pages/`, `types/`. Domain baru dibuat foldernya saat fiturnya dikerjakan.
3. Komponen presentational hanya menerima props + callback dan tidak memegang state orkestrasi. Logika murni di modul `.ts` terpisah agar bisa dites tanpa render DOM.
4. Tipe eksplisit untuk props, state, payload event, dan respons API. Tipe lintas fitur di `apps/src/types/`; tipe lokal boleh berdampingan dengan modulnya. Pakai `import type` untuk impor tipe saja. Impor memakai path relatif (tidak ada alias `@/`).
5. `any`: dilarang (`0` pemakaian `any` di `apps/src/` telah tercapai); jangan menambah `any`, `@ts-ignore`, maupun `@ts-expect-error`.

**Render, state, dan efek**
6. Render itu murni: tanpa efek samping atau mutasi saat render. Turunkan nilai saat render; jangan menyalinnya ke state lewat `useEffect`.
7. `useEffect` hanya untuk sinkronisasi dengan sistem luar (`DOM API`, timer, listener keyboard/window, `requestAnimationFrame`, `ResizeObserver`, jaringan), dengan dependency lengkap dan fungsi cleanup. Efek yang panjang ditarik ke hook terfokus di `apps/src/hooks/` (contoh: `useMotionPlayback.ts`).
8. State lokal dulu (`useState`); naikkan hanya seperlunya. State lintas-komponen memakai store berbasis `useSyncExternalStore` di `apps/src/hooks/` (pola `useStudioStore.ts`, `useScheduleStore.ts`). Jangan menambah Context atau library state baru tanpa persetujuan.
9. Data dari engine yang perlu di-cache/di-refetch: pakai TanStack Query (`QueryClient` di `App.tsx`), jangan menulis cache manual di `useEffect`. Jangan memakai dua mekanisme untuk data yang sama.
10. **Semua panggilan ke engine lewat `apiFetch` (`lib/api.ts`) atau adapter `lib/engine.ts`.** `fetch()` langsung kehilangan kredensial Basic auth dan base URL.
11. Daftar dinamis memakai `key` stabil dari ID data, bukan index (tersisa 3 pemakaian index warisan di `LiveDocumentPreview.tsx`, `WorkstationLeftExplorer.tsx`, `CenterEditorView.tsx`; jangan menambah).

**Performa**
12. Jangan memakai `memo`/`useMemo`/`useCallback` secara refleks. Pakai bila ada alasan terukur (referensi stabil untuk dependency effect / props anak ber-`memo`, atau perhitungan mahal).
13. Halaman atau panel berat baru → `lazy()` + `Suspense` (pola `AppLayout.tsx`, `CenterTabRenderer.tsx`). Dependensi besar baru dimuat lazy atau dimasukkan ke `manualChunks` di `apps/vite.config.ts`.

**UI, aksesibilitas, keamanan**
14. Pakai primitif `components/ui/` (`Button`, `Card`, `Badge`, `Input`, `Textarea`, `Dialog`) sebelum membuat elemen baru; varian lewat `cva`, penggabungan class lewat `cn` (`lib/utils.ts`). Visual mengikuti [`UI-AND-SKILLS.md`](./UI-AND-SKILLS.md).
15. Elemen interaktif memakai `<button>`/`<a>`/`<input>`, bukan `<div onClick>`; tombol ikon-saja (lucide-react) wajib `aria-label`; fokus keyboard tetap terlihat.
16. Komponen baru tidak memakai `forwardRef` (React 19: `ref` sebagai prop). Pemakaian warisan dibiarkan.
17. Tanpa `dangerouslySetInnerHTML`. HTML/JS milik proyek pengguna hanya dirender di area stage yang dibungkus `ErrorBoundary` (`components/common/ErrorBoundary.tsx`).

**Tes**
18. Logika murni → Vitest `*.test.ts` berdampingan dengan modulnya. Perilaku komponen diverifikasi lewat E2E; jangan membangun infrastruktur tes komponen baru tanpa diminta.

## 3. Engine Rust (`core/` & `src-tauri/`)

Stack: Rust edition 2021, `axum` 0.7, `tokio` (full), `reqwest` (rustls), `serde`; jendela via `tao`/`wry`; shell Tauri v2 di `src-tauri/`. Rute berparameter memakai sintaks axum 0.7 (`/:id`), bukan `{id}`.

**Struktur**
1. **1 file = 1 tanggung jawab kohesif.** Contoh pemisahan di `core/aetheria-engine/src/studio/`: `motion_linter.rs`, `film_inspector.rs`, `film_static_server.rs`, `ffmpeg_pipeline.rs`, `html_renderer.rs`, `universal_interpreter.rs`; serta pada lapisan harness: `tool/film_audio.rs`, `tool/profiles.rs`, `tool/film_state.rs`, `tool/edit.rs`, `session/agent_turn/dynamic_context.rs`.
2. **Baseline konteks harness (terukur `scripts/measure-harness-context.mjs`, formula `ceil(chars/4)`):** jaga efisiensi prompt harness — Baseline F0 (`7861f99`) `default.txt` = `19,482` chr (`~4,871` tok), setelah F1–F6 (`52892f1`) `default.txt` = `16,741` chr, `profile:director` = `10` tool (`16,442` chr), `motion-designer` = `8` tool (`10,951` chr), `qa-verifier` = `7` tool (`10,050` chr), `mg-soft-clay-story/SKILL.md` = `8,955` chr, blok dinamis video unstyled = `2,027` chr (explicit skill = `715` chr, non-video = `427` chr, greeting = `0` chr).
3. **Handler tipis, service kohesif.** Handler Axum dan command Tauri (`src-tauri/src/*_cmds.rs`) hanya memvalidasi input, mendelegasikan ke modul domain, lalu memformat respons. Logika domain tetap di engine, bukan di `src-tauri/`.
4. **Fungsi ramping & konvensi folder.** Ekstrak helper privat saat sebuah fungsi menyentuh beberapa langkah I/O/abstraksi. Jangan mengubah gaya `mod.rs` folder di luar tugas.

**Error & keamanan**
5. Fungsi yang bisa gagal mengembalikan `Result` (pola dominan: `Result<T, String>`). Pesan error menyebut konteks (path/ID). Jangan menambah `anyhow`/`thiserror` tanpa persetujuan.
6. Tidak ada `unwrap()`/`expect()`/`panic!` di jalur input pengguna, I/O, parsing, atau jaringan. Menelan error (`let _ =`) hanya untuk best-effort yang disengaja, dengan komentar.
7. Semua endpoint HTTP berada di balik middleware CORS + Basic auth (`http_guard.rs`, `cors_and_auth_middleware`). Jangan mencetak secret/token/API key/password ke log (`cred_store/`).
8. I/O ke proyek pengguna wajib lewat path guard (`contains_path` / `resolve_isolated_path`).
9. `unsafe` hanya bila perlu (FFI/Windows API). Setiap blok baru wajib berkomentar `// SAFETY:` yang menyebut invarian yang dijaga.
10. Jangan menambah `#[allow(...)]` / `#![allow(...)]` baru tanpa komentar alasan. Tidak ada konfigurasi clippy/rustfmt wajib; jangan jalankan `cargo fmt --all`.

**Async & kontrak API**
11. Jangan memblokir runtime tokio: I/O file besar, CPU berat, atau subprocess sinkron di dalam handler async dipindah ke `tokio::fs`, `tokio::process`, atau `tokio::task::spawn_blocking`. Jangan menambah `std::fs` di jalur async.
12. Jangan menahan guard `std::sync::Mutex` melewati `.await`; gunakan `tokio::sync::Mutex`. Task `tokio::spawn` yang berumur panjang punya jalur berhenti dan tidak membuang error diam-diam.
13. **Kontrak ke frontend:** JSON memakai `camelCase` (`#[serde(rename_all = "camelCase")]`) dan respons dibungkus `{ "data": ... }` (pola dominan). Mengubah bentuk respons berarti mengubah `apps/src/types/` dan `apps/src/lib/engine.ts` pada tugas yang sama, plus menjalankan E2E.
14. Log memakai `println!`/`eprintln!`; jangan menambah `tracing`/`log` tanpa persetujuan.

**Tes**
15. Tes unit di `#[cfg(test)]` pada file yang sama; `#[tokio::test]` untuk kode async. Tes tidak menyentuh folder `workspace/` bawaan atau home pengguna; pakai `std::env::temp_dir()`.
