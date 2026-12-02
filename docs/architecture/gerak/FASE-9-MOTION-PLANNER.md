# Fase 9 — Motion Intelligence / Planner

> **Dependensi:** Fase 1–8 sesuai capability yang benar-benar tersedia; Fase 0 audit wajib. Planner memanggil runtime existing, tidak menggantikannya.

## Tujuan

Terjemahkan intent semantic menjadi kontrak aksi tervalidasi dan executable oleh Aetheria. LLM menyatakan *what*; engine menentukan *how*. Contoh input hanya ilustratif:

```json
{
  "character": "character_01",
  "action": "pick_up_object",
  "target": "cup_01",
  "emotion": "curious",
  "intensity": 0.65,
  "duration": 2.5,
  "style": "natural_cinematic"
}
```

Jangan mengganti Universal Motion contract sebelum audit menunjukkan gap konkret.

## Planner responsibilities

Resolusi capability-based: action phases/sequence, body parts, initial/target pose references, timing, acceleration, anticipation, main action, follow-through, contact points, IK constraints, secondary/physics contribution, recovery dan transition. Planner harus menolak/meminta klarifikasi untuk ID/target/rig/capability yang tidak ada.

## Boundary dan contracts

- Typed, versioned, bounded, validated contract; stable entity IDs.
- Planner output menyatakan intent/constraints/references; runtime owns evaluation and execution.
- Capability discovery mengambil fitur yang benar-benar tersedia untuk rig/project.
- Tidak menerima renderer code, arbitrary shader, unvalidated instruction, atau per-frame pose arrays jika semantic action mencukupi.
- Deterministic resolution bila mode/config/seed ditetapkan.
- Hasil plan bisa diinspeksi/diedit di editor dan timeline sesuai pola existing.

## Validasi

Contract schema/range, missing target, unsupported action, rig capability mismatch, interruptions, plan serialization/reload, execution status dan backward compatibility. End-to-end pick-up fixture harus memakai referensi target aktual, IK/contact, balance dan recovery bila kapabilitas tersedia.

## Acceptance

- [ ] Semantic intent menghasilkan rencana yang dapat dieksekusi runtime; tidak ada LLM-generated low-level runtime code.
- [ ] Planner memeriksa kemampuan project/rig dan target sebelum execution.
- [ ] Missing/unsupported capability menghasilkan alasan konkret atau klarifikasi.
- [ ] Plan menghubungkan sequence, timing, contact, transitions dan recovery yang tersedia.
- [ ] Data kontrak versioned dan kompatibel.
- [ ] Output dapat direproduksi bila mode deterministik ditetapkan.
