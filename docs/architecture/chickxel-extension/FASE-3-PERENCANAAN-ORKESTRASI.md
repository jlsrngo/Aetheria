# FASE 3 — Perencanaan dan Orkestrasi

> **Pilar:** 11 — Agent Planner & Orchestrator
> **Blueprint:** [`§5 Pilar 11`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#5-pilar-11--agent-planner--orchestrator) · [`§13 Fase 3`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-3--perencanaan-dan-orkestrasi)
> **Referensi Chickxel:** commit `7e6afe5`
> **Dependensi:** Fase 1 (konteks), Fase 2 (skill + katalog tool)
> **Status awal:** ~15%; belum ada task plan/DAG/state machine eksplisit

## 1. Tujuan

Mengubah instruksi bahasa alami kompleks menjadi **rencana terstruktur yang dapat
dieksekusi**, dengan intent, dekomposisi, dependency graph, state machine, revisi,
recovery, dan cancellation.

Definisi selesai: setiap turn kompleks menghasilkan `TaskPlan` yang tervalidasi,
dieksekusi sesuai DAG, bisa dipulihkan saat gagal, dan jawaban akhir mencerminkan
eksekusi nyata.

## 2. Ruang lingkup

### In scope

- Representasi intent + ambiguitas.
- Dekomposisi tugas menjadi node.
- Dependency graph (sequential/parallel/conditional/retryable).
- State machine eksekusi.
- Orkestrasi model/tool yang sudah ada.
- Revisi rencana, recovery, cancellation.
- Sinkronisasi status ke UI/tool `tasks`.

### Out of scope

- Menambah model/provider baru.
- Evaluasi visual (Fase 4).
- Transaksi/rollback detail (Fase 5; Fase 3 hanya memanggil checkpoint).

## 3. Peta file Aetheria

| File | Peran | Perubahan |
|---|---|---|
| `core/aetheria-engine/src/session/agent_turn/runner.rs` | loop turn | integrasikan plan executor + state machine |
| `core/aetheria-engine/src/session/agent_turn/turn_finalize.rs` | finalisasi | commit/rollback berdasarkan status plan |
| `core/aetheria-engine/src/session/agent_turn/tool_batch.rs` | eksekusi batch tool | hormati dependency + paralelisme aman |
| `core/aetheria-engine/src/tool/tasks.rs`, `tasks_store.rs` | tool task | jadikan cermin status plan |
| `core/aetheria-engine/src/tool/todo.rs` | todo LLM | jangan jadikan sumber kebenaran |
| `core/aetheria-engine/src/tool/storyboard_planner.rs` | planner film | pola dekomposisi yang bisa dipakai ulang |
| `core/aetheria-engine/src/tool/universal_motion_tool.rs` | eksekusi motion | target node plan |
| **BARU** `core/aetheria-engine/src/session/agent_turn/plan.rs` | — | `Intent`, `TaskPlan`, `TaskNode`, `DependencyGraph` |
| **BARU** `core/aetheria-engine/src/session/agent_turn/plan_executor.rs` | — | state machine + recovery + cancel |

## 4. Referensi Chickxel

| Path | Fungsi | Permalink |
|---|---|---|
| `src/Chickxel.Core/AiDraw/AiDrawPlan.cs` | aksi → key pose → sampling frame | [L7–L107](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/AiDraw/AiDrawPlan.cs#L7-L107), [L113–L163](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/AiDraw/AiDrawPlan.cs#L113-L163) |
| `tests/Chickxel.Core.Tests/AiDrawTests.cs` | test perilaku planner | [L46–L110](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/tests/Chickxel.Core.Tests/AiDrawTests.cs#L46-L110) |
| `src/Chickxel.App/Ai/AiCli.cs` | aturan turn = satu undo step | [L44–L56](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiCli.cs#L44-L56) |

## 5. Pola Chickxel: dekomposisi deterministik

Chickxel tidak memakai LLM untuk menghitung frame; ia memakai **aksi → key pose →
sampling** yang deterministik. Ini contoh dekomposisi yang bisa diuji.

**Sumber:** [`AiDrawPlan.cs` L113–L163](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/AiDraw/AiDrawPlan.cs#L113-L163)

```csharp
public static IReadOnlyList<AiDrawFrame> Plan(string? action, int frameCount, IReadOnlyList<string>? poses)
{
    var given = (poses ?? []).Select(p => (p ?? "").Trim()).ToList();
    if (string.IsNullOrWhiteSpace(action)) return [new AiDrawFrame(0, 1, given.FirstOrDefault(p => p.Length > 0) ?? "")];
    action = action.Trim().ToLowerInvariant();
    int n = Math.Clamp(frameCount, AiDrawSettings.MinFrames, AiDrawSettings.MaxFrames);
    var keys = AiDrawActions.KeyPoses(action);
    bool loop = AiDrawActions.Loops(action) || (keys.Count == 0 && action != AiDrawActions.Custom && !IsOneShotWord(action));
    var frames = new List<AiDrawFrame>(n);
    for (int i = 0; i < n; i++)
    {
        string pose = i < given.Count && given[i].Length > 0 ? given[i]
            : keys.Count > 0 ? Sample(keys, i, n, loop)
            : Generic(action, i, n, loop);
        frames.Add(new AiDrawFrame(i, n, pose));
    }
    return frames;
}

internal static string Sample(IReadOnlyList<string> keys, int i, int n, bool loop)
{
    int k = keys.Count;
    if (k == 1 || n == 1) return keys[0];
    double t = loop ? (double)i * k / n : (double)i * (k - 1) / (n - 1);
    int k0 = (int)Math.Floor(t);
    double f = t - k0;
    int Next(int a) => loop ? (a + 1) % k : Math.Min(a + 1, k - 1);
    if (f < 0.25) return keys[k0 % k];
    if (f > 0.75) return keys[Next(k0) % k];
    return $"in-between pose halfway from \"{keys[k0 % k]}\" to \"{keys[Next(k0) % k]}\"";
}
```

Poin yang ditiru:

- Rencana punya **batas** (`MinFrames`/`MaxFrames`) dan **fallback** generik.
- Key pose adalah kontrak; in-between dihitung, bukan dikarang.
- Loop vs one-shot adalah properti eksplisit.
- Perilaku diuji dengan input/output spesifik.

## 6. Desain Aetheria

### 6.1 Intent

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Intent {
    pub goal: String,
    pub domains: Vec<IntentDomain>,       // Character, Object, Camera, MotionGraphics, Vfx, Composition
    pub entities: Vec<EntityRef>,         // dari ProjectContextSnapshot
    pub visual_requirements: Vec<String>,
    pub timing: Option<TimingSpec>,
    pub spatial: Option<SpatialSpec>,
    pub constraints: Vec<String>,
    pub ambiguities: Vec<Ambiguity>,
    pub missing_info: Vec<String>,
}
```

Aturan klarifikasi:

- Tanya hanya jika ambiguitas **menghalangi eksekusi benar**.
- Jangan tanya jika konteks proyek sudah memuat jawabannya.
- Jika tanya, sertakan 2–5 opsi konkret.

### 6.2 Task plan + DAG

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskNode {
    pub id: String,
    pub title: String,
    pub skill_id: Option<String>,
    pub tool: Option<String>,
    pub args: serde_json::Value,
    pub depends_on: Vec<String>,
    pub condition: Option<PlanCondition>,
    pub retryable: bool,
    pub max_attempts: u32,
    pub reversible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlan {
    pub id: String,
    pub intent: Intent,
    pub nodes: Vec<TaskNode>,
    pub acceptance: Vec<AcceptanceCriterion>,
    pub budget: PlanBudget,             // waktu, token, jumlah koreksi
    pub revision: u32,
}
```

Validasi DAG:

- Tidak ada siklus.
- Semua `depends_on` menunjuk node yang ada.
- Node yang tidak punya dependency boleh paralel **hanya jika** tool aman
  (tidak menulis file/konteks yang sama).
- Node evaluasi visual selalu bergantung pada node render/capture.

### 6.3 State machine

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanState {
    Analyzing,
    Planning,
    WaitingForClarification,
    Validating,
    Executing,
    Rendering,
    Evaluating,
    Correcting,
    Committing,
    Completed,
    Failed,
    Cancelled,
}
```

Transisi yang diizinkan:

```text
Analyzing → Planning → Validating → Executing
Planning → WaitingForClarification → Planning
Executing → Rendering → Evaluating → Correcting → Rendering
Evaluating → Committing → Completed
Any → Failed | Cancelled
```

Transisi tidak valid harus menjadi error, bukan diam-diam.

### 6.4 Eksekusi + recovery

```rust
pub struct PlanExecutor {
    state: PlanState,
    completed: HashSet<String>,
    failed: HashMap<String, FailureInfo>,
    attempts: HashMap<String, u32>,
}

impl PlanExecutor {
    pub async fn step(&mut self, ctx: &mut TurnContext) -> PlanStep;
    pub fn revise(&mut self, failed: &FailureInfo) -> PlanRevision;
    pub fn cancel(&mut self) -> CancelReport;
}
```

Aturan recovery:

- Identifikasi node gagal + apakah retryable.
- Jangan ulang node yang sudah berhasil.
- Hitung ulang node yang bergantung pada node gagal.
- Hormati budget dan batas percobaan.
- Jika tidak aman, rollback ke checkpoint (Fase 5).

### 6.5 Orkestrasi model pool

Gunakan pool yang ada, jangan menambah panggilan model tanpa alasan:

- **Direct-response**: jawaban/klarifikasi/ringkasan.
- **Tool-calling**: inspeksi + operasi.
- **Planner**: dekomposisi (boleh peran logis, bukan model terpisah).

Handoff eksplisit: planner menghasilkan `TaskPlan`; executor memanggil tool; hasil
kembali ke planner hanya jika perlu revisi.

### 6.6 Sinkronisasi status

- `tasks`/`todo` adalah **tampilan**, bukan sumber kebenaran.
- Status final dihitung dari `PlanExecutor` + bukti tool.
- Jangan menandai `Completed` jika acceptance belum dievaluasi (Fase 4).

## 7. Deliverable

- `plan.rs` (intent, node, plan, DAG validation).
- `plan_executor.rs` (state machine, step, revise, cancel).
- Integrasi ke `runner.rs` + `turn_finalize.rs`.
- Sinkronisasi status ke tool `tasks`.
- Test: DAG validasi, transisi state, retry, cancel, recovery.

## 8. Acceptance criteria

- [ ] Instruksi kompleks dipecah menjadi plan yang bisa dibaca.
- [ ] Dependency dipatuhi; node paralel hanya yang aman.
- [ ] Tool terkoordinasi; tidak ada duplikasi operasi sukses.
- [ ] Recovery tidak merusak kondisi proyek.
- [ ] Cancel menghentikan penjadwalan + rollback parsial tidak aman.
- [ ] Jawaban akhir mencerminkan eksekusi nyata (bukan rencana).
- [ ] Semua transisi state punya test valid/invalid.

## 9. Failure cases

| Kasus | Perilaku benar |
|---|---|
| DAG siklik | tolak plan, laporkan siklus |
| Dependency hilang | tolak plan, sebut node |
| Tool gagal retryable | retry sesuai `max_attempts`, lalu revisi |
| Tool gagal non-retryable | tandai gagal, rollback jika perlu |
| Konteks berubah saat eksekusi | validasi ulang; revisi plan atau batalkan |
| Budget habis | `Failed` dengan alasan budget |
| User cancel | `Cancelled`, checkpoint aman dipertahankan |
| Ambiguitas kritis | `WaitingForClarification`, jangan menebak |
| Node sukses tetapi acceptance gagal | masuk `Correcting`, bukan `Completed` |

## 10. Rencana pengujian

- **Unit:** DAG validation (cycle, missing dep), state transitions, retry policy.
- **Integration:** prompt → plan → execute tool mock/nyata → status akhir.
- **Failure:** setiap baris §9.
- **Recovery:** node gagal di tengah DAG; pastikan node sukses tidak diulang.
- **Cancel:** batalkan saat executing/rendering; pastikan status + checkpoint.
- **Determinisme:** plan untuk input sama harus stabil (atau dijelaskan).

## 11. Checklist eksekusi

- [ ] Definisikan `Intent`, `TaskNode`, `TaskPlan`, `PlanState`.
- [ ] Implementasikan validator DAG.
- [ ] Implementasikan state machine + transisi valid.
- [ ] Implementasikan executor + dependency scheduling.
- [ ] Implementasikan retry/revisi/recovery.
- [ ] Implementasikan cancel + laporan kondisi.
- [ ] Integrasikan ke runner dan finalisasi turn.
- [ ] Sinkronkan status ke `tasks` (tampilan).
- [ ] Tulis test unit/integration/failure.
- [ ] Dokumentasikan format plan + contoh.

## 12. Risiko

- **Planner menjadi LLM mahal.** Gunakan peran logis; panggil model hanya jika perlu.
- **Plan terlalu granular.** Node harus bermakna; jangan satu node per piksel.
- **Status palsu.** Jangan `Completed` tanpa evaluasi/acceptance.
- **Paralelisme berbahaya.** Hanya jalankan paralel jika tool tidak berbagi state.
