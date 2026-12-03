# Aetheria Canonical Motion Schema (`aetheria.universal-motion/v1`)

> **Keputusan Arsitektur:** Canonical motion format untuk `motion-engine` adalah **`aetheria.universal-motion/v1`** yang sudah ada di `core/aetheria-motion/src/contract.rs`. Tidak ada format JSON paralel.

---

## 1. Pemetaan Kebutuhan Schema `motion-engine` ke Kontrak Nyata

| Kebutuhan Konseptual (`02-TARGET-ARCHITECTURE.md`) | Representasi Nyata di `aetheria.universal-motion/v1` | Lokasi Kode |
| :--- | :--- | :--- |
| `schema_version` & migrasi | `CURRENT_SCHEMA_VERSION = 1`, `UNIVERSAL_MOTION_SCHEMA = "aetheria.universal-motion/v1"`, `migrate_universal_motion_json()` | `core/aetheria-motion/src/contract.rs` |
| Coordinate system & units | Right-handed Y-up (meter, detik), quaternion shortest-path SLERP (`slerp_shortest_path`) | `core/aetheria-motion/src/interpolation.rs` |
| `fps`, `duration`, `timeline` | `UniversalMotionDoc.{fps, duration}`, `UniversalTimelineItem` (`from_t`, `to_t`, `action`, `layer`) | `core/aetheria-motion/src/contract.rs` |
| Multi-object & multi-character | `actors: Vec<UniversalActor>`, `objects: Vec<UniversalObject>`, `cameras: Vec<UniversalCamera>` | `core/aetheria-motion/src/contract.rs` |
| Per-joint rotation / channel tracks | `tracks: Vec<UniversalChannelTrack>` + `ChannelRegistry` + `CustomBoneBinding` | `core/aetheria-motion/src/registry.rs` |
| Path, ease & interpolation | `CubicBezier`, Penner eases (`is_supported_ease`), `sample_arc_length_path`, `interpolate_catmull_rom_vec3` | `core/aetheria-motion/src/interpolation.rs` |
| Contacts & interactions | `attachments: Vec<AttachmentEdge>`, `AttachmentGraph`, `InteractionEvent`, `PartnerHandoffSpec` | `core/aetheria-motion/src/interaction.rs` |
| Layer blending (Base/Additive/Override) | `LayerStage`, `MotionLayer`, `BlendMode`, `MotionPersonalitySpec` | `core/aetheria-motion/src/overlay.rs` |
| Rig profile, Physics, Mocap, Facial, Secondary, Camera Tracking extensions | `#[serde(default)] extensions` opsional bertipe eksplisit (target **Fase 2 Unified Motion**) | `core/aetheria-motion/src/contract.rs` (`T015`) |

---

## 2. Batas Validasi Deterministik (`[PERIKSA]`)

Semua input canonical motion divalidasi melalui `validate_universal_motion_doc_with_registry`:
- Maksimum entitas (`MAX_DOC_ENTITIES = 256`), item timeline (`MAX_TIMELINE_ITEMS = 512`), track channel (`MAX_CHANNELS = 2048`), dan titik path (`MAX_PATH_POINTS = 128`).
- Nilai non-finite (`NaN`/`Infinity`), siklus `AttachmentGraph`, atau ease/channel tidak terdaftar ditolak sebelum eksekusi evaluator atau render.
