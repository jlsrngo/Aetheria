# FASE 1 — Project Context Engine

> **Pilar:** 9 — Project Context Engine
> **Blueprint:** [`§3 Pilar 9`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#3-pilar-9--project-context-engine) · [`§13 Fase 1`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-1--project-context)
> **Referensi Chickxel:** commit `7e6afe5`
> **Dependensi:** Fase 0
> **Status awal:** ~25%; konteks tersebar di `film_state`, `snapshot`, `project_registry`, belum ada kontrak terpadu

## 1. Tujuan

Memberi AI **fakta proyek yang terverifikasi** sebelum merencanakan atau mengeksekusi:
proyek aktif, scene, komposisi, hierarki, objek, karakter, rig, kamera, timeline,
keyframe, aset, seleksi, status editor, dan error aktif.

Definisi selesai: ada satu kontrak snapshot berversi + retrieval berbasis tugas +
freshness + evidence, dan dipakai oleh runner/planner.

## 2. Ruang lingkup

### In scope

- Kontrak `ProjectContextSnapshot` (JSON, versioned).
- Pengambilan konteks berbasis tugas (`ContextQuery`).
- Revisi/freshness dan invalidasi referensi.
- Evidence: sumber, id, nilai, confidence, revisi.
- Tool `get_project_context` (atau ekuivalen) untuk AI.
- Injeksi ringkasan konteks ke prompt turn.

### Out of scope

- Planner penuh (Fase 3).
- Evaluasi visual (Fase 4).
- Perubahan desain data `film.json` / Universal Motion tanpa kebutuhan snapshot.

## 3. Peta file Aetheria

| File | Peran saat ini | Perubahan yang diusulkan |
|---|---|---|
| `core/aetheria-engine/src/tool/film_state.rs` | status scene dari file | jadikan sumber scene progress snapshot |
| `core/aetheria-engine/src/tool/snapshot.rs` | snapshot file/rollback | tambahkan metadata revisi workspace |
| `core/aetheria-engine/src/studio/film_inspector.rs` | inspeksi film | sumber hierarchy/scene/composition |
| `core/aetheria-engine/src/studio/project_registry.rs` | proyek aktif | sumber project identity |
| `core/aetheria-engine/src/studio/rig_studio.rs`, `core/aetheria-rig/` | data rig | sumber skeleton/bone/controller (read-only) |
| `core/aetheria-engine/src/session/agent_turn/context.rs` | rakit system prompt | sisipkan blok snapshot ringkas |
| `core/aetheria-engine/src/session/agent_turn/runner.rs` | loop turn | muat snapshot di awal turn, validasi sebelum tool |
| `core/aetheria-engine/src/tool/catalog.rs`, `tool/mod.rs` | registrasi tool | daftarkan tool konteks |
| **BARU** `core/aetheria-engine/src/session/agent_turn/project_context.rs` | — | kontrak + builder + retrieval + freshness |
| **BARU** `core/aetheria-engine/src/tool/project_context.rs` | — | schema & eksekusi tool konteks |

## 4. Referensi Chickxel

| Path | Fungsi | Permalink |
|---|---|---|
| `src/Chickxel.App/Ai/PixelTools.cs` | `get_document` mengembalikan snapshot dokumen nyata | [L92–L108](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/PixelTools.cs#L92-L108), [L647–L742](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/PixelTools.cs#L647-L742) |
| `src/Chickxel.Core/AiDraw/AiDrawStyle.cs` | memilih referensi berdasarkan kind/size/text | [L6–L37](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/AiDraw/AiDrawStyle.cs#L6-L37) |
| `tests/Chickxel.Core.Tests/AiDrawTests.cs` | perilaku sebagai spesifikasi | [L46–L80](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/AiDrawTests.cs#L46-L80) |

## 5. Pola Chickxel: snapshot dokumen

**Sumber:** [`PixelTools.cs` L647–L742](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/PixelTools.cs#L647-L742)

```csharp
private JsonObject GetDocument()
{
    var ctx = Ctx;
    var doc = new JsonObject();
    if (ctx.Project is not { } p)
    {
        doc["open"] = false;
        doc["message"] = UiStrings.S_PixelTools_GetDocument_AF683C7E03;
    }
    else
    {
        doc["open"] = true;
        doc["path"] = p.Path;
        doc["name"] = p.DisplayName;
        if (p.Path is null) doc["tempTitle"] = p.TempTitle;
        doc["width"] = p.Width;
        doc["height"] = p.Height;
        var frames = new JsonArray();
        for (int i = 0; i < p.Frames.Count; i++)
        {
            var f = p.Frames[i];
            frames.Add(new JsonObject { ["index"] = i, ["durationMs"] = f.DurationMs, ["name"] = f.Name });
        }
        doc["frames"] = frames;
        var layers = new JsonArray();
        for (int i = 0; i < p.Layers.Count; i++)
        {
            var l = p.Layers[i];
            var o = new JsonObject
            {
                ["index"] = i, ["name"] = l.Name, ["kind"] = KindName(l.Kind),
                ["visible"] = l.Visible, ["locked"] = p.IsLayerLocked(i), ["opacity"] = (int)l.Opacity,
            };
            if (l.Parent is { } parent) o["parent"] = p.IndexOf(parent);
            if (p.HasChildren(l))
            {
                o["children"] = new JsonArray([.. p.ChildrenOf(l).Select(c => (JsonNode)p.IndexOf(c))]);
                o["collapsed"] = l.Collapsed;
            }
            // ... part/skin/effect/link/pivot ...
            layers.Add(o);
        }
        doc["layers"] = layers;
        doc["canvasPivot"] = CanvasPivotJson(p, ctx.CurrentFrame);
        // ... tags ...
        doc["current"] = new JsonObject { ["frame"] = ctx.CurrentFrame, ["layer"] = ctx.CurrentLayer };
        if (CallScope is { } scope)
            doc["editScope"] = ReferenceEquals(scope.Project, p)
                ? new JsonObject { ["file"] = p.Path ?? p.DisplayName, ["note"] = "Only this open document may be changed; ..." }
                : new JsonObject { ["note"] = "Read-only: the document open when this turn started is no longer open." };
        doc["dirty"] = p.IsDirty;
        var sel = ctx.Selection;
        doc["selection"] = sel.HasSelection
            ? new JsonObject
            {
                ["x"] = sel.Bounds.X, ["y"] = sel.Bounds.Y, ["width"] = sel.Bounds.Width, ["height"] = sel.Bounds.Height,
                ["shape"] = sel.IsRectangle ? "rectangle" : "mask",
                ["pixels"] = sel.Region.Count,
            }
            : null;
    }
    doc["primary"] = ctx.Primary.ToHex();
    doc["secondary"] = ctx.Secondary.ToHex();
    // palette hanya saat palette-lock aktif
    doc["currentFolder"] = _host.CurrentFolder;
    return TextResult(doc.ToJsonString(JsonOptions));
}
```

Poin yang wajib ditiru:

1. **Tidak ada proyek = jawaban eksplisit** (`open: false`), bukan error samar.
2. **Proyek baru tanpa path** tetap punya identitas (`tempTitle`).
3. **Hierarki layer** memakai index parent/children, bukan tebakan nama.
4. **`locked` diwarisi** dari ancestor.
5. **`editScope`** membatasi perubahan ke dokumen yang dibuka saat turn dimulai.
6. **`dirty`, `selection`, `current`** adalah status editor nyata.
7. **Palet hanya dikirim saat relevan** (palette-lock), untuk menghindari bias.

## 6. Desain Aetheria

### 6.1 Kontrak snapshot

```rust
// core/aetheria-engine/src/session/agent_turn/project_context.rs

pub const PROJECT_CONTEXT_SCHEMA: &str = "aetheria.project-context/v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectContextSnapshot {
    pub schema: String,                 // PROJECT_CONTEXT_SCHEMA
    pub revision: u64,                  // naik setiap ada perubahan relevan
    pub captured_at_ms: u64,
    pub project: ProjectIdentity,
    pub active: ActiveEditorState,
    pub scenes: Vec<SceneContext>,
    pub rigs: Vec<RigContext>,
    pub timeline: TimelineContext,
    pub assets: Vec<AssetContext>,
    pub references: ReferenceContextSummary,
    pub diagnostics: Vec<ContextDiagnostic>,
    pub evidence: Vec<ContextEvidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContextEvidence {
    pub fact: String,          // "scene.main.object.hero.position"
    pub source: String,        // "film.json" | "rig/scene.json" | "editor"
    pub object_id: Option<String>,
    pub value: serde_json::Value,
    pub confidence: EvidenceConfidence, // Verified | Derived | Unknown
    pub revision: u64,
}
```

### 6.2 Retrieval berbasis tugas

Jangan kirim seluruh snapshot. Buat query yang memilih bagian relevan:

```rust
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextQuery {
    pub domains: Vec<ContextDomain>,   // Scene, Rig, Camera, Timeline, Assets, References, Diagnostics
    pub entity_ids: Vec<String>,
    pub prompt_keywords: Vec<String>,
    pub max_tokens: Option<usize>,
}

pub fn retrieve_context(
    snapshot: &ProjectContextSnapshot,
    query: &ContextQuery,
) -> ProjectContextSlice;
```

Aturan:

- Permintaan karakter/animasi → `Rig`, `Timeline`, `Scene`.
- Permintaan kamera → `Camera`, `Scene`, `Timeline`.
- Permintaan objek/interaksi → `Scene`, `Assets`, `Rig` (attachment).
- Permintaan motion graphics → `Scene`, `Timeline`, `Assets`.
- `Diagnostics` selalu disertakan jika ada error/warning.

### 6.3 Freshness

```rust
pub trait ContextRevisionSource {
    fn revision(&self) -> u64;
}

pub enum ContextFreshness {
    Fresh,
    Stale { expected: u64, actual: u64 },
    InvalidReference { fact: String, id: String },
}
```

Wajib:

- Naikkan `revision` saat film/rig/reference/selection berubah.
- Validasi ulang sebelum tool mutasi dijalankan.
- Jika stale: minta snapshot ulang, jangan pakai cache.
- Jika referensi objek hilang: laporkan `InvalidReference`, jangan menebak.

### 6.4 Tool

```json
{
  "name": "get_project_context",
  "description": "Return the verified project context snapshot (or a task-specific slice). Call before planning or mutating.",
  "parameters": {
    "type": "object",
    "properties": {
      "domains": { "type": "array", "items": { "type": "string" } },
      "entityIds": { "type": "array", "items": { "type": "string" } },
      "maxTokens": { "type": "integer" }
    }
  }
}
```

### 6.5 Injeksi ke prompt

Di `context.rs` / `runner.rs`, tambahkan blok ringkas:

```text
<project_context schema="aetheria.project-context/v1" revision="42">
  project: ...
  active: scene=..., composition=..., selection=...
  scenes: [...]
  diagnostics: [...]
</project_context>
```

Jangan menaruh seluruh JSON di system prompt. Simpan snapshot di state turn; prompt
hanya memuat ringkasan + pointer ke tool.

## 7. Deliverable

- `project_context.rs` dengan kontrak + builder + retrieval + freshness.
- `tool/project_context.rs` + registrasi di `catalog.rs`/`mod.rs`.
- Injeksi ringkasan di `session/agent_turn/context.rs`.
- Unit test kontrak & retrieval.
- Integration test: snapshot berubah setelah edit file → revision naik.
- Dokumentasi singkat kontrak di `docs/architecture/` bila perlu.

## 8. Acceptance criteria

- [ ] AI bisa menyebut objek/scene/rig yang ada tanpa menebak.
- [ ] AI bisa membedakan kapabilitas tersedia vs tidak (mis. rig tanpa controller).
- [ ] Aset hilang / referensi tidak valid terdeteksi sebelum eksekusi.
- [ ] Snapshot berubah saat proyek berubah (revision + test).
- [ ] Retrieval hanya mengirim domain relevan (test ukuran/isi).
- [ ] Ada bukti `source` untuk setiap fakta penting.
- [ ] Tidak ada regresi pada tool/film yang sudah ada.

## 9. Failure cases

| Kasus | Perilaku yang benar |
|---|---|
| Tidak ada proyek aktif | `open=false` + pesan, bukan panic |
| File film hilang | diagnostic `missingAsset`, snapshot tetap valid |
| `film.json` korup | diagnostic parse error, jangan mengarang scene |
| Rig tanpa skeleton | `rig.available=false`, capabilities kosong |
| Referensi objek hilang | `InvalidReference`, blokir operasi yang membutuhkannya |
| Snapshot stale saat tool dipanggil | refresh sekali; jika masih stale, tolak dengan pesan |
| Workspace berubah di tengah turn | naikkan revision, tandai konteks lama |

## 10. Rencana pengujian

- **Unit:** serialisasi/deserialisasi snapshot; retrieval per domain; freshness transitions.
- **Integration:** buat film fixture → snapshot → ubah `script/scene1.js` → revision naik.
- **Failure:** file hilang/korup → diagnostic, bukan panic.
- **Prompt:** snapshot ringkas masuk prompt; tidak melebihi budget.
- **Regression:** tool lama tetap menemukan workspace/proyek.

## 11. Checklist eksekusi

- [ ] Petakan sumber data nyata untuk setiap field snapshot.
- [ ] Tentukan revision source (file mtime/hash/editor event).
- [ ] Implementasikan kontrak + builder.
- [ ] Implementasikan retrieval + budget.
- [ ] Implementasikan freshness + invalid reference.
- [ ] Daftarkan tool + schema.
- [ ] Sisipkan ringkasan ke prompt turn.
- [ ] Tulis test unit/integration/failure.
- [ ] Ukur ukuran snapshot vs slice.
- [ ] Dokumentasikan kontrak dan contoh output.

## 12. Risiko

- **Snapshot terlalu besar.** Selalu sediakan slice; ukur token.
- **Revision palsu.** Jangan naikkan pada perubahan yang tidak relevan (mis. cursor).
- **Duplikasi dengan `film_state`.** Jadikan `film_state` sumber, snapshot hanya agregator.
- **Konteks rahasia/berlebihan.** Jangan masukkan isi file penuh; gunakan metadata + path.
