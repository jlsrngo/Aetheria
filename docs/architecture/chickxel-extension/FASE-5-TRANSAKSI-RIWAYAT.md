# FASE 5 — Transaksi AI dan Riwayat

> **Pilar:** 14 — AI Transaction & History
> **Blueprint:** [`§8 Pilar 14`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#8-pilar-14--transaksi-ai--riwayat-history) · [`§13 Fase 5`](../../AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-5--transaksi-dan-riwayat)
> **Referensi Chickxel:** commit `7e6afe5`
> **Dependensi:** Fase 2 (tool result), Fase 3 (plan); dibutuhkan Fase 4
> **Status awal:** ~35%; snapshot per file ada, transaksi per turn belum atomik

## 1. Tujuan

Membuat setiap giliran AI **aman, reversible, dan recoverable**:

- satu turn = satu transaksi logis,
- commit hanya jika berhasil,
- rollback operasi gagal,
- undo/redo konsisten,
- konteks usang terdeteksi,
- cancellation aman.

Definisi selesai: ada `AiTurnTransaction` dengan checkpoint, commit/rollback,
revision check, cancellation, dan audit riwayat.

## 2. Ruang lingkup

### In scope

- Transaksi per turn + checkpoint antar operasi besar.
- Commit/rollback + partial recovery.
- Integrasi undo/redo (satu turn = satu langkah bila arsitektur memungkinkan).
- Revision/concurrency check sebelum tool mutasi.
- Cancellation + laporan kondisi akhir.
- Riwayat transaksi yang bisa diperiksa.

### Out of scope

- Mengganti sistem undo editor jika sudah granular.
- Mengubah format snapshot yang ada tanpa kompatibilitas.
- Evaluasi visual (Fase 4) — tetapi transaksi menyediakan rollback untuk koreksi.

## 3. Peta file Aetheria

| File | Peran | Perubahan |
|---|---|---|
| `core/aetheria-engine/src/tool/snapshot.rs` | snapshot/restore file | perluas jadi checkpoint transaksi |
| `core/aetheria-engine/src/session/agent_turn/turn_finalize.rs` | finalisasi turn | commit/rollback berdasarkan hasil |
| `core/aetheria-engine/src/session/agent_turn/runner.rs` | loop turn | mulai/akhiri transaksi + revision check |
| `core/aetheria-engine/src/session/agent_turn/plan_executor.rs` | eksekusi plan | checkpoint per node besar |
| `core/aetheria-engine/src/tool/mod.rs` | dispatch | validasi revision sebelum mutasi |
| `core/aetheria-engine/src/tool/tasks_store.rs` | status task | simpan status transaksi |
| **BARU** `core/aetheria-engine/src/session/agent_turn/transaction.rs` | — | `AiTurnTransaction`, `Checkpoint`, `CommitReport` |

## 4. Referensi Chickxel

| Path | Fungsi | Permalink |
|---|---|---|
| `src/Chickxel.Core/Edit/UndoStack.cs` | group undo, capacity, redo, patch | [L19–L202](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/Edit/UndoStack.cs#L19-L202), [L204–L269](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/Edit/UndoStack.cs#L204-L269) |
| `src/Chickxel.Core/Model/SpriteProject.History.cs` | capture/load riwayat | [L12–L60](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/Model/SpriteProject.History.cs#L12-L60) |
| `src/Chickxel.App/UndoHistoryKeeper.cs` | riwayat persisten per file | [L8–L131](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/UndoHistoryKeeper.cs#L8-L131) |
| `src/Chickxel.App/UndoTimeline.cs` | urutan undo dokumen + palet | [L6–L120](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/UndoTimeline.cs#L6-L120) |
| `src/Chickxel.App/Ai/AiCli.cs` | satu turn = satu undo step | [L44–L56](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiCli.cs#L44-L56) |

## 5. Pola Chickxel

### 5.1 Group undo untuk satu giliran AI

**Sumber:** [`UndoStack.cs` L75–L113](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/Edit/UndoStack.cs#L75-L113)

```csharp
public void Push(IUndoCommand command)
{
    if (_group is not null) _group.Add(command);
    else
    {
        _undo.Add(command);
        if (_undo.Count > Capacity) _undo.RemoveRange(0, _undo.Count - Capacity);
    }
    _redo.Clear();
    OnChanged();
}

public void BeginGroup(string? label)
{
    EndGroup();
    _group = new List<IUndoCommand>();
    _groupLabel = label;
}

public IUndoCommand? EndGroup()
{
    if (_group is not { } items) return null;
    _group = null;
    if (items.Count == 0) return null;
    var command = new GroupCommand(_groupLabel ?? items[0].Label, items);
    _undo.Add(command);
    if (_undo.Count > Capacity) _undo.RemoveRange(0, _undo.Count - Capacity);
    OnChanged();
    return command;
}
```

```csharp
internal sealed class GroupCommand(string label, List<IUndoCommand> items) : IUndoCommand
{
    public string Label { get; } = label;
    public IReadOnlyList<IUndoCommand> Items => items;

    public void Undo()
    {
        for (int i = items.Count - 1; i >= 0; i--) items[i].Undo();
    }

    public void Redo()
    {
        foreach (var c in items) c.Redo();
    }
}
```

Poin:

- Grup dibuka di awal turn, ditutup di akhir.
- Undo grup berjalan **terbalik**; redo berjalan **maju**.
- Grup kosong tidak menghasilkan langkah undo.
- Edit baru membersihkan redo (konsistensi timeline).

### 5.2 Patch minimal

**Sumber:** [`UndoStack.cs` L204–L269](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/Edit/UndoStack.cs#L204-L269)

```csharp
public sealed class PixelPatch
{
    public int Count => _indices.Length;

    public static PixelPatch? Create(PixelImage before, PixelImage after)
    {
        if (before.Width != after.Width || before.Height != after.Height)
            throw new ArgumentException(..., nameof(after));
        var b = before.Pixels;
        var a = after.Pixels;
        var indices = new List<int>();
        for (int i = 0; i < b.Length; i++)
            if (b[i] != a[i]) indices.Add(i);
        if (indices.Count == 0) return null;
        // ... simpan before/after hanya untuk index yang berubah ...
    }

    public void ApplyBefore(PixelImage image) => Apply(image, _before);
    public void ApplyAfter(PixelImage image) => Apply(image, _after);
}
```

Poin: rollback tidak menyalin seluruh proyek; simpan delta yang berubah.

## 6. Desain Aetheria

### 6.1 Transaksi turn

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTurnTransaction {
    pub id: String,
    pub turn_id: String,
    pub started_at_ms: u64,
    pub base_revision: u64,
    pub state: TxState,                 // Open | Committing | Committed | RollingBack | RolledBack | Failed
    pub checkpoints: Vec<Checkpoint>,
    pub operations: Vec<TxOperation>,
    pub policy: TxPolicy,
}

pub enum TxState {
    Open,
    Committing,
    Committed,
    RollingBack,
    RolledBack,
    Failed,
}
```

### 6.2 Checkpoint

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub id: String,
    pub label: String,
    pub revision: u64,
    pub created_at_ms: u64,
    pub files: Vec<FileCheckpoint>,     // path + hash/backup
    pub project_entities: Vec<EntityCheckpoint>,
    pub safe_to_keep: bool,             // boleh dipertahankan saat cancel
}
```

Aturan:

- Checkpoint dibuat sebelum operasi besar (render, edit multi-file, apply motion).
- Checkpoint harus cukup untuk rollback, bukan seluruh workspace.
- Checkpoint yang aman boleh dipertahankan saat cancel.

### 6.3 Commit/rollback

```rust
pub struct CommitReport {
    pub committed: bool,
    pub revision_before: u64,
    pub revision_after: u64,
    pub ops_committed: usize,
    pub ops_rolled_back: usize,
    pub warnings: Vec<String>,
}

impl AiTurnTransaction {
    pub fn checkpoint(&mut self, label: &str, snapshot: Snapshot) -> Result<&Checkpoint, TxError>;
    pub fn commit(&mut self, final_revision: u64) -> CommitReport;
    pub fn rollback(&mut self, to: Option<&str>) -> CommitReport;
}
```

Aturan:

- Commit hanya jika semua operasi wajib berhasil dan acceptance terpenuhi.
- Rollback ke checkpoint terakhir yang aman; jangan rollback node yang sudah
  di-commit jika partial recovery lebih aman.
- Rollback tidak boleh menghapus perubahan pengguna di luar transaksi.

### 6.4 Revision/concurrency

```rust
pub enum TxConflict {
    RevisionChanged { expected: u64, actual: u64 },
    EntityChanged { id: String },
    FileChanged { path: String },
    StaleToolContext { tool: String },
}

pub fn check_revision(tx: &AiTurnTransaction, current: u64) -> Result<(), TxConflict>;
```

Sebelum tool mutasi:

1. Bandingkan `base_revision`/checkpoint dengan revision saat ini.
2. Jika berubah karena operasi transaksi sendiri, lanjut.
3. Jika berubah karena pengguna/proses lain, tolak atau minta refresh.
4. Jangan menimpa perubahan pengguna.

### 6.5 Undo/redo

Jika editor Aetheria punya undo granular, integrasikan:

- Satu turn → satu grup undo (`AI: <intent>`).
- Operasi internal tetap tercatat untuk audit, tetapi tidak membanjiri UI.
- Jika arsitektur memaksa granular, dokumentasikan dan beri label turn.

### 6.6 Cancellation

```rust
pub struct CancelReport {
    pub cancelled_at: TxState,
    pub kept_checkpoints: Vec<String>,
    pub rolled_back: Vec<String>,
    pub final_revision: u64,
    pub project_state: String,          // ringkasan kondisi akhir
}
```

Alur:

1. Hentikan penjadwalan node baru.
2. Batalkan operasi aktif yang mendukung cancellation.
3. Pertahankan checkpoint aman.
4. Rollback perubahan parsial yang tidak aman.
5. Laporkan kondisi akhir.

## 7. Deliverable

- `transaction.rs` + integrasi runner/finalize/plan executor.
- Perluasan `snapshot.rs` untuk checkpoint (kompatibel).
- Commit/rollback + partial recovery.
- Revision check sebelum mutasi.
- Cancel report.
- Riwayat transaksi (JSON/log) yang bisa diperiksa.
- Test: commit, rollback, conflict, cancel, partial recovery.

## 8. Acceptance criteria

- [ ] Satu turn diperlakukan sebagai satu transaksi.
- [ ] Kegagalan tidak merusak proyek diam-diam.
- [ ] Undo/redo konsisten (grup turn).
- [ ] Konteks usang terdeteksi sebelum mutasi.
- [ ] Cancel aman + laporan kondisi akhir.
- [ ] Riwayat transaksi bisa diperiksa (ops, checkpoint, hasil).
- [ ] Partial recovery tidak menghapus perubahan pengguna.

## 9. Failure cases

| Kasus | Perilaku benar |
|---|---|
| Operasi gagal di tengah | rollback ke checkpoint aman |
| Commit gagal | tetap `Open`/`Failed`, jangan klaim sukses |
| Revision berubah | `TxConflict`, refresh/konfirmasi |
| File berubah di luar transaksi | jangan overwrite; laporkan |
| Cancel saat render | hentikan, rollback parsial tidak aman |
| Checkpoint korup | rollback gagal dengan error jelas |
| Rollback sebagian | laporkan node yang tetap berubah |
| Dua turn bersamaan | serialisasi atau tolak yang kedua |

## 10. Rencana pengujian

- **Unit:** state transitions; checkpoint creation; revision conflict.
- **Integration:** turn sukses → commit; turn gagal → rollback; cancel → report.
- **Conflict:** edit pengguna saat AI berjalan → tool ditolak/refresh.
- **Undo:** satu turn = satu langkah; undo/redo mengembalikan state yang sama.
- **Failure:** setiap baris §9.
- **Crash:** checkpoint dapat dipulihkan setelah proses berhenti.

## 11. Checklist eksekusi

- [ ] Definisikan `AiTurnTransaction`, `Checkpoint`, `TxState`, `TxPolicy`.
- [ ] Implementasikan checkpoint sebelum operasi besar.
- [ ] Implementasikan commit/rollback + partial recovery.
- [ ] Implementasikan revision/conflict check.
- [ ] Integrasikan ke runner/finalize/plan executor.
- [ ] Implementasikan cancel + report.
- [ ] Integrasikan undo/redo (grup turn).
- [ ] Tulis riwayat transaksi.
- [ ] Tulis test unit/integration/failure/crash.
- [ ] Dokumentasikan format + contoh laporan.

## 12. Risiko

- **Snapshot terlalu berat.** Simpan delta/checkpoint selektif.
- **Rollback menghapus kerja pengguna.** Batasi ke file/entity transaksi.
- **Dua sumber undo.** Pilih satu timeline; dokumentasikan.
- **Commit palsu.** Commit hanya setelah acceptance + verifikasi.
