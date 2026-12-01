# Fase 2 — Character Overlay & Object Interaction (`aetheria-motion`)

Dokumen rencana dan spesifikasi teknis untuk **Fase 2** (Area D: Character Overlay 90% → 100% dan Area E: Object Interaction 78% → 100%).

## 1. Area D — Character Overlay (`overlay.rs`)
**Tujuan:** Seluruh lapisan gerak karakter dapat berjalan bersamaan tanpa saling menimpa, konflik pose, atau merusak IK.

### Rencana Implementasi
1. **Urutan pipeline lapisan eksplisit (`LayerStage`):**
   `Base (0)` → `Locomotion (1)` → `Action (2)` → `Overlay (3)` → `IK (4)` → `Manual (5)` → `SecondarySpring (6)`.
2. **Blending berbasis weight (`0.0..=1.0`) & mode:**
   - `BlendMode::Override`: interpolasi `base.lerp(layer, weight)`.
   - `BlendMode::Additive`: `base + delta * weight`.
3. **Prioritas konflik per bone & channel:**
   - Tiap layer membawa `priority: i32` + `bone_mask` / `channel_mask`; konflik pada bone/channel yang sama diselesaikan deterministik berdasarkan `(stage, priority, layer_order)`.
4. **Pemisahan Root Motion vs Pose Tubuh:**
   - `RootMotionState { pos, yaw_rad, velocity }` dievaluasi terpisah dari `BodyPoseState` sehingga overlay tangan/kepala tidak pernah menghapus translasi/yaw locomotion.
5. **Integrasi Custom Bone & Spring:**
   - Menyatukan channel tulang kustom (`custom_bone_channels`) dan pegas sekunder (`custom_skeleton`) pada tahap `SecondarySpring`.

### Kriteria Verifikasi
- Tes kombinasi: `walk + gesture + head turn + IK + secondary motion` berjalan serentak tanpa kehilangan root travel maupun konflik IK.

---

## 2. Area E — Object Interaction (`interaction.rs`)
**Tujuan:** Objek yang diambil, dibawa, didorong, atau dilepaskan konsisten secara spasial dan temporal di renderer, kamera, `focusTarget`, dan `reachTarget`.

### Rencana Implementasi
1. **Satu sumber transform teresolusi (`ResolvedWorldTransform`):**
   - Menyatukan `local_transform` dan `world_transform` untuk setiap entitas (`actor`, `object`, `camera`) pada waktu `t`.
   - Hasil resolusi tunggal ini dikonsumsi bersama oleh renderer, kamera, `focusTarget`, dan `reachTarget`.
2. **Semantic Anchors (`AnchorKind`):**
   - `Center`, `Top`, `Bottom`, `Handle`, dan `Custom(name)` terdefinisi dalam ruang lokal objek lalu ditransformasi ke world-space.
3. **Aksi Interaksi Semantik (`InteractionAction`):**
   - `Grab`, `Release`, `Attach`, `Detach`, `Push`, `Place` dengan rentang waktu `[from_t, to_t]` dan transisi halus.
4. **Attachment Dependency Graph & Cycle Detection (`AttachmentGraph`):**
   - Evaluasi berurutan secara topologis (parent selalu selesai sebelum child).
   - Deteksi siklus DFS (`A -> B -> A` ditolak dengan `[PERIKSA]`).
5. **Stabilisasi Kontak IK Tangan-Objek:**
   - Menggunakan koordinat world anchor teresolusi agar tangan menempel stabil saat mengambil/membawa objek.

### Kriteria Verifikasi
- Tes unit & integrasi: `grab -> carry -> place -> release`, resolusi anchor, dan penolakan siklus attachment dengan `[PERIKSA]`.
