# Character Motion Engine — Peta Tahapan

Dokumen ini memecah rencana pematangan Character Motion Engine menjadi fase kerja yang dapat diaudit dan diimplementasikan bertahap. Sumber kebutuhan: brief **AETHERIA — COMPLETE CHARACTER MOTION ENGINE MATURITY**.

> **Aturan:** audit dulu; pertahankan runtime yang berfungsi; extend kontrak Universal Motion; browser-first; tanpa Remotion; jangan menambah pipeline/solver duplikat; kompatibilitas proyek wajib.

## Dokumen Universal Motion terkait

- [Kontrak Universal Motion (`aetheria.universal-motion/v1`)](UNIVERSAL-MOTION-SPEC.md)
- [Panduan menambah domain](UNIVERSAL-MOTION-ADDING-A-DOMAIN.md)

Dokumen ini menjadi rujukan kontrak dan prosedur untuk roadmap gerak; tetap sinkronkan dengan source of truth di `core/aetheria-motion/`.

**Batas ruang lingkup:** roadmap ini owns character-motion dan Universal Motion runtime/cross-domain behavior. Pipeline produksi film/audio/timeline/QC tingkat film ada di [`final-project/README.md`](../final-project/README.md); gunakan kontrak/domain motion di sini, jangan implementasikan ulang fitur lintas-pipeline.

## Status dokumen

Dokumen fase ini adalah rencana kerja, bukan bukti fitur sudah ada atau sudah selesai. Persentase kematangan hanya boleh diisi setelah audit kode, call site, demonstrasi runtime, benchmark, dan render nyata. Laporkan kesiapan teknis terpisah dari kualitas artistik.

## Urutan dan dependensi

| Fase | Dokumen | Lingkup | Dependensi |
|---|---|---|---|
| 0 | [Audit sumber](FASE-0-AUDIT.md) | inventaris, bukti, gap, baseline maturity | — |
| 1 | [Locomotion, blending, motion matching](FASE-1-LOCOMOTION-BLENDING.md) | locomotion, pose blending, motion matching, mocap import/retarget/cleanup, retiming | 0 |
| 2 | [Rigging dan full-body IK](FASE-2-RIG-IK-KONTAK.md) | solver, grounding, kontak, keseimbangan, deformation/skinning/correctives | 0–1 |
| 3 | [Secondary motion](FASE-3-SECONDARY-MOTION.md) | inertia, spring, follow-through, baking deterministik | 0–2 |
| 4 | [Wajah, emosi, lip sync](FASE-4-FACIAL-EMOSI-LIPSYNC.md) | ekspresi, dialog, integrasi audio | 0, 2, audio yang ada |
| 5 | [Interaksi karakter](FASE-5-INTERAKSI.md) | grasp, manipulasi objek, multi-character choreography, shared timing/space | 1–2 |
| 6 | [Integrasi fisika](FASE-6-FISIKA-ANIMASI.md) | sinkronisasi, impact, bake, deterministic playback | 0–3, 5 |
| 7 | [Kamera sinematik](FASE-7-KAMERA-SINEMATIK.md) | tracking, shot continuity, framing | runtime kamera yang ada |
| 8 | [Motion graphics](FASE-8-MOTION-GRAPHICS.md) | animasi non-karakter dalam runtime yang sama | Universal Motion/render yang ada |
| 9 | [Motion intelligence](FASE-9-MOTION-PLANNER.md) | intent semantic → style/personality profile + kontrak tervalidasi → runtime | 1–8 sesuai capability |
| 10 | [Evaluasi kualitas](FASE-10-EVALUASI-KUALITAS.md) | deteksi teknis, visual review, koreksi terarah | 1–9 |
| 11 | [Benchmark dan validasi](FASE-11-BENCHMARK-VALIDASI.md) | 20 skenario, kualitas, determinisme, performa browser | 0–10 |

## Cakupan perluasan profesional

Semua kemampuan di bawah tetap berada dalam fase 0–11; tidak ada fase lama yang dihapus atau diganti.

| Kemampuan | Fase pemilik | Ketergantungan utama |
|---|---|---|
| Motion Capture import, skeleton mapping, retarget, motion library, cleanup/refinement, retiming | [Fase 1](FASE-1-LOCOMOTION-BLENDING.md#motion-capture-input-sampai-runtime) | audit 0 → BVH/glTF paths hiện có → rig/runtime 2 → eval 10/benchmark 11 |
| Skinning, deformation, corrective shapes/blendshapes | [Fase 2](FASE-2-RIG-IK-KONTAK.md#deformation-dan-skinning) | audit 0 → rig/assets/renderer hiện có → pose/IK 2 → render/eval 10–11 |
| Multi-character choreography | [Fase 5](FASE-5-INTERAKSI.md#multi-character-choreography) | locomotion + rig/IK 1–2 → interaction/physics ownership 5–6 → evaluation 10–11 |
| Motion style/personality profiles | [Fase 9](FASE-9-MOTION-PLANNER.md#motion-style-dan-personality) | action/runtime capabilities 1–8 → validated planner/profile → evaluation 10–11 |
| Professional authoring integration | [Fase 1](FASE-1-LOCOMOTION-BLENDING.md#authoring-dan-pencampuran-sumber), [Fase 11](FASE-11-BENCHMARK-VALIDASI.md#benchmark-tambahan-dari-perluasan-profesional) | studio Graph/Dope/NLA ↔ rig motion assets ↔ Universal Motion; persistence is audit gate |
| Cross-system quality and rendered acceptance | [Fase 10](FASE-10-EVALUASI-KUALITAS.md#cross-system-evaluation-and-regression), [Fase 11](FASE-11-BENCHMARK-VALIDASI.md#benchmark-tambahan-dari-perluasan-profesional) | each capability phase; technical + rendered + human-reviewed evidence |

**Data flow target:**

```text
BVH/glTF source → validate/import → skeleton map + coordinate/unit/root policy
  → retarget → non-destructive cleanup/refinement → reusable rig MotionClipDef/reference
  → Universal Motion actor/timeline orchestration → shared rig/IK/physics evaluation
  → deformation/skinning → render → technical + visual evaluation

Action + structured style profile + actor/scene constraints
  → capability-aware planner → shared runtime/layer blending → scene-level choreography
  → retime/contact/audio checks → rendered review → editable/undoable authoring result
```

Universal Motion stays main cross-domain authoring/orchestration contract and API/tool runtime; Graph/Dope UI integration with Universal Motion is not verified. Do not embed duplicate mocap frame arrays, editor curve storage, rig solver, or parallel clip schema into it. Existing `MotionClipDef`/rig asset references and Studio composition timeline data need an audited bridge; absence of persistence is integration gap, not license to create duplicate format. Session-level props undo/redo exists; persistent version history and Rig Studio pose undo remain unverified.

## Aturan fase

1. Selesaikan Fase 0 sebelum memilih fitur atau mengubah kode.
2. Pilih satu gap berdampak tinggi dari bukti audit; bangun satu vertical slice kecil.
3. Sebelum implementasi, tulis kontrak, integrasi, kompatibilitas, dan failure behavior.
4. Tiap perubahan punya test relevan dan benchmark/render jika sifatnya visual.
5. Jangan tandai selesai hanya karena tipe/file/test ada. Periksa call site dan perilaku runtime.
6. Jangan klaim natural, cinematic, atau animator-grade tanpa render yang ditinjau manusia.
7. Perubahan docs pada batch ini tidak mengimplementasikan engine.

## Definition of done per fase

- Kode berjalan melalui jalur runtime/editor yang benar, bukan modul yatim.
- Kontrak typed/versioned/validated; data proyek lama tetap terbaca.
- Test unit + integration/failure yang relevan dijalankan dan hasil dicatat.
- Visual behavior punya fixture dan render/frame inspection.
- Browser performance diukur pada workload yang disebutkan.
- Limitasi dan hasil terukur dicatat di implementation report.

## Laporan akhir

Audit awal: `docs/audit/CHARACTER-MOTION-ENGINE-AUDIT.md`.
Laporan implementasi akhir: `docs/audit/CHARACTER-MOTION-ENGINE-IMPLEMENTATION-REPORT.md`.
Buat kedua dokumen tersebut setelah bukti tersedia; jangan isi hasil masa depan sebagai fakta.
