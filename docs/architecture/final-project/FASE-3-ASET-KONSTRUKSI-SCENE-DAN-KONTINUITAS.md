# FASE 3 — Aset, Konstruksi Scene, & Kontinuitas Lintas-Shot

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §3B (Asset Production), §3C (Scene Construction), & §6 (Continuity and Cinematic Consistency)](AETHERIA-FINAL-PROJECT-VISION.md#3b-asset-production)
> **Ketergantungan:** Fase 1 (Asset Bible & Scene/Shot Schema), Fase 2 (Pre-Produksi); terhubung erat dengan `chickxel-extension/FASE-6` (Visual Knowledge & Reference Library).
> **Status awal:** ~45% — modul aset & rig sudah kaya (`PartTree`, `SkinPreset`, `sdf_extrude.rs`, `AtlasPacker`, `generate_image.rs` dengan `style_reference`, `reference_management.rs`, `visual_search.rs`), namun belum terikat pada **Asset/Character Bible film** yang menjamin karakter, kostum, prop, environment, dan pencahayaan konsisten lintas-scene dan lintas-shot.

---

## 1. Tujuan & Definisi Selesai

Membangun lapisan produksi aset dan konstruksi scene yang **reusable dan konsisten di seluruh film**:
1. Karakter, pakaian/aksesori, ekspresi, prop, environment, aset 2D/3D/SVG/teks, serta efek didaftarkan sebagai entitas beridentitas di `assets/bible.json`.
2. Setiap `scene` dan `shot` mereferensikan entitas aset yang sama (bukan menghasilkan karakter baru tiap shot), mewarisi konfigurasi pencahayaan/environment/arah kamera untuk menjaga **kontinuitas spasial & visual** (`§6`).

**Definisi selesai:** Sebuah film minimal 2 scene × 2 shot dapat menggunakan ulang 1 karakter (rig/cutout/2D) dengan variasi ekspresi & kostum terkontrol, environment konsisten, penempatan karakter/objek/kamera yang dapat diedit per scene maupun per shot tanpa memutus keterhubungan proyek.

---

## 2. Ruang Lingkup

### In scope
- **Character & Asset Bible Manager (`§3B`):**
  - Registry entitas kanonik: `CharacterAsset` (rig/blueprint ref, `PartTree` + `SkinPreset` + expression presets + voice profile ID + reference sheets), `EnvironmentAsset`, `PropAsset`, `Vector2dAsset`, `TypographyPreset`, `VfxPreset`.
  - Penegakan *reference image* wajib saat memanggil `generate_image.rs` untuk karakter/lokasi yang sudah punya entri di Bible.
  - Reuse lintas-scene otomatis lewat `reference_management.rs` & `visual_search.rs` (Pilar 7A & 15).
- **Scene & Shot Constructor (`§3C`):**
  - Tool & backend builder yang menyusun hierarki `Scene` → `Environment/Lighting` → `Character/Prop Placements` → `Camera Placement` → `Shot Overrides`.
  - Pewarisan properti level scene ke shot-shot di bawahnya (*scene lighting*, *ambient*, *axis/180-degree camera rule metadata*, *anchor positions*), sambil membiarkan setiap shot diedit independen (`§3C`).
- **Continuity Checker (`§6`):**
  - Verifikasi deterministik lintas-shot: konsistensi `skinPreset`/kostum karakter dalam 1 scene kecuali ada event pergantian eksplisit, konsistensi properti lingkungan/waktu (siang/malam), konsistensi status pegang/taruh prop antar-shot berurutan, dan konsistensi posisi kamera dasar.

### Out of scope
- Penulisan skenario cerita (Fase 2).
- Evaluasi render piksel VLM penuh (Fase 7; fase ini hanya cek kontinuitas struktural/metadata + reference enforcement).

---

## 3. Peta File Aetheria yang Disentuh

| Domain | File Eksisting / Baru | Peran |
|---|---|---|
| Asset & Rig | `core/aetheria-rig/src/{part_tree,cutout_rig,character_blueprint,sdf_extrude,scene,schema}.rs` | Sumber kebenaran struktur karakter 3D/2.5D/cutout & varian skin/ekspresi |
| Referensi & Image Gen | `core/aetheria-engine/src/tool/{generate_image,reference_management,visual_search,rig_studio}.rs`, `studio/{asset_registry,visual_hash}.rs` | Binding otomatis `CharacterAsset` ↔ `styleReference`/turnaround/skin preset |
| Scene Constructor Baru | `core/aetheria-engine/src/studio/film_scene_builder.rs` + tool `tool/film_scene.rs` | Menyusun hierarki scene, penempatan karakter/prop/kamera, dan validasi kontinuitas |
| Kontinuitas Guard | `core/aetheria-engine/src/studio/film_continuity.rs` | Audit kontinuitas karakter/pakaian/prop/pencahayaan/arah kamera antar-shot |

---

## 4. Deliverable & Acceptance Criteria

### Deliverable
1. Engine `Character/Asset Bible` yang menghubungkan aset 2D/SVG/Raster (`reference_management`, `generate_image`) dan aset Rig (`PartTree`, `SkinPreset`, `rig_studio`) di bawah ID tunggal.
2. Scene Constructor & tool `film_scene` untuk menempatkan karakter, objek, environment, pencahayaan, dan kamera pada `SceneSchema` / `ShotSchema`.
3. Modul validasi `film_continuity.rs` + unit test kontinuitas lintas-shot.

### Acceptance Criteria
1. Pembuatan Shot 2 dalam Scene 1 otomatis mewarisi karakter (beserta `skinPreset`/referensi visual), environment, dan pencahayaan Scene 1 tanpa membuat aset duplikat.
2. Mengubah ekspresi karakter atau penempatan kamera pada Shot 2 tetap mempertahankan data Shot 1 secara non-destruktif (`§3C`).
3. Continuity checker mendeteksi mismatch nyata (mis. karakter tiba-tiba ganti kostum di shot berurutan pada scene sama tanpa event ganti kostum, atau prop yang dibawa aktor hilang tanpa pelepasan).
4. Semua pemanggilan `generate_image` untuk karakter yang sudah punya referensi di `bible.json` wajib menyertakan `reference_images` / `style_reference` dari entri Bible tersebut.

---

## 5. Failure Cases & Pengujian

### Failure Cases
1. Asset path di `bible.json` menunjuk file di luar workspace atau file yang sudah terhapus -> terdeteksi segera oleh validator path & freshness, tidak menghasilkan render blank diam-diam.
2. Konflik skala atau coordinate space antara prop SDF/2D dan aktor rig 3D saat scene disusun -> dinormalisasi di `film_scene_builder` lewat `camera_fit` / skala kanonik.
3. Dua shot berturut-turut melanggar kontinuitas spasial (`facing` / prop state) -> dikembalikan sebagai warning/error terstruktur sebelum render.

### Rencana Pengujian
- Unit & integration test Rust pada `film_scene_builder.rs` & `film_continuity.rs` (skenario valid 2-scene 4-shot + minimal 3 skenario pelanggaran kontinuitas).
- Verifikasi tool via `aetheria-engine` test (`rig_studio`, `reference_management`, `film_scene`).

---

## 6. Checklist Eksekusi

- [ ] Sambungkan `AssetBibleSchema` (Fase 1) dengan `asset_registry`, `reference_management`, dan `PartTree`/`SkinPreset`.
- [ ] Enforce auto-injection referensi visual karakter ke `generate_image` saat karakter terdaftar di Bible.
- [ ] Implementasi `film_scene_builder.rs` + tool `film_scene` untuk hierarki scene, placement, lighting, dan camera placement.
- [ ] Implementasi `film_continuity.rs` untuk cek konsistensi karakter/pakaian/prop/environment/lighting lintas-shot.
- [ ] Verifikasi dengan `cargo test -p aetheria-engine` & `cargo test -p aetheria-rig`.
