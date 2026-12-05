# Laporan Audit Adopsi Forma + Peta Migrasi Kode Asli

**Tanggal:** 5 Desember 2026  
**Repo target:** `E:\JS\Aetheria`  
**Repo sumber:** `https://github.com/wrong-nebula/forma.git`  
**Commit sumber yang diaudit:** `5cecae8` (`Merge pull request #165 from wrong-nebula/chore/rust-safety-and-workspace-lints`)  
**Snapshot yang di-vendor Aetheria:** `91b530c` (v0.4.5) + modifikasi lokal  
**Sifat pekerjaan:** audit + rencana lebur *single-path* + batch implementasi source-level yang aman. Kode runtime yang sudah diubah pada batch ini: `core/forma-wasm/src/lib.rs` (hardening FFI), `scripts/copy-wasm.mjs` (baru), `package.json` (`build:wasm`). Perubahan destruktif (hapus modul) **belum** dilakukan dan menunggu keputusan pada §3.

> **Kesimpulan singkat:** Aetheria **belum** mengadopsi semua bagian Forma kecuali UI. Inti geometri/DSL/DFM/WASM sudah diadopsi, tetapi lapisan transport (`forma-cli`, `forma-mcp`, `forma-server`), binary `forma-print`, entrypoint npm/edge, artifact WASM, dan aset dev/QA belum.

> **Keputusan arah (5 Desember 2026):** Forma **dilebur sebagai source code** ke dalam Aetheria, bukan dijadikan aplikasi/crate/binary terpisah. Tidak ada `forma` CLI, `forma-mcp`, `forma-server`, atau paket npm `forma-3d` di dalam repo. Semua logika dari crate upstream dipindahkan ke modul internal `aetheria-engine`/`aetheria-rig`; artifact WASM dibangun dari source `core/forma-wasm`. Bagian 5–8 di bawah tetap berguna sebagai referensi kode asli, tetapi target akhirnya adalah modul internal Aetheria, bukan crate/binary baru.

---

## 0. Arsitektur final: satu jalur Aetheria

Prinsip:

1. **Satu aplikasi, satu surface agent.** Agent hanya melihat `aetheria-engine` (`--mcp`, `/mcp`, router axum, tool `rig_studio`/`mesh_process`). Tidak ada server/MCP Forma kedua.
2. **Source, bukan binary.** Yang masuk repo adalah `.rs`/`.mjs` Forma yang bisa dimodifikasi. `forma.wasm` adalah artifact build dari `core/forma-wasm`, bukan file upstream yang di-commit.
3. **Logika transport dipindah, bukan binernya.** Isi `forma-cli`/`forma-mcp`/`forma-server` adalah pembungkus tipis di atas `forma-lang`. Logikanya sudah diekstrak ke `core/forma-lang/src/workflow.rs` (pure, WASM32-safe) dan tinggal dipetakan ke tool Aetheria.

### 0.1 Status source per crate

| Crate upstream | Source di Aetheria | Status | Catatan |
|---|---|---|---|
| `forma-core` | `core/forma-core/` | ✅ Ada & bisa dimodifikasi | + `verify.rs` (tambahan Aetheria) |
| `forma-lang` | `core/forma-lang/` | ✅ Ada & bisa dimodifikasi | + `workflow.rs` (logika cli/mcp/server) |
| `forma-print` (library) | `core/forma-print/` | ✅ Ada | binary `main.rs`/`mcp.rs` = transport, tidak disalin |
| `forma-wasm` | `core/forma-wasm/` | ✅ Ada | artifact dibangun via `npm run build:wasm` |
| `forma-cli` | — | ⚠️ Logika di `workflow.rs`, binari tidak disalin | transport terminal |
| `forma-mcp` | — | ⚠️ Logika di `workflow.rs`, wire di `rig_studio` | transport stdio MCP |
| `forma-server` | — | ⚠️ Logika di `workflow.rs`, server = `aetheria-engine` | transport HTTP |

### 0.2 Peta lebur logika transport ke jalur Aetheria

| Logika upstream | Fungsi sumber (sudah ada) | Permukaan Aetheria | Status |
|---|---|---|---|
| `eval` + `out[]` + auto-critique | `forma_lang::workflow::eval_with_critique` | `rig_studio` action `forma_pipe` | ✅ |
| `inspect` (`topic`/`lint`/`part`) | `forma_lang::workflow::inspect_route` | `rig_studio` action `forma_inspect` | ✅ (part/invariants); `lint`/`topic` perlu ditambah |
| `tx` checkpoint/rollback/undo/reset | `forma_lang::workflow::tx_dispatch` | `FormaSceneSession::tx` | ⏳ belum diekspos lintas-call |
| `export` (multi-target, batch `paths`) | `forma_lang::workflow::export_target_bytes` | `rig_studio` action `forma_export` | ✅ single-target; batch `.blend` belum |
| `process` (stateless) | `forma_lang::workflow::process_mesh_bytes` | `mesh_process` / `rig_studio.forma_export` | ✅ |
| `print_check`/`print_prep`/`print_export`/`print_profiles` | `forma_print::{dfm,orient,profiles,export_3mf}` | `rig_studio` action `forma_dfm` | ✅ DFM; orient/profiles/3mf belum |
| `/health`,`/spec`,`/v1/eval`,`/v1/process` | `workflow::*` | router `aetheria-engine` | ✅ ekuivalen internal |

### 0.3 Kode lama: hapus atau pertahankan

| Modul | Keputusan | Alasan |
|---|---|---|
| `core/aetheria-rig/src/parametric/geometry_core.rs` | **Sudah dihapus** (`c224892`) | digantikan penuh oleh `forma-core` |
| loop manual `build_machine` di `domains.rs` | **Sudah dihapus** | diganti `forma_core::primitives::make_gear` |
| loop manual bounds/NaN di `qa_loop.rs`/`artist_3d.rs` | **Sudah dihapus** | diganti `MeshInvariants`/`MeshFeatures` |
| `core/aetheria-rig/src/mesh_modifiers.rs` | **Pertahankan** | subsurf/solidify versi Aetheria menjaga UV open-shell kartu karakter; dipakai `part_mesh`, `part_spec`, `rig_studio`, `mesh_process`, baseline golden. Menghapus = regresi karakter. |
| `core/aetheria-rig/src/mesh.rs` (`Vertex`/`MeshData` + primitif) | **Pertahankan tipe**, primitif boleh dimigrasi bertahap | `MeshData`/`Vertex` adalah tipe buffer `wgpu`; primitif Forma menghasilkan `PolyMesh` yang dikonversi di boundary |
| framing "UI/INFRA" untuk `forma-cli/mcp/server` di `docs/audit/FULL-FORMA-ADOPTION-REPORT.md` | **Perbaiki dokumentasi** | itu lapisan agent, bukan UI |

> **Catatan:** Tidak ada modul lama lain yang terbukti *dead* dan aman dihapus tanpa uji paritas. Penghapusan `mesh_modifiers.rs`/`mesh.rs` akan memutus rendering karakter, jadi **tidak** dihapus pada batch ini.

---

## 1. Sumber kode asli yang dipakai

Salinan upstream sudah tersedia di dalam repo (di-ignore oleh git):

```text
E:\JS\Aetheria\.cache\forma-upstream\
```

Verifikasi:

```powershell
git -C .cache/forma-upstream rev-parse HEAD
# 5cecae80d791c63d0e9524996b51a3183d6f472c
```

Jika `.cache/forma-upstream` tidak ada:

```powershell
git clone https://github.com/wrong-nebula/forma.git .cache/forma-upstream
git -C .cache/forma-upstream checkout 5cecae8
```

Dengan begitu, semua path `crates/...`, `lib/...`, `bin/...`, `wasm/...` di laporan ini bisa langsung dipakai sebagai sumber `Copy-Item`.

---

## 2. Bukti audit

| Pemeriksaan | Hasil |
|---|---|
| Workspace Aetheria | Hanya `core/forma-core`, `core/forma-lang`, `core/forma-print`, `core/forma-wasm`; tidak ada `forma-cli`/`forma-mcp`/`forma-server` |
| Upstream crate | 7 crate: `forma-core`, `forma-lang`, `forma-cli`, `forma-mcp`, `forma-server`, `forma-wasm`, `forma-print` |
| Diff crate inti vs `91b530c` | `forma-core`: `boolean.rs`, `export.rs`, `lib.rs`, `spatial.rs` + `verify.rs`; `forma-lang`: `lib.rs` + `workflow.rs`; `forma-print`: `lib.rs` (tanpa `main.rs`/`mcp.rs`); `forma-wasm`: `lib.rs` |
| Diff vs HEAD `5cecae8` | 4 commit setelah `91b530c`: lint workspace, hardening FFI WASM, perbaikan lint Linux/Rust 1.100, perbaikan lint `dfm.rs` |
| Artifact WASM | `apps/public/wasm/forma.wasm` **tidak ada**; `target/wasm32-unknown-unknown` tidak berisi `.wasm` |
| Build WASM | `npm run build:wasm` hanya menghasilkan `forma_wasm.wasm` di `target/...`; tidak ada langkah copy ke `apps/public/wasm/` |
| Gitignore | `.gitignore:114:public/` membuat `apps/public/wasm/forma.wasm` tidak bisa ikut ter-commit |
| Tool engine | `rig_studio` hanya mengekspos `forma_pipe`, `forma_inspect`, `forma_export`, `forma_dfm` |
| Library JS | `apps/src/lib/forma/edge.mjs` sudah punya `eval`, `inspect`, `lint`, `tx`, `syncStatus`, export, `verifyQuality`, `verifyAgainstRef` |
| `forma-print` library | Sudah ada; `main.rs`, `mcp.rs`, `tests/cli_and_mcp.rs` tidak ada |
| Grammar | `grammar/forma_pipe.gbnf` identik dengan upstream (hash sama) |
| Referensi docs | `SKILL.md`, `AGENTS.md`, `architecture.md` identik dengan upstream |

---

## 3. Matriks adopsi

| Bagian upstream | Status | Bukti / catatan |
|---|---|---|
| `crates/forma-core` | ✅ Diadopsi | `core/forma-core/`; ada modifikasi lokal dan `verify.rs` |
| `crates/forma-lang` | ✅ Diadopsi | `core/forma-lang/`; ada `workflow.rs` dan test canonical/CEGAR |
| `crates/forma-print` (library) | ⚠️ Sebagian | Library ada; binary + MCP tidak |
| `crates/forma-wasm` | ⚠️ Sebagian | Crate ada; hardening FFI `f798219` belum; artifact belum ada |
| `crates/forma-cli` | ❌ Tidak | Tidak ada binary `forma` |
| `crates/forma-mcp` | ❌ Tidak | Tidak ada MCP tool `eval`/`inspect`/`tx`/`export` khas Forma |
| `crates/forma-server` | ❌ Tidak | Tidak ada `/health`, `/spec`, `/v1/eval`, `/v1/process` |
| `lib/edge.mjs` | ✅ Diadopsi | `apps/src/lib/forma/edge.mjs` + verify tambahan |
| `lib/index.mjs` | ❌ Tidak | Entrypoint Node/Bun/Deno tidak ada |
| `lib/workerd.mjs` | ❌ Tidak | Entrypoint Cloudflare Workers tidak ada |
| `lib/wasm.d.ts` | ✅ Diadopsi | `apps/src/lib/forma/wasm.d.ts` |
| `bin/forma.mjs` | ❌ Tidak | CLI WASM Node tidak ada |
| `bin/forma-mcp.mjs` | ❌ Tidak | MCP WASM Node tidak ada |
| `bin/blend-bridge.mjs` | ❌ Tidak | Bridge Blender tidak ada |
| `wasm/forma.wasm` | ❌ Tidak | Artifact tidak ada dan tidak reproducible dari checkout ini |
| `tests/e2e/*` | ❌ Tidak | Tidak diadopsi |
| `tests/npm_smoke.mjs` | ❌ Tidak | Tidak diadopsi |
| `bench/*`, `research/*`, `notebooks/*` | ❌ Tidak | Aset Python/benchmark tidak ada; sebagian algoritma sudah diport ke Rust |
| `sandbox/forma.py` | ❌ Tidak | Helper Python tidak ada |
| `scripts/check_local_paths.py` | ❌ Tidak | Tidak ada |
| Root packaging (`package.json`, `Dockerfile`, `llms.txt`, dll.) | ❌ Tidak | Aetheria punya packaging sendiri |
| `docs/showcase.html`, `assets/*` | ⛔ UI | Boleh dikecualikan |

---

## 4. Peta migrasi kode asli

Semua path sumber di bawah ini relatif terhadap `.cache/forma-upstream` (commit `5cecae8`).

| Sumber upstream | Baris | Target Aetheria | Metode |
|---|---:|---|---|
| `crates/forma-cli/src/main.rs` | 523 | `core/forma-cli/src/main.rs` | Copy utuh |
| `crates/forma-cli/tests/cli_exit_codes.rs` | 59 | `core/forma-cli/tests/cli_exit_codes.rs` | Copy utuh |
| `crates/forma-cli/tests/cli_fs_guard.rs` | 68 | `core/forma-cli/tests/cli_fs_guard.rs` | Copy utuh |
| `crates/forma-cli/tests/scene_materials_cli.rs` | 273 | `core/forma-cli/tests/scene_materials_cli.rs` | Copy utuh |
| `crates/forma-mcp/src/main.rs` | 1319 | `core/forma-mcp/src/main.rs` | Copy utuh |
| `crates/forma-server/src/main.rs` | 757 | `core/forma-server/src/main.rs` | Copy utuh |
| `crates/forma-print/src/main.rs` | 718 | `core/forma-print/src/main.rs` | Copy utuh |
| `crates/forma-print/src/mcp.rs` | 577 | `core/forma-print/src/mcp.rs` | Copy utuh |
| `crates/forma-print/tests/cli_and_mcp.rs` | 1347 | `core/forma-print/tests/cli_and_mcp.rs` | Copy utuh |
| `lib/index.mjs` | 40 | `apps/src/lib/forma/index.mjs` | Copy + adaptasi path WASM |
| `lib/workerd.mjs` | 25 | `apps/src/lib/forma/workerd.mjs` | Copy + adaptasi path WASM |
| `bin/forma.mjs` | 278 | `bin/forma.mjs` | Copy + ubah 1 baris import |
| `bin/forma-mcp.mjs` | 460 | `bin/forma-mcp.mjs` | Copy + ubah 1 baris import |
| `bin/blend-bridge.mjs` | 66 | `bin/blend-bridge.mjs` | Copy utuh |
| `wasm/forma.wasm` | — | `apps/public/wasm/forma.wasm` | **Jangan copy**; rebuild dari `core/forma-wasm` |
| `tests/e2e/*` | 6192 | `tests/forma-e2e/` | Opsional; butuh binary `forma` |
| `tests/npm_smoke.mjs` | 409 | `scripts/forma-npm-smoke.mjs` | Opsional |
| `sandbox/forma.py` | 234 | `scripts/forma/forma.py` | Opsional |
| `bench/*` | 48 file | `bench/forma/` | Opsional / riset |
| `research/*` | 15 file | `research/forma/` | Opsional / riset |

---

## 5. Kode asli siap copy-paste

> **Catatan untuk arah single-path:** Gunakan isi file di bawah sebagai **sumber logika**, bukan untuk membuat crate/aplikasi terpisah. Target akhir: modul internal `core/aetheria-engine/src/forma/` (dan `aetheria-rig` untuk bridge), lalu hapus jalur lama setelah parity test.

### 5.1 `apps/src/lib/forma/index.mjs` (adaptasi dari `lib/index.mjs`)

```js
/**
 * forma-3d — Zero-dependency universal WebAssembly API for Forma
 * (Node.js, Bun, Deno, Cloudflare Workers, Vercel/Netlify Edge, Fastly, and browsers).
 *
 * Contains zero top-level Node.js built-in imports so it can also be loaded in
 * edge/browser runtimes by passing a WebAssembly.Module, Response, Uint8Array, or URL.
 */

import { _setDefaultFileLoader } from "./edge.mjs";

export {
  FormaEngine,
  FormaSession,
  loadForma,
  evalPipe,
  exportMesh,
  renderPng,
  drawSvg,
  getSpec,
  getSpecTopic,
} from "./edge.mjs";

async function readLocalWasm(source) {
  const target = source ?? new URL("../../../public/wasm/forma.wasm", import.meta.url);
  if (typeof Bun !== "undefined" && typeof Bun.file === "function") {
    return new Uint8Array(await Bun.file(target).arrayBuffer());
  }
  if (typeof Deno !== "undefined" && typeof Deno.readFile === "function") {
    return Deno.readFile(target);
  }
  if (typeof process !== "undefined" && process.versions?.node) {
    // Dynamic specifier avoids static bundler resolution errors on edge/browser targets.
    const fsModule = "node:" + "fs/promises";
    const { readFile } = await import(fsModule);
    return readFile(target);
  }
  return null;
}

_setDefaultFileLoader(readLocalWasm);
```

Perubahan dari upstream: hanya path default WASM, dari `../wasm/forma.wasm` menjadi `../../../public/wasm/forma.wasm`.

### 5.2 `apps/src/lib/forma/workerd.mjs` (adaptasi dari `lib/workerd.mjs`)

```js
/**
 * forma-3d/workerd — Zero-boilerplate Cloudflare Workers entrypoint.
 *
 * Selected automatically via the `workerd` export condition in package.json.
 * Statically imports the bundled `.wasm` (matching Wrangler's default `.wasm`
 * CompiledWasm bundling rule) so `evalPipe`, `exportMesh`, `renderPng`,
 * `drawSvg`, `getSpec`, and `loadForma()` work with zero setup.
 */

import formaWasm from "../../../public/wasm/forma.wasm";
import { _setDefaultWasmModule } from "./edge.mjs";

_setDefaultWasmModule(formaWasm);

export {
  FormaEngine,
  FormaSession,
  loadForma,
  evalPipe,
  exportMesh,
  renderPng,
  drawSvg,
  getSpec,
  getSpecTopic,
} from "./edge.mjs";
```

### 5.3 `bin/blend-bridge.mjs` (copy utuh)

Ambil langsung dari upstream:

```powershell
New-Item -ItemType Directory -Force bin | Out-Null
Copy-Item .cache/forma-upstream/bin/blend-bridge.mjs bin/blend-bridge.mjs
```

Isi aslinya (66 baris) ada di `.cache/forma-upstream/bin/blend-bridge.mjs`. Tidak perlu diubah.

### 5.4 `bin/forma.mjs` dan `bin/forma-mcp.mjs`

Copy utuh, lalu ubah **satu baris import** di masing-masing file:

```powershell
Copy-Item .cache/forma-upstream/bin/forma.mjs bin/forma.mjs
Copy-Item .cache/forma-upstream/bin/forma-mcp.mjs bin/forma-mcp.mjs
```

Di `bin/forma.mjs` dan `bin/forma-mcp.mjs`, ubah:

```js
import { loadForma } from "../lib/index.mjs";
```

menjadi:

```js
import { loadForma } from "../apps/src/lib/forma/index.mjs";
```

`bin/blend-bridge.mjs` tetap di `bin/` dan dipanggil dengan `./blend-bridge.mjs`, jadi tidak perlu diubah.

### 5.5 Crate Rust

Copy sumber utuh:

```powershell
# forma-cli
New-Item -ItemType Directory -Force core/forma-cli/src, core/forma-cli/tests | Out-Null
Copy-Item .cache/forma-upstream/crates/forma-cli/src/main.rs core/forma-cli/src/main.rs
Copy-Item .cache/forma-upstream/crates/forma-cli/tests/cli_exit_codes.rs core/forma-cli/tests/cli_exit_codes.rs
Copy-Item .cache/forma-upstream/crates/forma-cli/tests/cli_fs_guard.rs core/forma-cli/tests/cli_fs_guard.rs
Copy-Item .cache/forma-upstream/crates/forma-cli/tests/scene_materials_cli.rs core/forma-cli/tests/scene_materials_cli.rs

# forma-mcp
New-Item -ItemType Directory -Force core/forma-mcp/src | Out-Null
Copy-Item .cache/forma-upstream/crates/forma-mcp/src/main.rs core/forma-mcp/src/main.rs

# forma-server
New-Item -ItemType Directory -Force core/forma-server/src | Out-Null
Copy-Item .cache/forma-upstream/crates/forma-server/src/main.rs core/forma-server/src/main.rs

# forma-print binary + MCP
Copy-Item .cache/forma-upstream/crates/forma-print/src/main.rs core/forma-print/src/main.rs
Copy-Item .cache/forma-upstream/crates/forma-print/src/mcp.rs core/forma-print/src/mcp.rs
New-Item -ItemType Directory -Force core/forma-print/tests | Out-Null
Copy-Item .cache/forma-upstream/crates/forma-print/tests/cli_and_mcp.rs core/forma-print/tests/cli_and_mcp.rs
```

**Jangan copy `Cargo.toml` mentah dari upstream**, karena memakai `rust-version.workspace = true` dan `[lints] workspace = true` yang tidak ada di root Aetheria. Gunakan isi yang sudah disesuaikan di bagian 6.

---

## 6. `Cargo.toml` target yang sudah disesuaikan

### 6.1 `core/forma-cli/Cargo.toml`

```toml
[package]
name = "forma-cli"
version.workspace = true
edition.workspace = true
license.workspace = true

[[bin]]
name = "forma"
path = "src/main.rs"

[dependencies]
forma-core = { path = "../forma-core" }
forma-lang = { path = "../forma-lang" }
serde_json = "1.0"
```

### 6.2 `core/forma-mcp/Cargo.toml`

```toml
[package]
name = "forma-mcp"
version.workspace = true
edition.workspace = true
license.workspace = true

[[bin]]
name = "forma-mcp"
path = "src/main.rs"

[dependencies]
forma-core = { path = "../forma-core" }
forma-lang = { path = "../forma-lang" }
serde_json = "1.0"
```

### 6.3 `core/forma-server/Cargo.toml`

```toml
[package]
name = "forma-server"
version.workspace = true
edition.workspace = true
license.workspace = true
description = "Zero-dependency headless multi-threaded HTTP microservice for Forma 3D synthesis & runtime asset processing"

[[bin]]
name = "forma-server"
path = "src/main.rs"

[dependencies]
forma-core = { path = "../forma-core" }
forma-lang = { path = "../forma-lang" }
serde_json = "1"
```

### 6.4 Tambahan di `core/forma-print/Cargo.toml`

Tambahkan sebelum `[dependencies]`:

```toml
[[bin]]
name = "forma-print"
path = "src/main.rs"
```

### 6.5 Tambahan member di root `Cargo.toml`

```toml
members = [
  "core/aetheria-motion",
  "core/aetheria-engine",
  "core/aetheria-rig",
  "core/forma-core",
  "core/forma-lang",
  "core/forma-cli",
  "core/forma-mcp",
  "core/forma-server",
  "core/forma-print",
  "core/forma-wasm",
  "src-tauri",
]
```

---

## 7. Patch wajib setelah copy

### 7.1 `core/forma-print/src/lib.rs`

Tambahkan module `mcp` dengan cfg agar build WASM tidak terpengaruh:

```diff
 pub mod bvh;
 pub mod dfm;
 pub mod export_3mf;
 pub mod heatmap;
+#[cfg(not(target_arch = "wasm32"))]
+pub mod mcp;
 pub mod orient;
 pub mod profiles;
 pub mod units;
```

### 7.2 Build WASM + copy artifact

Saat ini `npm run build:wasm` hanya menghasilkan `target/wasm32-unknown-unknown/wasm-release/forma_wasm.wasm`, sedangkan browser meminta `/wasm/forma.wasm`.

Buat `scripts/copy-wasm.mjs`:

```js
import { mkdirSync, copyFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const src = resolve(root, "target/wasm32-unknown-unknown/wasm-release/forma_wasm.wasm");
const outDir = resolve(root, "apps/public/wasm");
const out = resolve(outDir, "forma.wasm");

mkdirSync(outDir, { recursive: true });
copyFileSync(src, out);
console.log(`[wasm] copied ${src} -> ${out}`);
```

Ubah `package.json`:

```diff
- "build:wasm": "cargo build -p forma-wasm --target wasm32-unknown-unknown --profile wasm-release",
+ "build:wasm": "cargo build -p forma-wasm --target wasm32-unknown-unknown --profile wasm-release && node scripts/copy-wasm.mjs",
```

**Jangan copy `.cache/forma-upstream/wasm/forma.wasm`**, karena binary upstream tidak berisi FFI tambahan Aetheria (`forma_session_verify_quality`, `forma_session_verify_against`). Rebuild dari `core/forma-wasm` agar `edge.mjs` versi Aetheria tetap kompatibel.

### 7.3 `.gitignore`

`.gitignore` baris 114 berisi `public/`, sehingga `apps/public/wasm/forma.wasm` tidak bisa di-commit. Konfirmasi:

```powershell
git check-ignore -v apps/public/wasm/forma.wasm
# .gitignore:114:public/   apps/public/wasm/forma.wasm
```

Pilih salah satu:

**Opsi A (disarankan): artifact tidak di-commit, dihasilkan saat build.** Biarkan `public/` apa adanya, tetapi pastikan `build:wasm` selalu menyalin artifact. Tambahkan juga `predev`/`prebuild` bila perlu.

**Opsi B: artifact di-commit.** Karena git tidak bisa me-re-include file di dalam direktori yang di-ignore tanpa membuka induknya, cara paling sederhana adalah force-add sekali:

```powershell
git add -f apps/public/wasm/forma.wasm
```

Alternatif berbasis aturan (harus membuka induknya lebih dulu):

```gitignore
!apps/public/
apps/public/*
!apps/public/wasm/
!apps/public/wasm/forma.wasm
```

---

## 8. Script migrasi otomatis (belum dijalankan)

> **Tidak dipakai pada arah single-path.** Script ini menyalin upstream menjadi crate terpisah; simpan hanya sebagai referensi historis.

Simpan sebagai `scripts/migrate-forma-upstream.ps1`, lalu jalankan **setelah membaca laporan ini**. Script ini tidak menimpa file yang sudah ada.

```powershell
$ErrorActionPreference = "Stop"
$Root = "E:\JS\Aetheria"
$Src  = Join-Path $Root ".cache\forma-upstream"

if (-not (Test-Path (Join-Path $Src ".git"))) {
  Write-Host "Clone upstream..."
  git clone https://github.com/wrong-nebula/forma.git $Src
  git -C $Src checkout 5cecae8
}

$head = git -C $Src rev-parse HEAD
if (-not $head.StartsWith("5cecae8")) {
  throw "Upstream HEAD tidak sesuai: $head (harus 5cecae8)"
}

function Copy-IfMissing([string]$From, [string]$To) {
  if (Test-Path $To) {
    Write-Warning "skip (sudah ada): $To"
    return
  }
  New-Item -ItemType Directory -Force (Split-Path $To) | Out-Null
  Copy-Item $From $To
  Write-Host "copied: $To"
}

# --- Rust: forma-cli ---
Copy-IfMissing "$Src\crates\forma-cli\src\main.rs" "$Root\core\forma-cli\src\main.rs"
Copy-IfMissing "$Src\crates\forma-cli\tests\cli_exit_codes.rs" "$Root\core\forma-cli\tests\cli_exit_codes.rs"
Copy-IfMissing "$Src\crates\forma-cli\tests\cli_fs_guard.rs" "$Root\core\forma-cli\tests\cli_fs_guard.rs"
Copy-IfMissing "$Src\crates\forma-cli\tests\scene_materials_cli.rs" "$Root\core\forma-cli\tests\scene_materials_cli.rs"

# --- Rust: forma-mcp ---
Copy-IfMissing "$Src\crates\forma-mcp\src\main.rs" "$Root\core\forma-mcp\src\main.rs"

# --- Rust: forma-server ---
Copy-IfMissing "$Src\crates\forma-server\src\main.rs" "$Root\core\forma-server\src\main.rs"

# --- Rust: forma-print binary + MCP ---
Copy-IfMissing "$Src\crates\forma-print\src\main.rs" "$Root\core\forma-print\src\main.rs"
Copy-IfMissing "$Src\crates\forma-print\src\mcp.rs" "$Root\core\forma-print\src\mcp.rs"
Copy-IfMissing "$Src\crates\forma-print\tests\cli_and_mcp.rs" "$Root\core\forma-print\tests\cli_and_mcp.rs"

# --- JS bins ---
Copy-IfMissing "$Src\bin\blend-bridge.mjs" "$Root\bin\blend-bridge.mjs"
Copy-IfMissing "$Src\bin\forma.mjs" "$Root\bin\forma.mjs"
Copy-IfMissing "$Src\bin\forma-mcp.mjs" "$Root\bin\forma-mcp.mjs"

Write-Host "Selesai. Lanjutkan dengan patch Cargo.toml, lib.rs, dan build:wasm dari laporan."
```

Setelah script berjalan, lakukan manual:

1. Buat `Cargo.toml` untuk `core/forma-cli`, `core/forma-mcp`, `core/forma-server` sesuai bagian 6.
2. Tambahkan `[[bin]]` di `core/forma-print/Cargo.toml`.
3. Tambahkan member di root `Cargo.toml`.
4. Tambahkan `#[cfg(not(target_arch = "wasm32"))] pub mod mcp;` di `core/forma-print/src/lib.rs`.
5. Ubah import `../lib/index.mjs` → `../apps/src/lib/forma/index.mjs` di `bin/forma.mjs` dan `bin/forma-mcp.mjs`.
6. Buat `apps/src/lib/forma/index.mjs` dan `workerd.mjs` dari bagian 5.
7. Buat `scripts/copy-wasm.mjs` dan ubah `build:wasm`.

---

## 9. Catatan kompatibilitas

| Hal | Status | Tindakan |
|---|---|---|
| `rust-version.workspace` | Root Aetheria belum punya `rust-version` | Jangan copy Cargo.toml upstream; gunakan bagian 6 |
| `[lints] workspace = true` | Root Aetheria belum punya `[workspace.lints]` | Hapus dari Cargo.toml crate baru |
| `forma-core::spatial::section_z` | Masih publik di Aetheria (wrapper) | Aman untuk CLI/MCP/server |
| `section_z_with_closure` | `pub(crate)` lokal | Tidak dipakai crate upstream |
| `forma-print` cfg WASM | Aetheria menambahkan cfg pada helper FS | Gate `pub mod mcp;` dengan `#[cfg(not(target_arch = "wasm32"))]` |
| `forma-core::verify` | Modul lokal tambahan | Tidak konflik dengan upstream |
| `forma-lang::workflow` | Modul lokal tambahan | Tidak konflik dengan upstream |
| `forma-wasm` FFI | Belum ada guard `null`/`isize::MAX` | Backport dari commit `f798219` |
| Isolasi path | `forma-cli` punya `--no-fs`/`--allow-import-dir`; MCP bisa `load()` file | Wajib dibatasi `contains_path`/`resolve_isolated_path` bila diekspos ke Aetheria |
| `.blend` export | Core mendukung, engine tool belum | Tambahkan `blend` ke `outputFormat` atau mapping MCP |

---

## 10. Verifikasi setelah migrasi

Jalankan berurutan, **jangan paralel** (hindari `target/.cargo-lock`):

```powershell
cargo check --workspace --tests
cargo test -p forma-cli -p forma-mcp -p forma-server -p forma-print
cargo build -p forma-wasm --target wasm32-unknown-unknown --profile wasm-release
node scripts/copy-wasm.mjs

node bin/forma.mjs --help
node bin/forma.mjs eval "cube = box(1, 1, 1)" --json
node bin/forma-mcp.mjs
```

Smoke test MCP (kirim satu request JSON-RPC):

```powershell
'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' | node bin/forma-mcp.mjs
```

Terakhir, jalankan gate Aetheria:

```powershell
npm run test:fast -- --allow-dirty
```

---

## 11. Rekomendasi urutan

1. **P0 — reproducibility:** `scripts/copy-wasm.mjs`, ubah `build:wasm`, pastikan `apps/public/wasm/forma.wasm` terbentuk. Tanpa ini, `edge.mjs`/Worker tidak berjalan di fresh checkout.
2. **P0 — keamanan:** backport hardening FFI dari `f798219` ke `core/forma-wasm/src/lib.rs` (`null` + `isize::MAX` guard).
3. **P1 — paritas tool:** tambahkan action `tx`, `lint`/`sync`, batch export, `.blend`, orient/heatmap/profiles ke `rig_studio`.
4. **P1 — crate transport:** pindahkan `forma-cli`, `forma-mcp`, `forma-server`, binary `forma-print`.
5. **P2 — distribusi:** `lib/index.mjs`, `lib/workerd.mjs`, `bin/*`.
6. **P3 — QA:** `tests/e2e`, `tests/npm_smoke.mjs`, `bench/research/sandbox`.

---

## 12. Laporan penutup

```text
Status: Selesai
Berubah: menambahkan dokumen audit + peta migrasi di root; tidak mengubah kode runtime.
Diverifikasi: git -C .cache/forma-upstream rev-parse HEAD -> 5cecae8; inventaris 7 crate upstream vs 4 crate Aetheria; diff per-file crate inti; Test-Path apps/public/wasm/forma.wasm -> False; git check-ignore -> .gitignore:114:public/; grep rig_studio -> 4 action Forma.
E2E: tidak berlaku — audit read-only, tidak ada perubahan runtime.
Tidak diverifikasi: compile crate hasil migrasi belum dijalankan karena laporan ini tidak memindahkan kode; build WASM penuh tidak dijalankan.
Temuan di luar scope: .gitignore memiliki perubahan pre-existing `.cache/`; tidak diubah.
```

---

## 13. Status Pasca-Penyelesaian Single-Path Forma

Pembaruan lanjutan di atas baseline `bb4e44c` menutup seluruh celah sinkronisasi dan duplikasi yang tersisa:

1. **Single-Path IR -> Forma (Native + Browser WASM Parity):** `core/aetheria-engine/src/studio/construction_ir.rs` mengeksekusi 100% komponen lewat `FormaSceneSession` + cache `PolyMesh` berkapasitas terbatas (tanpa `to_artist_plan()` ataupun percabangan `match comp_id`). `apps/src/lib/forma/forma.worker.ts` mengekspor handler worker untuk `eval`, `export`, dan `verifyQuality`, dibuild via `npm run build:wasm` (`apps/public/wasm/forma.wasm`), dan diuji parity nyata terhadap native Rust di Chromium (`e2e/forma-wasm-worker.spec.ts`).
2. **Pembersihan Duplikasi & Jalur Sidecar Bypass:** Duplikat manual Loop subdiv (`subdivide_mesh_loop`) & solidify (`solidify_mesh`) di `core/aetheria-rig/src/mesh_modifiers.rs` dihapus dan didelegasikan ke `forma_subsurf_catmull_clark` & `forma_solidify_mesh`; `forma_bridge::mesh_data_to_poly_mesh` mempertahankan UV per-sudut; `execute_artist_plan_with_mesh` / `repair_artist_component_with_mesh` di `artist_3d.rs` dihapus; serta bypass sidecar HTTP GLB pada `tool/image_to_3d.rs` dan `AssetOperationKind::ImageTo3dSidecar` di `studio/asset_ops.rs` telah dihapus (`SIDECAR_REMOVED`).
3. **Export Karakter `.glb` Rigged/Skinned/Animated + Verifikasi Re-Import:** `core/aetheria-rig/src/rigged_glb.rs` mengekspor `.glb` glTF 2.0 lengkap (`JOINTS_0`, `WEIGHTS_0`, `skins`, `inverseBindMatrices`, 22 node tulang `WorldSkeleton`, material PBR per-part, ekstensi humanoid VRM, dan clip animasi `idle_motion`), lalu memverifikasinya dengan re-import nyata lewat `LoadedGltfModel::load_from_bytes` pada `image_to_3d_workflow.rs` & `unify_image_to_3d_integration.rs`.
4. **Hook Visual Multimodal & Data-Driven IR:** `visual_understanding.rs` mendukung `GeometryVisibility::Unknown`, `multi_view_consistency`, `pose_orientation`, serta hook opsional `semanticAnnotation` (`apply_vision_semantic_annotation`) sambil mempertahankan fallback jujur `heuristic_raster_oklab`.
