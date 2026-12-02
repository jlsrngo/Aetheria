# Peta Repository, Isolasi Workspace & Acuan Benchmark

> Rujukan terperinci dari [`AGENTS.md`](../../AGENTS.md).

## 1. Konteks & Peta Repo

* **Target:** aplikasi desktop Windows (`.exe` / `.msi`) — Tauri v2 + Rust + React + mesin motion HTML5/JS modular.
* **Prioritas:** TikTok-first (P0); render lokal tanpa biaya cloud (headless browser CDP murni-Rust + FFmpeg); stok video; penjadwalan; analitik akun (views, likes, followers).
* **Direktori utama:**
  * `apps/` — UI React 19 + Vite + runtime HTML5/JS di `apps/public/script/`
  * `core/aetheria-engine/` — engine Rust (Axum HTTP, session, agent harness, studio/render, desktop bridge)
  * `core/aetheria-motion/` — runtime & kontrak Universal Motion (`aetheria.universal-motion/v1`) murni Rust
  * `core/aetheria-rig/` — rigging 3D/2.5D, IK, animasi prosedural, & renderer `wgpu` (`Legacy`, `NprV2`, `NprV3`)
  * `core/ref_extractor/` — ekstraktor AST & pembanding visual Python
  * `src-tauri/` — shell desktop Tauri v2 (`aetheria-desktop`)
  * `scripts/` — dev/smoke/bundle, `fast-gate.mjs`, & skrip E2E (`test-f1..f6`, `test-showreel-eval-e2e.mjs`, `test-universal-motion-e2e.mjs`, `run-visual-regression.mjs`)
  * `benchmarks/` — ground-truth remake (`labs-showreel-ground-truth/`) & suite regresi visual permanen (`universal-motion-suite/`)
  * `.aetheria/skills/` & `.aetheria/reference/` — skill motion (`mg-*`) & kontrak `AM_API.md` / `RIG_API.md`
  * `e2e/` — suite Playwright E2E + `live-stack.mjs`
  * `docs/architecture/chickxel-extension/` & `docs/architecture/gerak/` — panduan fase Pilar 9–16, roadmap Character Motion, dan spesifikasi Universal Motion
* **Rujukan UI:** [`apps/design.md`](../../apps/design.md) & [`apps/src/index.css`](../../apps/src/index.css) untuk token CSS visual UI (React 19 + Dark/Light/Neobrutalism). `bash` dan `codemode` tetap aktif di agent harness dengan guard anti-eksfiltrasi kredensial/SSRF dan isolasi scratch per sesi.

## 2. Acuan Kebenaran Motion (Ground-Truth & Visual Suite)

* **Ground-truth remake:** [`benchmarks/labs-showreel-ground-truth/`](../../benchmarks/labs-showreel-ground-truth/) menyimpan acuan kebenaran remake manual dari referensi TikTok `@ngorzc` (`labs-showreel-remake.mp4` 1024×576 30fps 25.867s, `film.json`, `script/scene1.js`–`scene8.js` 1.618 baris, [`GROUND_TRUTH_FORENSICS.md`](../../benchmarks/labs-showreel-ground-truth/GROUND_TRUTH_FORENSICS.md), dan baseline skor `compare_result.json` = `0.8123` legacy 19-frame, `compare_result_8mid.json` = `0.8220` 8-mid, `compare_result_v2_fg.json` = `0.7822` metrik foreground-ROI).
  * **Cara pakai:** gunakan hanya sebagai standar kualitas craft (detail vektor, timing sub-beat, tipografi, transisi) dan baseline regresi offline saat menguji perubahan pada `core/ref_extractor/`, `window.AM`, atau agent harness — **dilarang** menyertakan/memuat asset atau kode benchmark ini secara statis ke dalam engine maupun menyalin/memutarnya langsung saat agen menghasilkan proyek pengguna (patuh pada isolasi §3 dan anti-cheat `fidelity_guard.rs`).
* **Suite Regresi Visual Permanen:** [`benchmarks/universal-motion-suite/`](../../benchmarks/universal-motion-suite/README.md) menyimpan 11 skenario JSON permanen, `tolerance.json`, dan baseline PNG (`baselines/rig/` + `baselines/web/`).

## 3. Isolasi Workspace (Aturan Utama)

Engine dan UI IDE wajib sepenuhnya terisolasi dari folder proyek pengguna (`workspace/`, tidak di-track git). Error di folder proyek tidak boleh mematahkan build/runtime IDE.

* Setiap I/O terhadap proyek pengguna wajib lewat path guard: `contains_path` (`core/aetheria-engine/src/paths.rs`) dan `resolve_isolated_path` (`core/aetheria-engine/src/tool/path_guard.rs`).
* Jangan bergantung pada folder `workspace/` bawaan repo, dan jangan memuat asset/kode proyek secara statis saat kompilasi engine.
