# Apa yang Belum Selesai & Cara Menyelesaikannya

> **Tanggal:** 2026-12-04  
> **Baseline:** Commit `ff3a0fa` (audit 4 Desember 2026)  
> **Status keseluruhan:** **SELESAI SEBAGIAN** — *bukan 100%*

---

## 🎯 Ringkasan Eksekutif

| Kategori | Jumlah | Status |
|----------|--------|--------|
| Backend teruji & nyata | 12 workstream | ✅ Selesai |
| Defect terkonfirmasi (D1–D10) | 10 | ❌ Belum diperbaiki |
| Workstream butuh owner | 3 (D, E, F) | 🔴 BLOCKED |
| Gate penuh `DEFINITION-OF-DONE.md` | 4 gate | ❌ GAGAL |
| Frontend Final Project (Workstream B) | 1 | ❌ Belum dimulai |

**Total effort untuk 100%:** ~2–3 minggu (termasuk menunggu owner untuk D/E/F)

---

## ❌ 10 Defect Terkonfirmasi (Harus Diperbaiki)

| ID | Masalah | File:Line | Solusi Teknis | Estimasi |
|----|---------|-----------|---------------|----------|
| **D1** | Feature selector pakai **substring** (`contains`) bukan token eksak | `feature_selector.rs:107–116` | Ganti ke tokenisasi berbasis alias JSON (`motion_capability_aliases/*.json`) + exact match | 4–6 jam |
| **D2** | Miss tanpa sinyal `unsupported` — `"naga terbang"` → rencana kosong diam-diam | `feature_selector.rs:369,378` | Selalu emit `PlanStep { kind: "unsupported", reason }` kalau tidak ada capability match | 2–3 jam |
| **D3** | Orkestrator **mengarang adegan** (hardcode posisi/kamera/timing) | `motion_orchestrator.rs:185,200,266–268,295` | Ambil posisi/kamera/timing dari `IntentSpec.shots` / `ShotSpec` — hapus fallback generik | 6–8 jam |
| **D4** | Fisika dipilih tapi **tidak dibakar** ke `RigFilmSpec` | `motion_adapter.rs:447–460` | Sambung `engine.physics_rapier` → `RigFilmSpec.physics_bake = Some(PhysicsBakeSpec { engine: "rapier", ... })` | 3–4 jam |
| **D5** | `visual_eval` lolos kriteria vision tak terukur | `visual_eval.rs:330–345` | `passed=None` pada kriteria vision → wajib `Uncertain`/`Fail`, tidak boleh `Pass` | 2–3 jam |
| **D6** | Prop tak dikenal jadi crate identik (tanpa warning) | `stage.rs:567–576` | Emit warning + `didYouMean` (reuse `PropCatalog::closest_kinds`) — jangan fallback ke crate | 1–2 jam |
| **D7** | E2E 8 skenario **tidak buktikan integrasi** end-to-end | `unified_motion_orchestration_e2e.rs` | Tambah assertion: `rig_spec.physics_bake.is_some()`, `rig_spec.camera.count > 0`, `rig_spec.props.len() > 0` per skenario | 2–3 jam |
| **D8** | `T014 = DONE` meski gate gagal | `AUTONOMOUS-BACKLOG.md:26` | Ubah status jadi `PARTIAL` / `BLOCKED` + referensi defect D1–D7 | 5 menit |
| **D9** | Dokumen **saling bertentangan** (3 status beda untuk Unified Motion) | `ADR-UPSTREAM-PARITY.md`, `COMPLETION-PLAN-100.md`, `AUDIT-2026-12-04.md` | Buat **satu tabel status tunggal** di `docs/STATUS-UNIFIED.md` — deprecate status lain | 1–2 jam |
| **D10** | **10 tautan internal rusak** | `ADR-UPSTREAM-PARITY.md` dll | Perbaiki path relativ (`../` vs `./`) — gunakan script `cargo run --bin fix-links` jika ada | 30 menit |

---

## 🔴 3 Workstream Butuh Owner (Tidak Bisa Diselesaikan Tanpa Input)

| Workstream | Apa yang Dibutuhkan | File Referensi | Owner Aksi |
|------------|---------------------|----------------|------------|
| **D: Prompt 23 (MAKSUD M4)** | `GO M4 <anggaran>` + 10 brief `held-out` + lembar buta 6 poin | `docs/architecture/karakter/PROMPT-23-24-REMAINING.md` | Owner kasih **anggaran token** + **10 brief tertulis** + **lembar buta** |
| **E: Prompt 24 (Karakter Nyata)** | `scratch/refs/<id>-sheet.png` + konfirmasi `STOP-0` 6 poin | `docs/architecture/karakter/PROMPT-23-24-REMAINING.md` | Owner upload **character sheet PNG** + **konfirmasi 6 poin STOP-0** |
| **F: ADR Paritas Upstream** | Keputusan owner per upstream (6 item) | `docs/architecture/ADR-UPSTREAM-PARITY.md` | Owner **approve/reject/defer** tiap item dengan alasan tertulis |

> **Catatan:** Tanpa input owner, workstream D/E/F **tetap BLOCKED selamanya**. Jika owner tidak bisa memberikan input, tandai `Deferred (approved)` di ADR dengan catatan "owner unavailable".

---

## 📋 6 Syarat 100% (dari `COMPLETION-PLAN-100.md` §0) — Status Saat Ini

| # | Syarat | Status | Aksi Perbaikan |
|---|--------|--------|----------------|
| 1 | Setiap dokumen diklasifikasikan **Implemented / Deferred / Blocked** | ⚠️ Sebagian | Buat `docs/STATUS-UNIFIED.md` tabel tunggal; update semua dokumen referensi |
| 2 | Setiap **Implemented** punya test nyata di `HEAD` | ⚠️ Sebagian | Jalankan `cargo test --workspace --tests` di tree beku; hapus klaim berbasis test historis |
| 3 | Setiap **Deferred** punya alasan + persetujuan owner tertulis | ⚠️ Sebagian | Owner sign-off di ADR (PR comment / commit message) untuk tiap item deferred |
| 4 | Setiap **Blocked** punya daftar input owner yang spesifik | ✅ Ya | Sudah ada di `PROMPT-23-24-REMAINING.md` — tapi butuh owner action |
| 5 | Tidak ada klaim bertentangan dengan kode | ❌ **TIDAK** | Perbaiki D1–D10 + rekonsiliasi dokumen (D9) |
| 6 | Gate penuh `DEFINITION-OF-DONE.md` lulus di tree beku | ❌ **GAGAL** | Lihat detail gate di bawah |

---

## 🚫 Gate Penuh `DEFINITION-OF-DONE.md` — Detail Kegagalan

| Gate | Perintah | Status | Blocker |
|------|----------|--------|---------|
| **1. Statis & Unit** | `npm run typecheck` + `npm run build` + `vitest run` + `skills:test` | ❌ GAGAL | Frontend Final Project (Workstream B) belum jalan; `skills:test` 0 `mg-*` skill |
| **2. Bersyarat (Rust)** | `cargo test --workspace --tests` | ⚠️ Dilaporkan lulus | Tree **tidak bersih** saat audit (working tree sedang diedit D1/D2) — perlu re-run di tree beku |
| **3. E2E Checklist** | Playwright + audio 4-bus + visual regression | ❌ Belum jalan | Workstream B frontend belum siap |
| **4. Kebersihan Diff** | `git diff --stat` clean, no debug logs | ❌ GAGAL | Working tree kotor (lihat audit §0) |

> **Untuk lulus Gate 2:** Bekukan tree (`git stash` / `git worktree`), jalankan `cargo test --workspace --tests` **tanpa** edit bersamaan.

---

## 🗺️ Rencana Penutupan Bertahap (Critical Path)

### Sprint 1: Perbaiki Defect Inti (Minggu 1) — *Bisa dikerjakan sekarang*

| Hari | Tugas | File | Output |
|------|-------|------|--------|
| 1–2 | **D1 + D2**: Tokenisasi eksak + `unsupported` signal | `feature_selector.rs`, `motion_capability_aliases/*.json` | Test kontra-contoh lulus (`island`, `panik`, `naga terbang`, dll) |
| 2–3 | **D3**: Hapus fabrikasi adegan di orkestrator | `motion_orchestrator.rs` | Posisi/kamera/timing dari `IntentSpec.shots` |
| 3–4 | **D4**: Sambung physics ke `RigFilmSpec` | `motion_adapter.rs`, `stage.rs` | `rig_spec.physics_bake.is_some()` di E2E |
| 4 | **D5**: Perketat `visual_eval` | `visual_eval.rs` | `passed=None` → `Uncertain`/`Fail` |
| 4–5 | **D6 + D7**: Warning prop + assertion E2E integrasi | `stage.rs`, `unified_motion_orchestration_e2e.rs` | `didYouMean` + 8 skenario cek `physics_bake` |
| 5 | **D8 + D9 + D10**: Update backlog + status tunggal + link | `AUTONOMOUS-BACKLOG.md`, `docs/STATUS-UNIFIED.md`, fix links | 1 tabel status, 0 link rusak |

### Sprint 2: Workstream B Frontend (Minggu 2) — *Butuh fokus penuh*

| Tugas | Perintah | Target |
|-------|----------|--------|
| Typecheck + Build | `npm run typecheck && npm run build` | 0 error |
| Vitest suite | `cd apps && npx vitest run` | 149+ test lulus |
| Skills test | `npm run skills:pull && npm run skills:test` | `mg-*` skill terverifikasi |
| Playwright E2E | `npm run test:e2e` | Audio 4-bus + visual regression lulus |
| RenderMode cache | Manual test + unit test | Invalidation benar |

### Sprint 3: Workstream C + Gate Penuh (Minggu 3)

| Tugas | Target |
|-------|--------|
| Chickxel re-audit HEAD (Pilar 9–16) | Benchmark 12 skenario + diff vs baseline |
| Gate penuh di tree beku | `DEFINITION-OF-DONE.md` 4/4 lulus |
| Owner resolution D/E/F | Atau tandai `Deferred (approved)` dengan catatan |

---

## 🛠️ Cara Mulai Sekarang (Quick Wins)

### 1. Perbaiki D1/D2 (Feature Selector) — **Mulai Hari Ini**
```bash
# 1. Baca alias JSON yang sudah ada
cat core/aetheria-engine/assets/motion_capability_aliases/*.json

# 2. Edit feature_selector.rs: ganti substring → token match
#    Tambah emit `unsupported` kalau tidak match

# 3. Tambah test kontra-contoh di feature_selector.rs test module
cargo test -p aetheria-engine --lib feature_selector
```

### 2. Perbaiki D6 (Prop Warning) — **30 Menit**
```rust
// stage.rs:567–576 — ganti fallback crate dengan:
if let Some(closest) = catalog.closest_kinds(&kind, 3) {
    log::warn!("Prop kind '{}' tidak dikenal. Did you mean: {:?}", kind, closest);
    // JANGAN emit crate — biarkan caller handle
}
```

### 3. Buat `docs/STATUS-UNIFIED.md` — **1 Jam**
```markdown
# Status Tunggal Semua Workstream (Single Source of Truth)

| Workstream | Status | Test Bukti | Blocker | Owner |
|------------|--------|------------|---------|-------|
| Motion Registry (Fase 1) | ✅ Implemented | `motion_registry` 3/3 | — | — |
| Feature Selector (Fase 3) | 🔧 **Fixing D1/D2** | 4/4 (tapi D1/D2) | D1/D2 | — |
| ... | ... | ... | ... | ... |
| Prompt 23 (M4) | 🔴 Blocked | — | Anggaran + 10 brief + lembar buta | Owner |
| Prompt 24 (Karakter) | 🔴 Blocked | — | Character sheet + STOP-0 | Owner |
| ADR Paritas Upstream | 🔴 Blocked | — | 6 keputusan owner | Owner |
```

---

## 📦 File Baru yang Harus Dibuat

| File | Tujuan |
|------|--------|
| `docs/STATUS-UNIFIED.md` | Satu tabel status tunggal (gantikan status tersebar) |
| `docs/DEFECT-REGISTRY.md` | Daftar D1–D10 dengan status perbaikan (todo/in-progress/done) |
| `scripts/fix-internal-links.mjs` | Otomatis perbaiki 10 link rusak (opsional) |

---

## ✅ Definition of "Selesai" untuk Dokumen Ini

Dokumen ini dianggap **selesai** bila:
1. Semua 10 defect (D1–D10) tertutup dengan test lulus
2. Workstream D/E/F: owner memberikan input **ATAU** tertulis `Deferred (approved)` di ADR
3. Workstream B (Frontend Final Project) lulus 4 gate `DEFINITION-OF-DONE.md`
4. `docs/STATUS-UNIFIED.md` jadi single source of truth, 0 link rusak
5. Gate penuh lulus di **tree beku** (bukan working tree kotor)

---

## 🎯 Next Action Langsung

> **Mulai Sprint 1 Hari 1:** Perbaiki **D1 + D2** (Feature Selector tokenisasi + `unsupported` signal).  
> Ini membuka jalan untuk D3/D4/D7 (orkestrator + physics + E2E integrasi).

**File mulai:** `core/aetheria-engine/src/studio/feature_selector.rs` + `core/aetheria-engine/assets/motion_capability_aliases/*.json`

---

*Dibuat otomatis dari audit 4 Desember 2026. Update status di `docs/DEFECT-REGISTRY.md` saat bekerja.*