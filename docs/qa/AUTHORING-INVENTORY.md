# AUTHORING-INVENTORY — Inventaris Hardcode & Jalur Terbuka (Prompt 21 M0)

- **Tanggal:** 2026-12-01
- **HEAD aktual:** `7cdb471` (2 commit di atas acuan Prompt 21 `856c8ee`)
- **Selisih HEAD sejak `856c8ee`:**
  - `9e7e0df`: menambah alias `camelCase` pada `schema.rs`, mencegah `NaN` IK/hair drift di `joy_dance`, dan menambah skrip E2E `scripts/test-rig-dangling-and-control-e2e.mjs`.
  - `7cdb471`: memperbaiki lantai GI MToon `shadeColor` di `gltf_actor.rs`/`toon.wgsl`, menstabilkan yaw/lengan/grounding di `marker_solver.rs`, serta membuka mata (`expr: "neutral"`) di `vrm_360_turnaround.rs`.
- **GPU Headless di mesin ini:** **[TERBUKTI] ADA** (`wgpu` aktif; `vrm_360_turnaround` merender 180 frame 540×960 dalam ~15–18 detik).

---

## 1. Inventaris Hardcode (Kelas A / B / C)

| Berkas:Baris | Kelas | Ringkasan Nilai | Perintah / Pola Pencarian |
|---|---|---|---|
| `core/aetheria-rig/src/character_presets.rs:9-17` | **A** | `enum HairStyle` 7 nilai (`None, Afro, NeatPart, SweptBack, Hijab, Ponytail, Jambul`) | `Afro\|Hijab\|Ponytail\|Jambul\|NeatPart\|SweptBack` |
| `core/aetheria-rig/src/character_presets.rs:42-46` | **A** | Flag identitas `glasses`, `has_bowtie`, `has_hero_cloth`, `has_sword` | `has_sword\|has_hero_cloth\|has_bowtie` |
| `core/aetheria-rig/src/character_presets.rs:51-271` | **A** | 8 preset karakter tertanam (`aria, mannequin, kribo, habibie, bos, nadia, sari, raka`) + fallback diam-diam `_ => kribo` (`:257`) + `_ => st.hair_style` (`:303`) | `"(kribo\|habibie\|nadia\|sari\|raka\|bos\|aria\|mannequin)"` |
| `core/aetheria-rig/src/character_head.rs:53,121-248` | **A** | Geometri 6 gaya rambut (11 bola afro, hijab, ponytail, jambul, neat-part, swept-back) + dasi kupu-kupu (`has_bowtie`) ditulis sebagai `match` & literal koordinat | `HairStyle::\|has_bowtie` |
| `core/aetheria-rig/src/character_cloth.rs:15,50+` | **A** | Pedang punggung (`has_sword`) dan syal+jubah Verlet pahlawan (`has_hero_cloth`) | `has_sword\|has_hero_cloth` |
| `core/aetheria-rig/src/spring.rs:8-40` | **A / B** | `SpringParams` (5 float = kelas B), tetapi konstanta identitas `AFRO_HAIR` dan `HIJAB_PONYTAIL` (kelas A) dipilih berdasarkan enum rambut di `scene.rs:356-361` | `AFRO_HAIR\|HIJAB_PONYTAIL` |
| `core/aetheria-rig/src/stage.rs:20-43,226` | **A** | 4 preset panggung tertanam (`taman_ghibli_sore`, `kafe_hangat`, `jalan_senja`, `studio_putih`) dengan fallback diam-diam `_ => taman_ghibli_sore` | `"(jalan_senja\|studio_putih\|kafe_hangat\|taman_ghibli_sore)"` |
| `core/aetheria-rig/src/schema.rs:365` | **A** | `default_preset()` mengembalikan `"kribo"` literal; `RigFilmSpec::validate()` tidak memvalidasi nama `preset`, `stage.preset`, atau `base`/`upper` action | `default_preset` |
| `core/aetheria-rig/src/procedural.rs:91-305` | **A** | Koreografi 4-beat `joy_dance` ditulis tangan dengan kurva `sin()` + `in_out_cubic`/`out_back` | `joy_dance` |
| `core/aetheria-engine/src/tool/rig_studio.rs:153-156` | **A** | Array literal `stages` (4), `actionsBase` (12, tanpa `joy_dance`), `actionsUpper` (6), `fcurvePresets` (8) ditulis tangan | `rig_studio.rs:153-156` |
| `core/aetheria-engine/src/studio/rig_bridge/mod.rs:317-325` | **A** | Duplikat array literal `stages` (4), `actionsBase` (10, berisi `"jump_land"` — tidak sinkron dengan `rig_studio.rs`!), `actionsUpper` (6) | `rig_bridge/mod.rs:317-325` |
| `core/aetheria-rig/src/face_atlas.rs:24,287-307` | **A (kandidat B)** | `GlassesStyle::{None, Round, Square}` dilukis prosedural di atas atlas wajah; 39 ekspresi wajah (`supported_expressions()`) ditunda sebagai kosakata tertutup wajar | `GlassesStyle` |
| `core/aetheria-rig/src/hand_rig.rs:75-120` | **B** | 7 pose jari dasar (`Relaxed, Open, Fist, Grip, Point, Peace, Clasp`) = kosakata primitif tulang jari | `HandPose::` |
| `core/aetheria-rig/src/gltf_actor.rs:252-388,687,728,926` & `gltf_retarget_ext.rs:128-151` | **A (ditunda → Prompt 20 M1)** | 29 referensi khusus model `Seed-san` (`robo_*`, `bagpack`, `bag_rope`, `huku_bake`) + pita hem baju `0.41..0.52` | `robo_\|bagpack\|bag_rope\|huku` |
| `core/aetheria-rig/src/demo_spec.rs`, `mannequin.rs`, `examples/*` | **C** | Fixture demo/tes (boleh tetap ada sebagai fixture, tidak boleh jadi fallback produksi) | — |

---

## 2. Kemampuan Terbuka yang Sudah Ada tetapi Belum Dikontrakkan di `RIG_API.md`

Status pembacaan `.aetheria/reference/RIG_API.md` (67 baris, **3.797 byte**):

| Fitur di Kode (`7cdb471`) | Disebut di `RIG_API.md`? | Field JSON di `schema.rs` |
|---|---|---|
| Anatomical Control Rig | **Tidak** | `actors[].control_rig_keys` (`alias: controlRigKeys`) |
| Manual F-Curve IK Pose | Sebagian (`bezier` saja) | `actors[].manual_poses` (`alias: manualPoses`) |
| Angular Spring Bones | **Tidak** | `actors[].spring_bones` (`alias: springBones`) |
| Procedural 3D Part Set | **Tidak** | `actors[].part_set` / `actors[].inline_part_set` (`partSet` / `inlinePartSet`) |
| Decal Paint (`decal_paint.rs`) | **Tidak** | `PaintSpec` (belum disambung ke `ActorSpec` untuk VRM → Prompt 20 M2) |
| Render Profile & Painterly | **Tidak** | `render_profile` (`renderProfile`), `painterly_strength` (`painterlyStrength`) |
| Motion Capture Markers | **Tidak** | `actors[].marker_track_path` (`alias: markerTrackPath`) |

### Contoh JSON Minimal (Tervalidasi lewat `RigFilmSpec::validate()`)

```json
{
  "version": 1,
  "mode": "3d-stickman",
  "width": 540,
  "height": 960,
  "fps": 30,
  "renderProfile": "npr_v2",
  "painterlyStrength": 0.25,
  "stage": { "preset": "studio_putih" },
  "actors": [
    {
      "id": "hero",
      "preset": "aria",
      "controlRigKeys": [
        { "t": 0.0, "ease": "in_out_cubic", "crouch": 0.0, "armR": { "raise": 0.2, "bend": 0.2 } },
        { "t": 2.0, "ease": "in_out_cubic", "turnYawDeg": -90.0, "crouch": 0.45, "armR": { "raise": 0.85, "bend": 0.3 }, "legL": { "lift": 0.5, "forward": 0.4 } },
        { "t": 4.0, "ease": "in_out_cubic", "turnYawDeg": 0.0, "crouch": 0.0, "armR": { "raise": 0.2, "bend": 0.2 } }
      ]
    }
  ],
  "timeline": [{ "t": [0.0, 4.0], "actor": "hero", "base": "idle" }],
  "camera": [{ "t": [0.0, 4.0], "mode": "static", "eyePos": [0, 0.9, 2.6], "targetPos": [0, 0.85, 0], "fov": 34 }]
}
```

---

## 3. Pengukuran Baseline G6 (HEAD `7cdb471`)

| Skenario Baseline | Ukuran JSON (byte) | Jumlah Langkah Saat Ini | Catatan |
|---|---|---|---|
| (a) Mendefinisikan 1 gaya rambut baru (mis. kuncir ganda + pegas) | **Tidak bisa tanpa mengubah Rust** (`character_presets.rs` + `character_head.rs` + `scene.rs`) | N/A (butuh edit 3 file `.rs` + kompilasi ulang) | `inlinePartSet` bisa menambah mesh statis, tapi belum mendukung `@palette`, tidak bisa menggantikan enum `HairStyle`, dan tidak punya gerak sekunder posisional. |
| (b) 1 klip gerak 4 detik lewat `controlRigKeys` (contoh minimal di atas, 3 keyframe) | **832 byte** (formatted) / **628 byte** (minified) | 1 tulis `rig-film.json` + 1 panggilan `rig_studio(qa)` + 1 panggilan `rig_studio(preview)` = **3 langkah** | Sudah ringan (`< 4 KiB`), tetapi belum bisa disimpan sebagai klip bernama yang reusable dari `timeline[]`, dan `qa` belum mengembalikan kecepatan sudut / jerk puncak. |
| Ukuran `.aetheria/reference/RIG_API.md` saat ini | **3.797 byte** (`3.71 KiB`) | — | Jauh di bawah batas `16 KiB`, namun kehilangan 7 kemampuan terbuka utama. |
