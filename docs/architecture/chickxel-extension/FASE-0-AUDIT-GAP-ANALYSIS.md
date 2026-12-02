# FASE 0 — Audit dan Gap Analysis

> **Pilar:** audit semua (9–16)
> **Blueprint:** [`§2 Langkah Pertama Wajib — Audit Repository`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#2-langkah-pertama-wajib---audit-repository) dan [`§13 Fase 0`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-0--audit-dan-gap-analysis)
> **Referensi Chickxel:** commit `7e6afe5`
> **Baseline Aetheria:** `main` setelah `be65d71`
> **Status dokumen:** audit snapshot ada di [`CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`](CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md); Pilar 9 berubah pada commit `426ed3c`. Refresh audit baseline sebelum menggunakannya sebagai kondisi terkini.

## 1. Tujuan

Menghasilkan **satu sumber kebenaran** tentang apa yang benar-benar sudah ada di
Aetheria sebelum satu baris kode fitur ditulis. Audit harus memisahkan:

- modul yang ada tetapi tidak terhubung ke runtime,
- modul yang terhubung tetapi belum memenuhi kontrak,
- duplikasi/legacy yang harus dihapus,
- fitur yang benar-benar belum ada.

Definisi selesai: `CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md` berisi
matriks Pilar 9–16 dengan status, bukti file/baris, risiko, dan urutan implementasi.

## 2. Ruang lingkup

### In scope

- Inventaris tool yang terdaftar di `build_tool_definitions()` dan dispatch `tool/mod.rs`.
- Inventaris skill/plugin dan titik injeksi prompt.
- Inventaris jalur konteks proyek (film, rig, referensi, snapshot).
- Inventaris evaluasi visual (capture, compare, fidelity).
- Inventaris transaksi/checkpoint/undo.
- Inventaris referensi dan pencarian visual.
- Inventaris benchmark dan test yang benar-benar berjalan.
- Pemetaan dependensi antar modul.

### Out of scope

- Memperbaiki bug yang ditemukan. Audit hanya mencatat dan memberi rekomendasi.
- Menambah fitur pilar.
- Menyentuh file rig yang sedang kotor.

## 3. Perintah audit minimum

Jalankan dari root repo Aetheria pada commit yang akan diaudit:

```powershell
git rev-parse HEAD
git status --short
cargo check --workspace --tests
cargo test -p aetheria-engine --lib -- --list
```

Inventaris tool:

```powershell
rg -n "Tool\(|tool_definition\(|json!\(\{\s*\"type\":\s*\"function\"" core/aetheria-engine/src/tool
rg -n '^\s*"[a-z_]+"\s*=>' core/aetheria-engine/src/tool/mod.rs
```

Inventaris prompt/skill:

```powershell
rg -n "skill|plugin|system_prompt|assemble_system_prompt|discover_workspace" core/aetheria-engine/src/session core/aetheria-engine/src/tool
```

Inventaris evaluasi visual:

```powershell
rg -n "capture|compare|fidelity|ssim|vision|preview" core/aetheria-engine/src/studio core/aetheria-engine/src/tool
```

Inventaris checkpoint/undo:

```powershell
rg -n "checkpoint|snapshot|rollback|undo|history|restore" core/aetheria-engine/src
```

## 4. Peta file audit Aetheria

| Area | File kunci | Yang harus dibuktikan |
|---|---|---|
| Katalog tool | `core/aetheria-engine/src/tool/catalog.rs`, `tool/mod.rs` | tool mana yang terdaftar, dieksekusi, dan punya schema |
| Profil & izin | `core/aetheria-engine/src/tool/profiles.rs` | scope `ReadOnly`/`StudioAuthor`/`StudioRender` ditegakkan di mana |
| Skill/plugin | `tool/skill_registry.rs`, `tool/skill_manager.rs`, `tool/skill_inspector.rs` | skill benar-benar masuk prompt atau hanya metadata |
| Prompt turn | `session/agent_turn/context.rs`, `session/agent_turn/dynamic_context.rs` | blok konteks apa yang dirakit dan dipotong |
| Runner turn | `session/agent_turn/runner.rs`, `session/agent_turn/turn_finalize.rs` | urutan panggilan model/tool/checkpoint |
| Konteks film | `tool/film_state.rs`, `tool/film_feedback.rs`, `studio/film_inspector.rs` | status scene faktual vs asumsi LLM |
| Snapshot/rollback | `tool/snapshot.rs` | cakupan restore dan batasannya |
| Capture/preview | `tool/preview_film.rs`, `studio/preview_capture.rs` | frame yang benar-benar ditangkap |
| Perbandingan visual | `studio/reference_compare.rs`, `studio/fidelity_guard.rs` | skor dan ambang yang dipakai |
| Referensi | `tool/reference_management.rs`, `tool/visual_search.rs`, `studio/visual_hash.rs` | metadata, retrieval, dan integrasi |
| Benchmark | `benchmarks/`, `scripts/run-visual-regression.mjs`, test crate | benchmark mana yang reproducible |

## 5. Referensi Chickxel: "fakta, bukan asumsi"

Chickxel memaksa AI membaca dokumen nyata sebelum mengedit. Ini pola yang harus
dipakai audit: setiap klaim status harus menunjuk file/baris, bukan nama modul.

**Sumber:** [`src/Chickxel.App/Ai/PixelTools.cs` L92–L108](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/PixelTools.cs#L92-L108)

```csharp
Tool("get_document",
    "Describe the open document as JSON: file path (null for a never-saved new project), tempTitle ... " +
    "canvas (frame) width/height, frames [{index,durationMs,name}], " +
    "layers [{index,name,kind (normal/part/tilemap; part = positioned layer with its own size and position), ... " +
    "visible,locked (also true under a locked ancestor; locked layers are never changed),opacity, ... " +
    "tags, current {frame,layer}, editScope ..., primary/secondary color, palette ..., dirty flag, selection bounds, current folder. " +
    "Call this first. Works without an open project.",
    new JsonObject()),
```

Yang ditiru di audit:

- **`open` / `path` / `tempTitle`**: bedakan proyek nyata, proyek baru, dan tidak ada proyek.
- **`frames` + `current`**: status editor tidak boleh ditebak.
- **`layers[].locked` + `editScope`**: batas izin harus eksplisit.
- **`dirty` + `selection`**: perubahan pengguna dan konteks aktif harus terlihat.
- **"Call this first"**: konteks adalah prasyarat, bukan opsional.

**Sumber test sebagai spesifikasi:** [`tests/Chickxel.Core.Tests/AiDrawTests.cs` L46–L80](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/AiDrawTests.cs#L46-L80)

```csharp
[Fact]
public void Plan_without_action_is_one_frame()
{
    var plan = AiDrawPlanner.Plan(null, 6, ["", "waving"]);
    var f = Assert.Single(plan);
    Assert.Equal(1, f.Count);
    Assert.Equal("waving", f.Pose);
}

[Fact]
public void Plan_walk_six_uses_each_key_pose_once()
{
    var plan = AiDrawPlanner.Plan("walk", 6, null);
    Assert.Equal(6, plan.Count);
    Assert.Equal(AiDrawActions.KeyPoses("walk"), plan.Select(f => f.Pose));
    Assert.All(plan, f => Assert.Equal(6, f.Count));
    Assert.Equal(Enumerable.Range(0, 6), plan.Select(f => f.Index));
}
```

Pelajaran: acceptance criteria harus ditulis sebagai perilaku yang bisa diuji
(input → output), bukan "modul X sudah ada".

## 6. Format deliverable

`CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md` minimal memuat:

### 6.1 Ringkasan eksekutif

- Commit yang diaudit.
- Perintah gate yang dijalankan + hasil.
- Tiga gap paling berisiko.
- Urutan implementasi yang direkomendasikan.

### 6.2 Matriks gap

| Pilar | Kapabilitas blueprint | Status | Bukti (file:baris) | Gap konkret | Dependensi | Prioritas |
|---|---|---|---|---|---|---|
| 9 | Project context snapshot | Parsial | `tool/film_state.rs:…` | belum ada kontrak snapshot terpadu | — | P0 |
| 9 | Context freshness | Belum | — | tidak ada revision check | 9 | P0 |
| 10 | Skill registry | Parsial | `tool/skill_registry.rs:…` | skill tidak dipilih dinamis | 9 | P1 |
| 11 | Task plan / DAG | Belum | — | belum ada planner | 9,10 | P1 |
| 12 | Tool catalog metadata | Parsial | `tool/catalog.rs:…` | schema tanpa output/error contract | 10 | P1 |
| 13 | Visual correction loop | Parsial | `tool/preview_film.rs:…` | capture ada, koreksi belum | 12 | P0 |
| 14 | AI transaction | Parsial | `tool/snapshot.rs:…` | checkpoint per turn belum atomik | 12 | P0 |
| 15 | Reference metadata | Parsial | `tool/reference_management.rs:…` | metadata minim, belum dipakai planner | 9 | P2 |
| 16 | E2E benchmark | Parsial | `benchmarks/…` | belum ada suite 12 skenario | semua | P2 |

Aturan status:

- **Selesai**: ada implementasi + test + dipakai runtime.
- **Parsial**: ada kode, tetapi tidak terhubung atau tidak memenuhi kontrak.
- **Belum**: tidak ada implementasi yang bisa dipakai.
- **Duplikat/legacy**: ada implementasi ganda; sebutkan mana yang kanonik.

### 6.3 Peta dependensi

Gunakan graf sederhana (Mermaid atau teks) yang menunjukkan:

```text
context snapshot → planner → tool validation → execution → capture → evaluation → correction
                                      ↘ transaction/checkpoint ↗
reference retrieval ─────────────────────┘
```

### 6.4 Daftar duplikasi/legacy

Setiap entri harus menyebut:

- path A dan path B,
- perilaku yang berbeda,
- mana yang dipakai runtime,
- rekomendasi (konsolidasi/hapus/pertahankan).

### 6.5 Urutan implementasi

Urutkan berdasarkan risiko dan dependensi, bukan berdasarkan nomor pilar.
Contoh urutan yang aman:

1. Fase 1 (konteks) + Fase 2 (katalog/skill).
2. Fase 5 (transaksi) sebelum koreksi otomatis.
3. Fase 3 (planner) setelah konteks + katalog stabil.
4. Fase 4 (evaluasi) setelah ada eksekusi yang bisa dirender.
5. Fase 6 (referensi) paralel dengan Fase 4.
6. Fase 7 (benchmark) setelah jalur end-to-end pertama.
7. Fase 8 (integrasi).

## 7. Acceptance criteria

- [ ] Setiap pilar 9–16 punya baris status dengan bukti file/baris.
- [ ] Ada minimal satu bukti runtime untuk setiap klaim "Selesai".
- [ ] Semua modul duplikat/legacy terdaftar dengan rekomendasi.
- [ ] Ada graf dependensi yang bisa dipakai untuk mengurutkan fase.
- [ ] Ada daftar gate yang sudah dijalankan beserta hasil mentah.
- [ ] Tidak ada klaim persentase tanpa metode perhitungan.
- [ ] Dokumen tidak menyentuh/mengubah file rig yang kotor.

## 8. Failure cases yang harus dicatat

| Kasus | Gejala | Penanganan audit |
|---|---|---|
| Modul ada, tidak dipanggil | `rg` menemukan definisi, tidak ada call site produksi | tandai `Parsial`, sebut call site yang hilang |
| Tool terdaftar, tidak diizinkan | schema ada, `profiles.rs` memblokir | catat scope + pesan error |
| Test ada, tidak jalan | file test tidak masuk modul/CI | jalankan `--list`, catat jumlah |
| Dua implementasi berbeda | hasil berbeda pada input sama | bandingkan output, pilih kanonik |
| Konteks basi | AI memakai state lama | cari revision/version check |
| Rollback tidak lengkap | file berubah setelah restore | uji snapshot restore per file |

## 9. Rencana pengujian audit

Audit tidak menulis test fitur, tetapi wajib menjalankan:

```powershell
cargo check --workspace --tests
cargo test -p aetheria-engine --lib -- --list
npm run test:fast -- --allow-dirty   # hanya jika tree aman; jangan saat rig kotor
```

Untuk setiap klaim "Selesai", lampirkan:

- perintah,
- output ringkas,
- path test,
- commit.

## 10. Checklist eksekusi

- [ ] Baca blueprint §2, §3–§10, §13.
- [ ] Catat commit audit dan status worktree.
- [ ] Inventaris tool + dispatch + profile.
- [ ] Inventaris skill/plugin + titik injeksi prompt.
- [ ] Inventaris konteks (film/rig/referensi/snapshot).
- [ ] Inventaris evaluasi visual.
- [ ] Inventaris transaksi/checkpoint/undo.
- [ ] Inventaris benchmark/test.
- [ ] Isi matriks gap dengan bukti file/baris.
- [ ] Buat graf dependensi.
- [ ] Daftar duplikasi/legacy.
- [ ] Tulis urutan implementasi + prioritas.
- [ ] Tulis `CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`.
- [ ] Commit dokumen saja; jangan stage file rig.

## 11. Risiko

- **Audit menjadi daftar nama modul.** Cegah dengan mewajibkan bukti call site dan
  output runtime.
- **Persentase menyesatkan.** Gunakan status kualitatif + bukti; persentase hanya
  jika ada rubrik yang dihitung.
- **Worktree kotor mengganggu gate.** Bekukan tree atau jalankan audit di worktree
  bersih; jangan commit perubahan rig.
