# FASE 6 — Pengetahuan Visual dan Pustaka Referensi

> **Pilar:** 15 — Visual Knowledge & Reference Library
> **Blueprint:** [`§9 Pilar 15`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#9-pilar-15--pengetahuan-visual--pustaka-referensi) · [`§13 Fase 6`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-6--pengetahuan-visual)
> **Referensi Chickxel:** commit `7e6afe5`
> **Dependensi:** Fase 1 (konteks), Fase 2 (tool catalog); dipakai Fase 3/4
> **Status awal:** ~55%; `visual_search` + `reference_management` ada, metadata/retrieval masih minim

## 1. Tujuan

Memperluas pencarian referensi menjadi **pengetahuan visual yang dapat dipakai ulang**
untuk perencanaan dan evaluasi, tanpa mengganti infrastruktur yang sudah ada.

Definisi selesai: metadata referensi konsisten, retrieval multi-strategi (teks,
filter, siluet, palet, gerakan), dan planner bisa memakai hasilnya tanpa menimpa
instruksi pengguna.

## 2. Ruang lingkup

### In scope

- Tipe referensi (character, pose, motion, camera, composition, style, effect,
  transition, motion graphics, asset).
- Metadata lengkap + sumber + anotasi.
- Retrieval: teks/BM25, filter, visual hash, siluet, palet, gerakan.
- Integrasi planner + evaluation.
- Kompatibilitas dengan library yang ada (`.aetheria/reference-library.json`).

### Out of scope

- Mengganti `visual_hash.rs`/BM25 tanpa bukti.
- Menyimpan gambar besar di prompt.
- Mengubah format `ref/` yang sudah dipakai renderer.

## 3. Peta file Aetheria

| File | Peran | Perubahan |
|---|---|---|
| `core/aetheria-engine/src/tool/reference_management.rs` | index library + add/get/style | perluas metadata + search |
| `core/aetheria-engine/src/tool/visual_search.rs` | cari frame/aset mirip | tambah filter metadata + skor gabungan |
| `core/aetheria-engine/src/studio/visual_hash.rs` | hash siluet/palet | jadikan sumber signature |
| `core/aetheria-engine/src/tool/ref_extractor.rs` | ekstraksi ref | isi metadata hasil ekstraksi |
| `core/aetheria-engine/src/tool/ref_filmstrip.rs` | baca filmstrip | metadata frame/motion |
| `core/aetheria-engine/src/tool/ref_probe.rs` | probe frame/region | anotasi visual |
| `core/aetheria-engine/src/session/agent_turn/command_resolvers.rs` | resolver referensi | integrasi pencarian ke prompt |
| **BARU** `core/aetheria-engine/src/tool/reference_search.rs` | — | query terpadu + ranking |

## 4. Referensi Chickxel

| Path | Fungsi | Permalink |
|---|---|---|
| `src/Chickxel.Core/References/ReferenceItem.cs` | schema metadata + kinds + hash/palette/silhouette | [L6–L122](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/References/ReferenceItem.cs#L6-L122) |
| `src/Chickxel.Core/References/ReferenceSearch.cs` | query + filter + ranking teks/similarity | [L5–L131](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/References/ReferenceSearch.cs#L5-L131) |
| `src/Chickxel.Core/References/ReferenceAnalysis.cs` | statistik + siluet + palet + similarity | [L8–L168](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/References/ReferenceAnalysis.cs#L8-L168) |
| `src/Chickxel.App/Ai/PixelTools.References.cs` | schema tool referensi | [L27–L92](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/PixelTools.References.cs#L27-L92) |
| `tests/Chickxel.Core.Tests/ReferenceLibraryTests.cs` | test metadata/search/similarity | [L54–L345](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/ReferenceLibraryTests.cs#L54-L345) |

## 5. Pola Chickxel

### 5.1 Metadata yang dihitung, bukan dikarang

**Sumber:** [`ReferenceItem.cs` L40–L106](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/References/ReferenceItem.cs#L40-L106)

```csharp
public sealed class ReferenceItem
{
    public string Id { get; set; } = "";
    public string Type { get; set; } = ReferenceTypes.Image;
    public string Hash { get; set; } = "";
    public long FileSize { get; set; }
    public DateTime FileTimeUtc { get; set; }
    public string Title { get; set; } = "";
    public string Description { get; set; } = "";
    public List<string> Tags { get; set; } = new();
    public string Kind { get; set; } = ReferenceKinds.Other;
    public int Width { get; set; }
    public int Height { get; set; }
    public int Frames { get; set; }
    public int Colors { get; set; }
    public List<string> Palette { get; set; } = new();
    public string Silhouette { get; set; } = "";
    public double Aspect { get; set; } = 1;
    public DateTime AddedUtc { get; set; }
    public DateTime UpdatedUtc { get; set; }
    public string CaptionedBy { get; set; } = CaptionSources.None;

    internal void ApplyStats(ReferenceStats s)
    {
        Width = s.Width;
        Height = s.Height;
        Frames = s.Frames;
        Colors = s.Colors;
        Palette = [.. s.Palette.Select(c => c.ToHex())];
        Silhouette = s.Silhouette.ToHex();
        Aspect = s.Silhouette.Aspect;
    }
}
```

Poin:

- `Hash` = SHA-256 konten (deteksi perubahan).
- `FileSize` + `FileTimeUtc` = hindari re-read.
- Statistik gambar diisi otomatis dari file.
- Judul/deskripsi/tag/kind boleh diedit user/AI (`CaptionedBy`).

### 5.2 Query + ranking

**Sumber:** [`ReferenceSearch.cs` L9–L94](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/References/ReferenceSearch.cs#L9-L94)

```csharp
public sealed class ReferenceQuery
{
    public string? Text { get; init; }
    public string? Kind { get; init; }
    public int? Width { get; init; }
    public int? Height { get; init; }
    public int? MinSide { get; init; }
    public int? MaxSide { get; init; }
    public int? MinFrames { get; init; }
    public int? MaxFrames { get; init; }
    public int? MaxColors { get; init; }
    public ReferenceSignature? SimilarTo { get; init; }
    public string? ExcludeId { get; init; }
    public bool IncludeImages { get; init; } = true;
    public bool IncludeNotes { get; init; } = true;
    public bool IncludeRules { get; init; } = true;
    public int Limit { get; init; } = 5;
}

public IReadOnlyList<ReferenceHit> Search(ReferenceQuery q)
{
    // ... filter kandidat ...
    double? similarity = q.SimilarTo is { } s && item.IsImage
        ? ReferenceAnalysis.Similarity(s, ReferenceSignature.Of(item))
        : null;
    // teks: score = t.Score / top; jika ada similarity: 0.65*text + 0.35*sim
    // tanpa teks: score = similarity ?? 0
    // urut: Score desc, BuiltIn, UpdatedUtc desc, Id
}
```

Poin:

- Teks dan similarity **digabung berbobot** (65:35), bukan saling menimpa.
- Filter gambar membuat notes/rules keluar dari hasil.
- `ExcludeId` mencegah referensi membandingkan dirinya sendiri.
- Urutan deterministik (score, built-in, updated, id).

### 5.3 Schema tool referensi

**Sumber:** [`PixelTools.References.cs` L29–L60](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/PixelTools.References.cs#L29-L60)

```csharp
yield return Tool("search_references",
    "Search the user's local reference library: built-in example sprites, references the user saved, technique notes, ... " +
    "Returns JSON: `references` (images: id, title, description, tags, kind, width, height, frames, colors, palette, score 0-1, builtIn), ...",
    new JsonObject
    {
        ["query"] = Str("Words to search in titles, tags, descriptions, file names and note text ..."),
        ["kind"] = Enum("Only images of this kind.", KindValues),
        ["width"] = Int("Only images exactly this wide (px).", 1),
        ["height"] = Int("Only images exactly this tall (px).", 1),
        ["max_colors"] = Int("Only images with at most this many distinct colors.", 1),
        ["min_frames"] = Int("Only images with at least this many frames (2 = animations).", 1),
        ["similar_to_canvas"] = Bool("Rank images by palette and silhouette similarity to the current canvas ..."),
        ["similar_to"] = Str("Rank images by similarity to this reference id instead ..."),
        ["limit"] = Int("Maximum number of references/notes (default 5).", 1, 20),
    });
```

## 6. Desain Aetheria

### 6.1 Perluas index yang ada

`reference_management.rs` saat ini menyimpan `id, name, path, notes, tags` di
`.aetheria/reference-library.json`. Tambahkan field backward-compatible:

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceRecord {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,

    // baru, default agar file lama tetap terbaca
    #[serde(default)]
    pub kind: ReferenceKind,
    #[serde(default)]
    pub source: ReferenceSource,
    #[serde(default)]
    pub domain: ReferenceDomain,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub frames: u32,
    #[serde(default)]
    pub colors: u32,
    #[serde(default)]
    pub palette: Vec<String>,
    #[serde(default)]
    pub silhouette: String,
    #[serde(default)]
    pub aspect: f64,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub motion: Option<MotionSignature>,
    #[serde(default)]
    pub annotations: Vec<ReferenceAnnotation>,
    #[serde(default)]
    pub related_assets: Vec<String>,
}
```

Aturan migrasi:

- File lama tanpa field baru harus tetap terbaca (`#[serde(default)]`).
- `kind` default diturunkan dari nama/path, bukan `Other` buta.
- Jangan menghapus `notes`/`tags` lama.
- Tulis versi index (`schemaVersion`) dan migrasi idempotent.

### 6.2 Query terpadu

```rust
#[derive(Debug, Clone, Default)]
pub struct ReferenceQuery {
    pub text: Option<String>,
    pub kinds: Vec<ReferenceKind>,
    pub domains: Vec<ReferenceDomain>,
    pub min_width: Option<u32>,
    pub max_width: Option<u32>,
    pub min_frames: Option<u32>,
    pub max_colors: Option<u32>,
    pub similar_to: Option<VisualSignature>,
    pub exclude_id: Option<String>,
    pub limit: usize,
}

pub struct ReferenceHit {
    pub record: ReferenceRecord,
    pub text_score: Option<f64>,
    pub visual_score: Option<f64>,
    pub score: f64,
    pub snippet: Option<String>,
}

pub fn search_references(ws: &Path, q: &ReferenceQuery) -> Result<Vec<ReferenceHit>, RefError>;
```

Ranking:

- Teks: BM25 yang sudah ada (jangan ganti).
- Visual: `visual_hash` (siluet 256-bit + palet).
- Gabungan: `0.65 * text + 0.35 * visual` jika keduanya ada.
- Tanpa teks: visual; tanpa keduanya: terbaru.
- Deterministik: score, built-in, updated, id.

### 6.3 Tipe referensi

```rust
pub enum ReferenceKind {
    Character, Pose, Motion, Camera, Composition,
    Style, Effect, Transition, MotionGraphics, Asset, Other,
}
```

Jangan memaksakan semua tipe pada semua domain. Referensi film (motion/camera)
boleh tidak punya palet/siluet; gunakan metadata yang relevan.

### 6.4 Integrasi planner

Planner (Fase 3) meminta referensi hanya jika relevan:

```rust
pub struct ReferenceNeed {
    pub domain: ReferenceDomain,
    pub query: String,
    pub purpose: ReferencePurpose, // Style | Motion | Framing | Transition | Technique
    pub max_results: usize,
}
```

Aturan:

- Referensi memberi **input**, bukan mengganti instruksi eksplisit pengguna.
- Jangan memuat gambar ke prompt kecuali perlu; kirim metadata + path + skor.
- Jika tidak ada referensi yang cocok, katakan; jangan mengarang.
- Referensi yang dipakai harus dicatat di artefak turn.

## 7. Deliverable

- Index schema v2 + migrasi backward-compatible.
- `reference_search.rs` dengan query/ranking terpadu.
- Metadata otomatis (hash, dimensi, frame, palet, siluet).
- Schema tool `search_references`/`get_reference` yang diperluas.
- Integrasi planner + evaluasi.
- Test: migrasi, filter, ranking, similarity, no-result.

## 8. Acceptance criteria

- [ ] Referensi bisa dicari dan dipakai ulang.
- [ ] Hasil retrieval relevan (teks + visual) dan deterministik.
- [ ] Metadata konsisten + tervalidasi.
- [ ] File index lama tetap terbaca.
- [ ] Planner bisa memakai hasil tanpa menimpa instruksi pengguna.
- [ ] Fungsionalitas referensi lama tetap kompatibel.
- [ ] Tidak ada gambar besar yang dikirim tanpa perlu.

## 9. Failure cases

| Kasus | Perilaku benar |
|---|---|
| Index korup | rebuild dari file, laporkan |
| File referensi hilang | tandai stale, jangan hapus metadata diam-diam |
| Hash berubah | re-analisis, update metadata |
| Query kosong | kembalikan terbaru (atau kosong sesuai kontrak) |
| Filter tidak cocok | hasil kosong + alasan, bukan fallback diam-diam |
| Similarity tanpa gambar | `visual_score=None`, bukan 0 yang menyesatkan |
| Referensi duplikat | deteksi hash, pilih satu/merge |
| Path di luar workspace | tolak lewat path guard |

## 10. Rencana pengujian

- **Unit:** migrasi index; filter; ranking teks/visual; similarity.
- **Integration:** add → index → search → get; file berubah → re-analisis.
- **Failure:** setiap baris §9.
- **Regression:** library lama tetap menghasilkan hit yang sama (atau dijelaskan).
- **Performance:** query pada ribuan record tetap wajar.

## 11. Checklist eksekusi

- [ ] Petakan field index lama → baru.
- [ ] Implementasikan migrasi + `schemaVersion`.
- [ ] Implementasikan analisis metadata otomatis.
- [ ] Implementasikan query/ranking terpadu.
- [ ] Perluas schema tool.
- [ ] Integrasikan ke planner/evaluasi.
- [ ] Tulis test unit/integration/failure.
- [ ] Dokumentasikan format index + contoh query.

## 12. Risiko

- **Duplikasi visual_hash.** Gunakan yang ada; jangan buat hash kedua.
- **Ranking tidak stabil.** Tetapkan tie-breaker.
- **Metadata salah.** Hitung dari file, jangan percaya nama saja.
- **Prompt berat.** Kirim metadata + path, bukan base64 penuh.
