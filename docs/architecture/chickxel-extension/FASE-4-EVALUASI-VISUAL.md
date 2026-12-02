# FASE 4 — Evaluasi Visual dan Koreksi Otomatis

> **Pilar:** 13 — Visual Evaluation & Automatic Correction
> **Blueprint:** [`§7 Pilar 13`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#7-pilar-13--evaluasi-visual--koreksi-otomatis) · [`§13 Fase 4`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-4--evaluasi-visual)
> **Referensi Chickxel:** commit `7e6afe5`
> **Dependensi:** Fase 1 (konteks), Fase 2 (tool), Fase 3 (plan); Fase 5 untuk rollback aman
> **Status awal:** ~30%; capture/compare ada, loop koreksi terbatas belum terpadu

## 1. Tujuan

Membuat AI mengevaluasi **output render yang sebenarnya**, bukan menyimpulkan dari
JSON sukses. Sistem harus menangkap frame, memilih kriteria sesuai tugas, menilai
secara hybrid, mengoreksi secara terarah, dan berhenti pada ambang/batas.

Definisi selesai: ada loop `capture → inspect → evaluate → correct → re-render` dengan
bukti artefak, kriteria traceable, batas percobaan, dan laporan jujur.

## 2. Ruang lingkup

### In scope

- Render/capture frame nyata.
- Pipeline evaluasi + pemilihan kriteria per tugas.
- Hybrid evaluation (geometri deterministik + image compare + vision LLM bila perlu).
- Koreksi minimal + validasi + re-render.
- Batas koreksi, threshold, budget, eskalasi.
- Visual markup pengguna tetap tersedia.

### Out of scope

- Mengganti `studio/reference_compare.rs` atau `visual_hash.rs` tanpa bukti.
- Koreksi penuh seluruh animasi jika hanya satu bagian gagal.
- Klaim objektif dari inspeksi subjektif.

## 3. Peta file Aetheria

| File | Peran | Perubahan |
|---|---|---|
| `core/aetheria-engine/src/tool/preview_film.rs` | tool capture preview | tambah output evaluasi terstruktur + artefak |
| `core/aetheria-engine/src/studio/preview_capture.rs` | capture frame | simpan metadata frame + digest |
| `core/aetheria-engine/src/studio/reference_compare.rs` | SSIM/compare ke ref | jadikan sumber skor deterministik |
| `core/aetheria-engine/src/studio/fidelity_guard.rs` | anti-cheat + fidelity history | integrasikan threshold + rollback |
| `core/aetheria-engine/src/session/agent_turn/vision.rs` | kirim gambar ke model | sisipkan gambar hasil capture |
| `core/aetheria-engine/src/session/agent_turn/vision_caption.rs` | caption | ringkas temuan visual |
| `core/aetheria-engine/src/tool/universal_motion_tool.rs` | eksekusi motion | target koreksi |
| **BARU** `core/aetheria-engine/src/studio/visual_eval.rs` | — | kriteria, skor, trace, correction loop |

## 4. Referensi Chickxel

| Path | Fungsi | Permalink |
|---|---|---|
| `src/Chickxel.App/Ai/AiCli.cs` | prompt visual review: skor, kriteria gagal, maks 3 pass | [L162–L166](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiCli.cs#L162-L166) |
| `src/Chickxel.App/Ai/AiAssist.cs` | guide: bandingkan composite, skor tanpa klaim palsu | [L199–L281](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiAssist.cs#L199-L281) |
| `src/Chickxel.Core/References/ReferenceAnalysis.cs` | jarak palet/siluet deterministik | [L132–L168](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/References/ReferenceAnalysis.cs#L132-L168) |
| `tests/Chickxel.Core.Tests/ReferenceLibraryTests.cs` | test similarity | [L290–L309](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/ReferenceLibraryTests.cs#L290-L309) |

## 5. Pola Chickxel: loop review dengan batas

**Sumber:** [`AiCli.cs` L162–L166](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiCli.cs#L162-L166)

```csharp
public const string VisualReviewPrompt =
    """
    [Chickxel automatic visual review: continue the SAME direct-drawing request; this is not a new user request.
    If an image is attached, it is the CURRENT FULL COMPOSITE of the open frame, not a style reference.
    Revisit the ORIGINAL user's text and any ORIGINAL attached images. Restate their concrete visual requirements
    internally, including text-only conditions: subject, pose, proportions, head/body/limb layout, requested colors,
    style, size and forbidden features. Judge the entire silhouette and part alignment, not just individual layers
    or pixel colors. If the user asked for a reference style, compare its overall shape and palette too.
    Give an honest visual fidelity score out of 10 with specific failed criteria, not a numeric score derived from
    tool output. Fix visible defects with the pixel tools only; after each correction call get_image without `layer`
    and score again. Make up to three focused correction passes, stopping early if the picture satisfies the criteria
    or further changes cannot improve it. If you cannot see the image or cannot improve it, say so instead of claiming
    success. End with the actual final score and any remaining defects in the user's language. Do not save the project.]
    """;
```

Poin yang wajib ditiru:

1. **Gambar yang dilampirkan adalah hasil saat ini**, bukan referensi gaya.
2. **Kriteria berasal dari permintaan asli**, termasuk kondisi teks.
3. **Nilai keseluruhan siluet + alignment part**, bukan per-layer.
4. **Skor jujur + kriteria gagal spesifik**; bukan skor dari output tool.
5. **Koreksi terarah** dengan tool yang ada.
6. **Maksimal 3 pass**, berhenti lebih awal jika memenuhi.
7. **Jika tidak bisa melihat/memperbaiki, katakan**; jangan klaim sukses.

### 5.1 Pembanding deterministik

**Sumber:** [`ReferenceAnalysis.cs` L132–L168](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/References/ReferenceAnalysis.cs#L132-L168)

```csharp
public static double PaletteDistance(IReadOnlyList<Color32> a, IReadOnlyList<Color32> b)
{
    if (a.Count == 0 || b.Count == 0) return 1;
    return (OneWay(a, b) + OneWay(b, a)) / 2;
    // ...
}

public static double SilhouetteDistance(Silhouette a, Silhouette b)
{
    double bits = a.Hamming(b) / (double)Silhouette.Bits;
    double ratio = Math.Min(1, Math.Abs(Math.Log(a.Aspect / b.Aspect)) / Math.Log(4));
    return bits * 0.8 + ratio * 0.2;
}

public static double Similarity(ReferenceSignature a, ReferenceSignature b)
    => 1 - (PaletteDistance(a.Palette, b.Palette) + SilhouetteDistance(a.Silhouette, b.Silhouette)) / 2;
```

Poin: kriteria objektif (palet, siluet, SSIM, posisi) harus dihitung deterministik,
bukan hanya dinilai LLM.

## 6. Desain Aetheria

### 6.1 Artefak evaluasi

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualEvaluation {
    pub schema: String,                 // aetheria.visual-eval/v1
    pub turn_id: String,
    pub plan_node_id: String,
    pub attempt: u32,
    pub frames: Vec<CapturedFrame>,
    pub criteria: Vec<CriterionResult>,
    pub overall: f64,                  // 0..1
    pub verdict: EvalVerdict,          // Pass | Fail | Uncertain
    pub correction_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriterionResult {
    pub id: String,                    // "motion.continuity", "pose.foot_contact", ...
    pub method: EvalMethod,            // Geometry | Runtime | ImageCompare | Vision
    pub score: Option<f64>,
    pub passed: Option<bool>,
    pub evidence: Vec<String>,         // path frame, metric, log
    pub note: String,
}
```

### 6.2 Pemilihan kriteria

| Permintaan | Kriteria minimum |
|---|---|
| Animasi karakter | motion continuity, foot contact, pose, silhouette stability, timing |
| Manipulasi objek | object position, attachment, transform consistency, collision |
| Interaksi | hand reach, attachment, follow-through, transition |
| Kamera | subject visible, framing, tracking stability, focus target |
| Motion graphics | layout, typography, timing, easing, layer coordination |
| Kualitas umum | clipping, missing object, render failure, transition coherence |

Jangan menilai semua kriteria untuk semua tugas; pilih yang relevan.

### 6.3 Hybrid evaluation

Urutan metode:

1. **Geometri deterministik** (posisi, jarak, sudut, bounding box, foot contact).
2. **Validasi runtime/constraint** (error runtime, state machine, attachment).
3. **Image compare** (SSIM/RGB/edge, silhouette/palette, frame diff).
4. **Vision LLM** hanya untuk kriteria subjektif (komposisi, ekspresi, style).

Aturan:

- Jangan mengklaim "benar objektif" jika hanya vision LLM.
- Jika metode tidak tersedia, tandai `Uncertain`, bukan `Pass`.
- Setiap skor harus menyebut metode + bukti.

### 6.4 Koreksi terarah

```rust
pub struct CorrectionPolicy {
    pub max_attempts: u32,             // default 3
    pub min_improvement: f64,          // default 0.02
    pub overall_threshold: f64,        // default 0.85 untuk clone; 0.65 untuk adaptasi
    pub max_wall_time_ms: u64,
    pub allow_risky_ops: bool,         // default false
}

pub fn plan_correction(
    eval: &VisualEvaluation,
    plan: &TaskPlan,
    policy: &CorrectionPolicy,
) -> Option<CorrectionAction>;
```

Alur:

1. Identifikasi kriteria gagal.
2. Petakan ke node/operasi yang bertanggung jawab.
3. Hasilkan koreksi minimal (jangan render ulang seluruh animasi).
4. Validasi koreksi (precondition + konteks).
5. Terapkan, render ulang, evaluasi ulang.
6. Berhenti jika pass, tidak ada perbaikan, atau batas tercapai.

### 6.5 Batas dan eskalasi

- `max_attempts` per node dan per turn.
- `min_improvement` mencegah loop tanpa kemajuan.
- Budget waktu/token.
- Operasi berisiko (hapus aset, overwrite besar) butuh konfirmasi.
- Jika gagal: laporkan skor akhir, kriteria tersisa, dan ketidakpastian.

### 6.6 Integrasi tool

`capture_film_preview` / `preview_film` harus mengembalikan:

```json
{
  "ok": true,
  "frames": [{ "timestamp": 1.0, "path": "...", "digest": "..." }],
  "evaluation": { "overall": 0.82, "verdict": "fail", "criteria": [] },
  "artifactsDir": "..."
}
```

Jangan mengembalikan `ok=true` jika capture gagal atau frame identik semua
(`validate_non_identical_frames` sudah ada; gunakan).

## 7. Deliverable

- `visual_eval.rs` dengan kontrak evaluasi + criteria registry.
- Integrasi capture → evaluation → correction di runner/plan executor.
- Artefak frame + laporan JSON per attempt.
- Policy batas koreksi.
- Test: criteria selection, scoring, correction loop, stop conditions.

## 8. Acceptance criteria

- [ ] Sistem menangkap output render nyata (bukan asumsi).
- [ ] Kriteria dipilih sesuai tugas.
- [ ] Setiap kriteria gagal punya bukti + metode.
- [ ] Koreksi terarah, bukan render ulang seluruhnya.
- [ ] Loop berhenti saat pass / batas / tidak ada kemajuan.
- [ ] Laporan akhir menyebut apa yang terverifikasi dan apa yang tidak.
- [ ] Visual markup pengguna tetap berfungsi.

## 9. Failure cases

| Kasus | Perilaku benar |
|---|---|
| Capture gagal | `ok=false`, jangan evaluasi frame kosong |
| Semua frame identik | gagal validasi, bukan pass |
| Model tidak bisa melihat gambar | `Uncertain`, minta bantuan/berhenti |
| Kriteria tidak terukur | tandai `Uncertain`, jangan `Pass` |
| Koreksi tidak memperbaiki | berhenti, laporkan |
| Batas percobaan tercapai | `Failed` + sisa kriteria |
| Operasi berisiko | minta konfirmasi |
| Konteks berubah saat koreksi | validasi ulang, jangan timpa |

## 10. Rencana pengujian

- **Unit:** criteria selection; score aggregation; stop conditions; correction mapping.
- **Integration:** render fixture → capture → evaluate → correct → re-capture.
- **Failure:** setiap baris §9.
- **Determinisme:** fixture dengan seed tetap; toleransi untuk non-deterministik.
- **Regression:** bandingkan skor antar versi pada scene yang sama.

## 11. Checklist eksekusi

- [ ] Definisikan `VisualEvaluation`, `CriterionResult`, `EvalMethod`.
- [ ] Petakan kriteria per domain.
- [ ] Implementasikan capture artefak + metadata.
- [ ] Implementasikan evaluasi deterministik yang ada (SSIM/silhouette/palette).
- [ ] Implementasikan vision review hanya untuk kriteria subjektif.
- [ ] Implementasikan `plan_correction` + policy.
- [ ] Integrasikan ke plan executor.
- [ ] Tulis test + fixture.
- [ ] Dokumentasikan cara menambah kriteria.

## 12. Risiko

- **Skor palsu.** Wajib metode + bukti; `Uncertain` adalah jawaban valid.
- **Loop tak berujung.** Batas attempts + improvement + waktu.
- **Duplikasi compare.** Gunakan `reference_compare`/`fidelity_guard` yang ada.
- **Koreksi merusak.** Selalu lewat transaksi/checkpoint Fase 5.
