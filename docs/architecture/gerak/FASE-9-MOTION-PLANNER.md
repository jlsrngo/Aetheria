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

## Motion style dan personality

Style appearance presets saat ini berbeda dari motion-personality behavior; audit source belum menemukan parameterized personality-to-motion profile. Tambahkan profil terstruktur sebagai modifier intent/motion, bukan identitas/aksi atau free-text blob. Candidate fields: posture bias, gesture amplitude, stride length/cadence, acceleration response, head/gaze behavior, timing/spacing, energy, secondary-motion intensity, bounds, per-channel masks dan blend weight. Gunakan nilai normalized/ranged, schema version, inheritance/override yang deterministik dan defaults netral.

Profil confidence/relaxed/fatigued/aggressive/shy hanya contoh preset editorial, bukan facts biologis/diagnosis. Karakter yang sama mempertahankan profile antar-scene; action tetap terpisah. Contoh: `action=walk` + profile menghasilkan style-specific motion melalui locomotion/runtime yang sama. Blending dua profile harus punya interpolation rules dan continuity limits; jangan interpolate parameter categorical secara numerik tanpa mapping.

Acceptance: dua actor menjalankan aksi sama dengan parameter profile berbeda; ukur cadence, stride, gesture amplitude, posture/gaze dan continuity, lalu lakukan blind visual review. Verify deterministic output, profile serialization/migration, unsupported-channel fallback dan style consistency lintas-scene. Hindari klaim personality akurat dari angka tanpa animator-reviewed references.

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

- [ ] Same action on two actor IDs with distinct structured profiles yields parameter-distinct, repeatable motion and passes human-reviewed style reference.
- [ ] Profile schema validates ranges, masks, blending, overrides and unsupported rig channels; profile does not overwrite action semantics or character identity.
- [ ] Profile persists and remains consistent across scenes; migration/default behavior tested.

- [ ] Semantic intent menghasilkan rencana yang dapat dieksekusi runtime; tidak ada LLM-generated low-level runtime code.
- [ ] Planner memeriksa kemampuan project/rig dan target sebelum execution.
- [ ] Missing/unsupported capability menghasilkan alasan konkret atau klarifikasi.
- [ ] Plan menghubungkan sequence, timing, contact, transitions dan recovery yang tersedia.
- [ ] Data kontrak versioned dan kompatibel.
- [ ] Output dapat direproduksi bila mode deterministik ditetapkan.
