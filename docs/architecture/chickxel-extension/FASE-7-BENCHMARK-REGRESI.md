# FASE 7 — Benchmark AI End-to-End

> **Pilar:** 16 — Benchmark AI End-to-End  
> **Blueprint:** [`§10 Pilar 16`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#10-pilar-16--benchmark-ai-end-to-end) · [`§13 Fase 7`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-7--benchmark-dan-regresi)  
> **Referensi Chickxel:** commit `7e6afe5`  
> **Dependensi:** Fase 1–6 (minimal 1–5 untuk jalur end-to-end pertama)  
> **Status awal:** ~20%; ada benchmark/test terpisah, belum suite Pilar 16 yang reproducible

## 1. Tujuan

Membuktikan kemampuan AI Aetheria secara **end-to-end, terukur, dan reproducible**.
Benchmark bukan sekadar "tes jalan"; ia harus mengukur keberhasilan skenario,
kegagalan, akurasi konteks, validitas operasi, evaluasi visual, koreksi, dan
regresi antar versi.

Definisi selesai: suite benchmark Pilar 16 punya skenario wajib, metrik terdefinisi,
artefak tersimpan, hasil bisa dibandingkan antar run/commit, dan regresi bisa
direproduksi.

## 2. Ruang lingkup

### In scope

- Skenario benchmark blueprint §10.2 (12 skenario minimum).
- Metrik §10.3.
- Harness untuk menjalankan skenario secara repeatable.
- Artefak: prompt, context snapshot, plan, tool calls, render, evaluasi, log, laporan.
- Baseline dan pembanding regresi.
- Klasifikasi failure case.

### Out of scope

- Menambah fitur produk baru selain yang dibutuhkan harness/artefak.
- Benchmark model eksternal yang tidak bisa direproduksi.
- Mengklaim "lulus" tanpa artefak.

## 3. Peta file Aetheria

| File / area | Peran | Perubahan yang diusulkan |
|---|---|---|
| `benchmarks/` | benchmark existing | tambah suite `ai-end-to-end/` atau modul Pilar 16 |
| `scripts/run-visual-regression.mjs` | regresi visual | integrasikan skenario AI jika sesuai, atau buat runner terpisah |
| `core/aetheria-engine/tests/` | integration test Rust | harness untuk snapshot/plan/tool/capture |
| `apps/tests/` | Playwright/UI test | skenario UI/markup bila relevan |
| `docs/architecture/` | laporan | simpan format laporan + hasil baseline |
| `tool/snapshot.rs`, `studio/preview_capture.rs`, `studio/reference_compare.rs` | sumber artefak | pastikan output bisa dipakai benchmark |
| **BARU** `benchmarks/ai-e2e/` | — | skenario, fixtures, runner, schema laporan |
| **BARU** `docs/architecture/chickxel-extension/CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md` | — | hasil implementasi Fase 0–8 |

## 4. Referensi Chickxel

| Path | Fungsi | Permalink |
|---|---|---|
| `tests/Chickxel.Core.Tests/AiDrawTests.cs` | perilaku planner/aksi sebagai test deterministik | [L46–L110](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/AiDrawTests.cs#L46-L110) |
| `tests/Chickxel.Core.Tests/ReferenceLibraryTests.cs` | metadata, search, similarity, prompt | [L54–L345](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/ReferenceLibraryTests.cs#L54-L345) |
| `tests/Chickxel.Core.Tests/UndoHistoryTests.cs` | rollback, undo/redo, snapshot restore | [L29–L273](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/UndoHistoryTests.cs#L29-L273) |
| `tests/Chickxel.Core.Tests/ChatHistoryTests.cs` | normalisasi riwayat chat | [L11–L120](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/ChatHistoryTests.cs#L11-L120) |

## 5. Pola Chickxel: tes perilaku, bukan tes nama modul

### 5.1 Planner deterministik

**Sumber:** [`AiDrawTests.cs` L46–L110](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/AiDrawTests.cs#L46-L110)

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

[Fact]
public void Plan_samples_even_when_frames_fewer_than_keys()
{
    var plan = AiDrawPlanner.Plan("walk", 3, null);
    Assert.Equal(3, plan.Count);
    Assert.Equal(["contact, right foot forward", "passing, legs crossed", "contact, left foot forward"],
        plan.Select(f => f.Pose));
}
```

Pola: setiap skenario punya input konkret dan output yang bisa di-assert.

### 5.2 Retrieval dan metadata

**Sumber:** [`ReferenceLibraryTests.cs` L54–L86, L290–L309](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/ReferenceLibraryTests.cs#L54-L86)

```csharp
[Fact]
public void Bm25_prefers_the_text_matching_note_over_an_untagged_image()
{
    using var temp = new TempDir();
    var lib = new ReferenceLibrary(temp.Root);
    var img = Path.Combine(temp.Root, "hero.png");
    SaveImage(img, 8, 8, 1);
    lib.Add(img, new ReferenceMeta("Hero idle", "", ["character", "idle"], "character"));
    lib.SaveNote(new ReferenceNote { Title = "Walk cycle note", Body = "hero walk cycle timing" });

    var hits = lib.Search(new ReferenceQuery { Text = "walk cycle" });

    Assert.Equal(ReferenceTypes.Note, hits[0].Item.Type);
    Assert.Equal("Walk cycle note", hits[0].Item.Title);
}

[Fact]
public void Similarity_ranks_a_similar_silhouette_above_a_different_one()
{
    var square = ImageSignature(Solid(16, 16, 16, 16, 255, 255, 255));
    var sameish = ImageSignature(Solid(16, 16, 14, 14, 240, 240, 240));
    var tall = ImageSignature(Solid(16, 16, 6, 16, 255, 255, 255));
    Assert.True(ReferenceAnalysis.Similarity(square, sameish) > ReferenceAnalysis.Similarity(square, tall));
}
```

Pola: metrik retrieval diuji dengan kasus positif/negatif yang terkontrol.

### 5.3 Riwayat dan rollback

**Sumber:** [`UndoHistoryTests.cs` L29–L67, L159–L179](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/UndoHistoryTests.cs#L29-L67)

```csharp
[Fact]
public void History_round_trips_undo_redo_and_selection()
{
    var project = new SpriteProject(2, 2);
    // ... push pixel/layer/selection/tag commands ...
    var history = project.CaptureHistory(5, 1, 0);

    var loaded = new SpriteProject(2, 2);
    loaded.LoadHistory(history);

    Assert.True(loaded.CanUndo);
    loaded.Undo();
    loaded.Undo();
    Assert.Equal("tag", loaded.UndoStack.UndoLabel);
    // ... redo restores ...
}

[Fact]
public void Corrupt_history_file_is_ignored()
{
    var path = Path.Combine(Path.GetTempPath(), $"chickxel-history-{Guid.NewGuid():N}.history");
    try
    {
        File.WriteAllText(path, "{not json");
        Assert.Null(ProjectHistoryFile.Load(path));
    }
    finally { TryDelete(path); }
}
```

Pola: recovery path diuji eksplisit, termasuk data korup.

## 6. Desain Aetheria

### 6.1 Struktur suite

```text
benchmarks/ai-e2e/
  README.md
  scenarios/
    01-single-asset.json
    02-character-walk.json
    03-character-object.json
    04-multi-object.json
    05-dialogue.json
    06-camera.json
    07-motion-graphics.json
    08-vfx.json
    09-multi-scene.json
    10-revision.json
    11-negative-no-asset.json
    12-negative-invalid-ref.json
  fixtures/
    projects/
    references/
    expected/
  runner/
  reports/
```

Setiap skenario berisi:

```json
{
  "id": "02-character-walk",
  "prompt": "...",
  "projectFixture": "fixtures/projects/character-rig",
  "requiredCapabilities": ["rig", "timeline", "render"],
  "expected": {
    "contextRead": true,
    "planCreated": true,
    "toolCallsValid": true,
    "renderProduced": true,
    "visualCriteria": ["motion.continuity", "pose.foot_contact", "timing"]
  },
  "negative": false,
  "seed": 42
}
```

### 6.2 Metrik wajib

| Metrik | Cara ukur | Catatan |
|---|---|---|
| `task_success_rate` | skenario lulus / total | pisahkan positif & negatif |
| `failure_rate` | skenario gagal / total | klasifikasikan penyebab |
| `context_accuracy` | fakta konteks benar / fakta dicek | dari snapshot vs ground truth |
| `tool_success_rate` | tool call valid+sukses / total | validasi sebelum eksekusi dihitung |
| `visual_pass_rate` | kriteria visual lulus / total | pakai metode per kriteria |
| `correction_success_rate` | koreksi berhasil / koreksi dicoba | ukur juga perbaikan per attempt |
| `regression_rate` | skenario yang dulu lulus lalu gagal | bandingkan baseline |

Tambahan yang berguna:

- `time_to_first_plan_ms`
- `time_to_final_result_ms`
- `tool_calls_per_scenario`
- `retry_count`
- `rollback_count`
- `uncertain_criteria_rate`

### 6.3 Artefak per run

```text
reports/<run-id>/<scenario-id>/
  input.json
  context-snapshot.json
  plan.json
  tool-calls.jsonl
  captures/
    attempt-01/frame-*.png
    attempt-02/frame-*.png
  evaluation.json
  corrections.json
  final-report.json
  logs.txt
```

`final-report.json` minimal:

```json
{
  "scenarioId": "02-character-walk",
  "commit": "<git sha>",
  "status": "pass|fail|uncertain",
  "metrics": { "visual_pass_rate": 0.83 },
  "criteria": [],
  "failures": [],
  "artifacts": { "captures": "...", "evaluation": "..." }
}
```

### 6.4 Klasifikasi kegagalan

| Kelas | Contoh | Bukti wajib |
|---|---|---|
| `context_error` | objek tidak ditemukan padahal ada | snapshot + ground truth |
| `planning_error` | DAG salah, node hilang | plan.json |
| `tool_validation_error` | argumen salah, izin salah | tool-calls.jsonl |
| `execution_error` | tool crash/timeout | log + error |
| `visual_error` | kriteria visual gagal | captures + evaluation |
| `transaction_error` | rollback gagal/corrupt | checkpoint + state diff |
| `regression` | dulu pass, sekarang fail | baseline diff |

### 6.5 Reproducibility

- Pin fixture project/reference.
- Simpan seed untuk langkah non-deterministik.
- Simpan commit hash, environment, model/config yang dipakai.
- Pisahkan **deterministic checks** (schema, plan shape, tool validity, SSIM)
  dari **subjective checks** (vision LLM) — subjective checks harus ditandai.
- Jalankan baseline pada commit yang sama sebelum klaim regresi.

## 7. Deliverable

- Suite skenario 12 kasus blueprint.
- Runner benchmark + schema laporan.
- Artefak per run yang bisa dibaca ulang.
- Laporan baseline awal.
- Dokumen cara menjalankan dan cara membaca hasil.
- `CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md` saat fase implementasi selesai.

## 8. Acceptance criteria

- [ ] 12 skenario blueprint tercakup.
- [ ] Semua metrik §10.3 dihitung.
- [ ] Setiap skenario menghasilkan artefak lengkap.
- [ ] Kegagalan bisa direproduksi dari fixture + laporan.
- [ ] Ada baseline yang bisa dibandingkan antar commit.
- [ ] Hasil subjektif diberi label, tidak dicampur sebagai fakta objektif.
- [ ] Regresi terdeteksi otomatis (diff terhadap baseline).

## 9. Failure cases

| Kasus | Perilaku benar |
|---|---|
| Fixture hilang | skenario `error`, bukan `pass` |
| Capture gagal | `execution_error`/`visual_error` sesuai penyebab |
| Model vision tidak tersedia | `uncertain`, bukan `pass` |
| Skor non-deterministik | simpan seed + toleransi + label |
| Baseline hilang | jalankan baseline dulu, jangan klaim regresi |
| Artefak tidak lengkap | skenario invalid |
| Skenario negatif "berhasil" salah | `fail` (harus menolak/menjelaskan) |

## 10. Rencana pengujian

- **Smoke:** jalankan 1 skenario positif + 1 negatif.
- **Deterministic unit:** parser laporan, aggregator metrik, classifier failure.
- **Integration:** runner membuat artefak lengkap.
- **Regression:** bandingkan dua run pada commit sama (harus stabil pada cek deterministik).
- **CI gate:** subset cepat untuk PR; suite penuh untuk nightly/manual.

## 11. Checklist eksekusi

- [ ] Definisikan schema skenario + laporan.
- [ ] Buat fixtures project/referensi.
- [ ] Implementasikan runner.
- [ ] Implementasikan capture artefak.
- [ ] Implementasikan aggregator metrik.
- [ ] Implementasikan diff baseline/regresi.
- [ ] Jalankan 12 skenario dan simpan baseline.
- [ ] Dokumentasikan cara run + interpretasi.
- [ ] Tambahkan subset gate ke CI bila stabil.

## 12. Risiko

- **Benchmark flakey.** Pisahkan deterministik vs subjektif; seed/toleransi.
- **Biaya mahal.** Sediakan smoke suite dan full suite.
- **Fixture drift.** Versikan fixture dan hash.
- **"Pass" palsu.** Skenario negatif harus lulus hanya jika sistem menolak dengan benar.
- **Tidak ada baseline.** Tanpa baseline, regresi tidak bisa diklaim.
