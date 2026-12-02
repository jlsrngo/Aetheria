# FASE 2 — Instruksi, Skill, dan Kapabilitas Tool

> **Pilar:** 10 — AI Instruction & Skill System · 12 — Dynamic Tool Capability System
> **Blueprint:** [`§4 Pilar 10`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#4-pilar-10--ai-instruction--skill-system) · [`§6 Pilar 12`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#6-pilar-12--dynamic-tool-capability-system) · [`§13 Fase 2`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-2--instruksi-dan-kapabilitas)
> **Referensi Chickxel:** commit `7e6afe5`
> **Dependensi:** Fase 0; Fase 1 untuk konteks yang dipakai skill
> **Status awal:** ~30% (skill) dan ~35% (tool capability)

## 1. Tujuan

Menyediakan instruksi domain yang **modular, dapat dikombinasikan, dan dipilih
dinamis**, serta katalog tool yang **machine-readable** dengan validasi, izin,
kontrak hasil, dan audit.

Definisi selesai:

- Skill punya manifest lengkap dan dipilih berdasarkan intent + kapabilitas proyek.
- Tool punya metadata katalog (domain, input/output, izin, precondition, side effect,
  error, reversible).
- Validasi menolak operasi tidak valid **sebelum** eksekusi.
- Hasil tool selalu terstruktur dan jujur (`ok=false` bila gagal).
- Izin/scope ditegakkan dan dapat diaudit.

## 2. Ruang lingkup

### In scope

- Skill manifest + registry + pemilihan dinamis.
- Instruksi domain (character animation, object animation, camera, motion graphics,
  VFX, scene composition).
- Katalog tool + capability discovery.
- Validasi parameter/entitas/precondition/permission.
- Kontrak hasil tool + retryability.
- Audit log eksekusi tool.

### Out of scope

- Planner/DAG penuh (Fase 3).
- Evaluasi visual (Fase 4).
- Perubahan format `film.json`/Universal Motion kecuali metadata tool.

## 3. Peta file Aetheria

| File | Peran | Perubahan |
|---|---|---|
| `core/aetheria-engine/src/tool/skill_registry.rs` | registry plugin/skill | tambah manifest skill domain + validasi |
| `core/aetheria-engine/src/tool/skill_manager.rs` | install/list/toggle plugin | pastikan skill aktif ikut katalog |
| `core/aetheria-engine/src/tool/skill_inspector.rs` | inspeksi skill | tampilkan manifest + konflik |
| `core/aetheria-engine/src/session/agent_turn/context.rs` | rakit prompt | pilih skill berdasarkan turn + kapabilitas |
| `core/aetheria-engine/src/session/agent_turn/dynamic_context.rs` | filter/cap skill | tambah ranking relevansi |
| `core/aetheria-engine/src/tool/catalog.rs` | daftar tool | metadata katalog lengkap |
| `core/aetheria-engine/src/tool/profiles.rs` | profil/scope | petakan permission ke scope |
| `core/aetheria-engine/src/tool/tool_input_repair.rs` | repair input | jangan menutupi error validasi |
| `core/aetheria-engine/src/tool/mod.rs` | dispatch | validasi sebelum eksekusi + audit |
| **BARU** `core/aetheria-engine/src/tool/capability.rs` | — | `ToolCapability`, `ToolResult`, `ToolAudit` |

## 4. Referensi Chickxel

| Path | Fungsi | Permalink |
|---|---|---|
| `src/Chickxel.App/Ai/AiAssist.cs` | grup tool yang bisa dimatikan + guide domain + compose | [L10–L136](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiAssist.cs#L10-L136), [L142–L281](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiAssist.cs#L142-L281) |
| `src/Chickxel.App/Ai/AiCli.cs` | system prompt + aturan izin/konteks | [L32–L123](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiCli.cs#L32-L123) |
| `src/Chickxel.App/Ai/McpServer.cs` | `tools/list`, `tools/call`, scope token | [L576–L671](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/McpServer.cs#L576-L671) |
| `src/Chickxel.App/Ai/PixelTools.cs` | schema tool + deskripsi perilaku | [L92–L160](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/PixelTools.cs#L92-L160) |
| `src/Chickxel.App/Ai/McpBridge.cs` | konfigurasi client MCP | [L35–L58](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/McpBridge.cs#L35-L58) |

## 5. Pola Chickxel

### 5.1 Grup tool yang bisa dimatikan

**Sumber:** [`AiAssist.cs` L10–L75](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiAssist.cs#L10-L75)

```csharp
public enum AiToolGroup
{
    Frames,
    Layers,
    Skins,
    Effects,
    ScriptEffects,
    References,
    FolderImages,
    Canvas,
    Tilemap,
    Palette,
    Documents,
    OpenFile,
    Generate,
    Ask,
}

public static IReadOnlyList<string> ToolsOf(AiToolGroup g) => g switch
{
    AiToolGroup.Frames => ["add_frame", "delete_frame", "set_frame_duration", "add_tag", "link_cels", "unlink_cels", "set_link_color"],
    AiToolGroup.Layers => ["add_layer", "set_layer", "add_empty_layer", "add_part", "set_part", "move_layer", "delete_layer"],
    AiToolGroup.References => ["search_references", "get_reference", "get_style_rules", "add_reference", "set_reference_info"],
    // ...
    _ => ["ask_user"],
};

public static AiToolGroup? Of(string tool) => ToolGroup.TryGetValue(tool, out var g) ? g : null;
```

Poin:

- Tool selalu aktif (mis. baca dokumen, gambar piksel) tidak masuk grup.
- Grup memetakan **nama tool MCP** ke domain.
- Scope menentukan grup mana yang boleh dimatikan.

### 5.2 Instruksi domain yang dapat dikombinasikan

**Sumber:** [`AiAssist.cs` L199–L281](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiAssist.cs#L199-L281)

```csharp
public static string DefaultText(AiGuide g) => g switch
{
    AiGuide.Basics =>
        """
        - Before drawing, turn the user's words AND any attached images into concrete visual criteria: ...
        - Plan the whole composition and shared canvas coordinates before splitting a character into part layers; ...
        - Before drawing a new sprite or animation, call get_style_rules once per conversation and search_references ...
        - After each substantial drawing pass, call get_image WITHOUT `layer`, compare the full composite ...
        """,
    AiGuide.Motion =>
        """
        - Choose the frame count by motion unless the user gave one: idle 4, walk 6-8, run 6-8, attack 4-6, ...
        - Draw the key poses (contact/extreme poses) first, then the breakdowns. ...
        - Keep the character's volume, palette, outline and pixel size identical in every frame. ...
        """,
    // Character, Object, Background, Inbetween, Cleanup, Folder
};

public static string Compose(AiAssistSettings settings, IReadOnlyDictionary<string, string> custom, McpScope scope)
{
    var sb = new StringBuilder();
    var off = AiToolGroups.All.Where(g => AiToolGroups.AppliesTo(g, scope) && !settings.ToolOn(g)).ToList();
    if (off.Count > 0)
        sb.Append("- The user turned off these tools in Chickxel: ")
          .Append(string.Join("; ", off.Select(g => AiToolGroups.ModelName(g) + " (" + string.Join(", ", AiToolGroups.ToolsOf(g)) + ")")))
          .AppendLine(". Calls to them are refused; do not plan around them, and tell the user briefly if the request needs one.");
    var guides = All.Where(g => settings.GuideOn(g) && (NeedsTools(g) is not { } need || settings.ToolOn(need))).ToList();
    // ... append only relevant guides ...
}
```

Poin:

- Instruksi dipilih per tugas; beberapa guide boleh aktif sekaligus.
- Guide yang membutuhkan tool mati otomatis tidak dimuat.
- Prompt memberi tahu tool yang dimatikan agar model tidak merencanakan jalan buntu.

### 5.3 Scope dan penolakan tool

**Sumber:** [`McpServer.cs` L606–L671](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/McpServer.cs#L606-L671)

```csharp
case "tools/list":
    var tools = _tools.ListTools();
    foreach (var tool in tools.ToList())
        if (AsString(tool?["name"]) is not { } listed || !Allows(scope, listed)) tools.Remove(tool);
    if (scope == McpScope.External) PixelTools.AdaptForExternal(tools);
    return Result(id, new JsonObject { ["tools"] = tools });

case "tools/call":
    var name = AsString(parameters?["name"]);
    if (string.IsNullOrEmpty(name)) return ErrorResponse(id, -32602, "Invalid params: tool name is required");
    if (parameters!["arguments"] is { } argNode && argNode is not JsonObject)
        return ErrorResponse(id, -32602, "Invalid params: arguments must be an object");
    var arguments = parameters["arguments"] as JsonObject;
    return Result(id, await CallToolAsync(name, arguments, null, scope, CancellationToken.None).ConfigureAwait(false));
```

```csharp
private async Task<JsonObject> CallToolAsync(string name, JsonObject? arguments, Action<string>? progress, McpScope scope, CancellationToken ct)
{
    if (!Allows(scope, name))
        return new JsonObject
        {
            ["content"] = new JsonArray(new JsonObject { ["type"] = "text", ["text"] = ... }),
            ["isError"] = true,
        };
    // ... invoke on UI thread, convert exception to isError ...
}
```

Poin:

- `tools/list` **menyaring** berdasarkan scope, bukan hanya menyembunyikan di UI.
- `tools/call` menolak tool di luar scope dengan error terstruktur.
- Exception tidak boleh menjadi "sukses"; selalu `isError=true`.

## 6. Desain Aetheria

### 6.1 Manifest skill

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillManifest {
    pub id: String,                    // "character-animation/locomotion"
    pub name: String,
    pub description: String,
    pub domain: SkillDomain,           // Character, Object, Camera, MotionGraphics, Vfx, Composition
    pub requires_context: Vec<String>,
    pub tools: Vec<String>,
    pub constraints: Vec<String>,
    pub planning_guidelines: Vec<String>,
    pub output_contract: String,
    pub validation_rules: Vec<String>,
    pub failure_conditions: Vec<String>,
    pub version: u32,
}
```

Pemilihan:

```rust
pub struct SkillSelection {
    pub selected: Vec<SkillManifest>,
    pub rejected: Vec<(String, String)>, // id, alasan
}

pub fn select_skills(
    prompt: &str,
    context: &ProjectContextSlice,
    available_tools: &[ToolCapability],
) -> SkillSelection;
```

Aturan:

- Pilih berdasarkan domain + intent + tool yang tersedia.
- Jangan memuat skill yang `tools`-nya tidak tersedia.
- Skill tidak boleh menambah izin; hanya memakai tool yang sudah diizinkan.
- Beberapa skill boleh digabung; konflik eksplisit harus dilaporkan.

### 6.2 Metadata tool

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCapability {
    pub id: String,
    pub name: String,
    pub description: String,
    pub domain: ToolDomain,
    pub input_schema: serde_json::Value,
    pub output_schema: serde_json::Value,
    pub required_permissions: Vec<Permission>,
    pub preconditions: Vec<Precondition>,
    pub side_effects: Vec<SideEffect>,
    pub error_conditions: Vec<String>,
    pub reversible: bool,
    pub cancellable: bool,
}
```

### 6.3 Validasi sebelum eksekusi

```rust
pub enum ToolValidationError {
    MissingParam(String),
    InvalidType { field: String, expected: String },
    OutOfRange { field: String, min: f64, max: f64 },
    UnknownEntity { kind: String, id: String },
    PreconditionFailed(String),
    PermissionDenied(String),
    DomainMismatch(String),
}

pub fn validate_tool_call(
    capability: &ToolCapability,
    args: &serde_json::Value,
    context: &ProjectContextSnapshot,
    scope: McpScope,
) -> Result<(), ToolValidationError>;
```

### 6.4 Kontrak hasil

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub ok: bool,
    pub operation_id: String,
    pub tool: String,
    pub changed: Vec<ChangeRecord>,
    pub output: serde_json::Value,
    pub warnings: Vec<String>,
    pub error: Option<ToolErrorInfo>,
    pub retryable: bool,
    pub project_revision: u64,
}
```

Larangan: `ok=true` jika operasi internal gagal. `changed` harus berisi perubahan
nyata (path/entity/field), bukan ringkasan kosong.

### 6.5 Permission → scope

Aetheria sudah punya `McpScope::{ReadOnly, StudioAuthor, StudioRender}`. Petakan:

| Permission | ReadOnly | StudioAuthor | StudioRender |
|---|:---:|:---:|:---:|
| read project/asset | ✅ | ✅ | ✅ |
| modify scene/animation/camera | ❌ | ✅ | ✅ |
| render/export | ❌ | ❌ | ✅ |
| destructive/delete | ❌ | ⚠️ butuh konfirmasi | ⚠️ butuh konfirmasi |
| shell/network | ❌ | ❌ | ❌ |

Jangan membuat sistem izin paralel; perluas `profiles.rs`.

### 6.6 Audit

Setiap `tools/call` menulis record:

```rust
pub struct ToolAudit {
    pub timestamp_ms: u64,
    pub turn_id: String,
    pub tool: String,
    pub scope: McpScope,
    pub ok: bool,
    pub duration_ms: u64,
    pub project_revision_before: u64,
    pub project_revision_after: u64,
    pub error: Option<String>,
}
```

## 7. Deliverable

- Manifest skill domain + registry + selector.
- Metadata katalog tool untuk tool yang relevan (minimal film/rig/reference/render).
- Validator + permission check yang dipanggil dispatch.
- `ToolResult` terstruktur untuk tool baru; adapter untuk tool lama.
- Audit log tool.
- Test: skill selection, validasi, permission, result contract.

## 8. Acceptance criteria

- [ ] AI bisa menemukan tool yang tersedia via katalog/`tools/list`.
- [ ] Skill dipilih dinamis; skill tidak relevan tidak dimuat.
- [ ] Skill bisa dikombinasikan untuk permintaan kompleks.
- [ ] Operasi tidak valid ditolak sebelum eksekusi (test per kategori error).
- [ ] Permission/scope ditegakkan di `tools/list` **dan** `tools/call`.
- [ ] Hasil tool machine-readable dan jujur.
- [ ] Setiap eksekusi bisa diaudit (turn, tool, scope, revisi, durasi).
- [ ] Tidak ada skill yang melewati validasi runtime.

## 9. Failure cases

| Kasus | Perilaku benar |
|---|---|
| Tool tidak ada | error `UnknownTool`, bukan panic |
| Param wajib hilang | `MissingParam` + nama field |
| Tipe salah | `InvalidType`, jangan auto-coerce diam-diam |
| Entitas tidak ada | `UnknownEntity` + id |
| Scope melarang | `PermissionDenied`, tool tidak dijalankan |
| Precondition gagal | `PreconditionFailed` + langkah perbaikan |
| Skill butuh tool mati | skill tidak dipilih / dilaporkan |
| Tool sukses parsial | `ok=false` + `changed` + warning |
| Error internal | `ok=false`, retryable sesuai jenis |

## 10. Rencana pengujian

- **Unit:** manifest validation; selector relevance; validator per error; permission matrix.
- **Contract:** setiap tool baru mengembalikan `ToolResult` valid.
- **Integration:** prompt turn memuat skill yang dipilih; `tools/list` menyaring scope.
- **Failure:** semua baris tabel §9 punya test.
- **Audit:** record tertulis dan bisa dibaca ulang.
- **Regression:** tool lama tetap berfungsi; tidak ada perubahan schema yang memecah client.

## 11. Checklist eksekusi

- [ ] Definisikan `SkillDomain`, `ToolDomain`, `Permission`.
- [ ] Tulis manifest skill untuk 6 kategori blueprint.
- [ ] Implementasikan selector + alasan penolakan.
- [ ] Lengkapi metadata tool prioritas.
- [ ] Implementasikan validator + permission check di dispatch.
- [ ] Implementasikan `ToolResult` + adapter tool lama.
- [ ] Implementasikan audit log.
- [ ] Hubungkan ke prompt turn (hanya skill relevan).
- [ ] Tulis test unit/contract/integration/failure.
- [ ] Dokumentasikan cara menambah skill/tool.

## 12. Risiko

- **Prompt membengkak.** Pilih skill, jangan muat semua; ukur token.
- **Metadata tool duplikat schema.** Gunakan satu sumber (katalog) dan turunkan schema.
- **Validasi terlalu ketat.** Sediakan `tool_input_repair` hanya untuk format, bukan
  untuk melanggar izin/precondition.
- **Skill menjadi hardcode planner.** Skill memberi panduan; planner (Fase 3) tetap
  memutuskan urutan.
