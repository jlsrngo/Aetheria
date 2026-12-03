# FASE 0 — Audit Seluruh Jalur, Fitur & Konflik Arsitektur

> **Status:** **Selesai sebagai dokumen audit baseline (`d5fb992`)** — lihat hasil lengkap di [`UNIFIED-MOTION-ORCHESTRATION-AUDIT.md`](../../audit/UNIFIED-MOTION-ORCHESTRATION-AUDIT.md).

## Ringkasan Temuan Kunci yang Mengarahkan Fase 1–6

1. **Subsistem solver kuat tetapi terpecah di 4+ pintu LLM:** `universal_motion`, `produce_video`/`film_scaffold`, `rig_studio`, `physics_intent`, dan `ref_extractor`.
2. **Pemilihan tool & skill saat ini (`tool/capability.rs`)** baru memetakan keyword `SkillDomain` ke markdown skill & tool allowlist role (`tool/profiles.rs`), belum melakukan feature selection berbasis kebutuhan fisik/kinematik/visual adegan.
3. **Evaluasi `UniversalMotionRuntime` (`aetheria-motion/src/runtime.rs`)** sudah menjadwalkan 8 `UniversalDomain` dengan `LayerStage` & `AttachmentGraph`, namun belum mengintegrasikan `RapierPhysics`, `BVH/MocapCleanup`, `FaceAtlas/LipSync`, serta `VRM SpringBone/Cloth` melalui registry capability dan conflict coordinator eksplisit.

## Acceptance Criteria Fase 0

- [x] Semua modul di `aetheria-motion`, `aetheria-rig`, `aetheria-engine`, `ref_extractor`, `voicebox`, dan `apps/` tercatat faktual sesuai source code (`HEAD` `d5fb992`).
- [x] Klasifikasi jujur per fitur (*Production-ready* / *Implemented* / *Partial* / *Terpisah*) dipisahkan dari status integrasi orkestrator.
- [x] Empat konflik arsitektur utama didokumentasikan agar Fase 1–6 tidak menyalin error desain yang sama.
