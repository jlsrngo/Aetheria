# Panduan Kolaborasi Multi-Agent Paralel

> Rujukan terperinci dari [`AGENTS.md`](../../AGENTS.md). Ikuti aturan ini setiap kali 2+ agent (misalnya 2 sesi terpisah atau sub-tim `/teamwork`) mengerjakan tugas pada repo ini di waktu bersamaan agar tidak terjadi konflik file, invalidasi cache Rust, maupun bentrok port E2E.

---

## 1. Isolasi Working Tree (`git worktree` + Branch Terpisah)

**Dilarang keras** menjalankan dua agent writer di working directory yang sama (`E:\JS\Aetheria`) secara bersamaan. Edit paralel pada tree yang sama akan membatalkan build incremental (`EFFICIENT-WORKFLOW.md`), merusak hasil `cargo test`, dan menimbulkan konflik Git.

Siapkan worktree dan branch terpisah sebelum agent kedua mulai menulis:

```powershell
# Contoh untuk 2 agent paralel dari root repo:
git checkout -b feat/agent1-topic
git worktree add ..\Aetheria-agent2 -b feat/agent2-topic
```

- **Agent 1** bekerja hanya di root utama repo Aetheria, branch `feat/agent1-topic`.
- **Agent 2** bekerja hanya di worktree kedua `..\Aetheria-agent2`, branch `feat/agent2-topic`.
- Setelah merge ke `main` selesai dan lolos gate, hapus worktree sementara (`git worktree remove ..\Aetheria-agent2`).

---

## 2. Pembagian Kepemilikan File (*Disjoint Ownership*)

Sebelum mulai, tetapkan batas kepemilikan file/direktori agar tidak ada overlap saat merge:

| Peran | Kepemilikan Umum yang Aman | Larangan Sentuh |
|---|---|---|
| **Agent A (Backend & Rig Core)** | `core/aetheria-rig/src/*`, `core/aetheria-engine/src/{desktop,files.rs,studio,tool,mcp}/*` *(kecuali file kontrak bersama yang diserahkan ke Agent B)* | `apps/src/*`, `apps/public/script/*`, `e2e/*`, direktori docs milik Agent B, `.aetheria/*`, `Cargo.toml` |
| **Agent B (Frontend UI, Stage JS, Motion, Docs)** | `apps/src/*`, `apps/public/script/*`, `e2e/*`, `core/aetheria-motion/src/*`, docs yang ditugaskan eksplisit, `.aetheria/*` | `core/aetheria-rig/*`, `core/aetheria-engine/src/{desktop,tool,mcp}/*`, `Cargo.toml`, dokumen milik Agent A |

Aturan kontrak lintas-crate:
1. **`Cargo.toml` beku** selama sesi paralel kecuali disepakati untuk dikerjakan oleh 1 agent sebelum branching.
2. Jika Agent UI membutuhkan field baru di schema Rust (`schema.rs` / HTTP DTO), selesaikan atau kunci kontrak JSON-nya terlebih dulu sebelum paralel penuh, atau serahkan file tersebut mutlak ke satu pemilik saja.
3. Simpan daftar pembagian batch (mis. referensi fase di [`docs/architecture/chickxel-extension/README.md`](../architecture/chickxel-extension/README.md)) di instruksi awal masing-masing agent.

---

## 3. Isolasi Cache Cargo & Port Server E2E Live

1. **Hindari lock `target/.cargo-lock`:**
   - **Jika kedua agent menjalankan `cargo` bersamaan:** jangan paksa memakai `CARGO_TARGET_DIR` yang sama — biarkan worktree kedua memakai folder `target\` lokalnya sendiri (atau path terpisah seperti `E:\JS\target-agent2`) agar tidak saling menunggu lock file.
   - **Jika hanya 1 agent yang aktif mengedit Rust** (misal Agent B hanya mengedit `apps/src/` + `vitest`), Agent B tidak perlu menjalankan `cargo test --workspace`; biarkan verifikasi workspace penuh dijalankan 1× setelah merge.
2. **Jangan tabrak port E2E live (`4196` / `5173`):**
   - `scripts/test-*-e2e.mjs` dan Playwright E2E secara default mengakses port dev engine/Vite yang sama. Jangan jalankan tes E2E live secara bersamaan di kedua worktree kecuali memakai port/env terpisah; lakukan bergantian atau setelah integrasi.

---

## 4. Alur Integrasi & Gate Final

1. Masing-masing agent menguji area miliknya secara terarah (`cargo test -p <crate>` atau `npx vitest run <file>`) lalu commit per batch terfokus di branch masing-masing.
2. Merge ke `main` satu per satu (`git merge --no-ff <branch>` atau fast-forward bersih).
3. Jalankan preflight & gate final **cukup 1× di `main`** pada tree beku:
   - `cargo check --workspace --tests`
   - `npm run test:fast` (plus spec Playwright / visual regression yang relevan).
