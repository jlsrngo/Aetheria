# Audit Paritas Blender — `aetheria-rig`

| | |
|---|---|
| **Tanggal** | 2026-11-30 |
| **HEAD acuan** | `93ca8e6` |
| **Working tree** | 19 entri belum di-commit (termasuk `part_*.rs`, `anime_base.rs`, `decal_paint.rs`, `mesh_modifiers.rs`, `silhouette_guide.rs`) — ikut diaudit |
| **Sifat** | Audit statis kode + artefak render yang sudah ada. Tidak ada render baru, tidak ada perubahan kode |
| **Pertanyaan** | “Agar hasilnya setara Blender gimana?” |

---

## 1. Ringkasan eksekutif

**Renderer sudah cukup baik; yang belum setara Blender adalah cara asetnya dibuat.**

Tiga kesimpulan yang menentukan arah:

1. **Aset dari Blender tampil bagus di engine ini.** Turnaround 8 sudut `scratch/vrm_test/Seed-san.vrm` terbaca sebagai karakter anime yang utuh, termasuk dari belakang. Artinya shader, outline, dan skinning glTF bukan hambatan utama.
2. **Karakter prosedural jauh tertinggal, dan penyebabnya geometri.** Tubuh dirakit dari sphere sendi + capsule per segmen yang diikat kaku ke satu tulang. Tidak ada mesh kontinu, tidak ada weight falloff, tidak ada bayangan antar-bagian. Ini yang membuat hasilnya terbaca “boneka”, bukan “karakter”.
3. **Gerbang G7 saat ini melarang perbaikan yang paling dibutuhkan.** G7 mewajibkan render preset lama byte-identik; memperbaiki sRGB, tone mapping, mipmap, atau bayangan pasti mengubah byte. Gate ini harus direvisi bertanggal, atau pipeline baru harus opt-in per scene.

Konsekuensi untuk Rute B: **jangan mulai dari compiler blueprint.** Blueprint di atas mesh tersegmentasi hanya mempercepat produksi karakter yang tetap terlihat seperti mainan. Urutan yang benar: benahi pipeline render (kecil) → bangun tubuh kontinu (besar) → rambut & wajah → material.

---

## 2. Metode dan cakupan

Yang diperiksa:

- **Render:** `core/aetheria-rig/src/renderer.rs`, `shaders/toon.wgsl`, `shaders/outline.wgsl`, `shaders/shadow_25d.wgsl`.
- **Geometri & karakter:** `character.rs`, `character_limbs.rs`, `character_head.rs`, `hand_rig.rs`, `anime_base.rs`, `part_spec.rs`, `part_mesh.rs`, `part_attach.rs`, `mesh_modifiers.rs`.
- **Aset eksternal:** `gltf_model.rs`, `gltf_actor.rs`.
- **Rig & animasi:** `skeleton.rs`, `scene.rs`, `schema.rs`.
- **QA:** `silhouette_guide.rs`, `docs/qa/PART-SPIKE-GERBANG.md`, `scratch/part_spike/baseline.json`.
- **Artefak visual:** `scratch/vrm_test/turnaround_mtoon.png`, `turnaround_painterly.png`, `face_closeup.png`, `scratch/part_spike/baseline_contact_sheet.png`, `m2_ab_sheet.png`.
- **Dokumen arah:** `docs/design/aetheria-blender-lite-engine.md`, `docs/qa/PART-SPIKE-VOCAB.md`.

Tidak termasuk: pengukuran performa GPU baru, render ulang adegan, atau uji model bahasa berbayar (M3).

---

## 3. Bukti utama

### 3.1 Yang sudah setara atau mendekati

| Kapabilitas | Bukti | Catatan |
|---|---|---|
| Cel shading 2-band + terminator lembut | `shaders/toon.wgsl:162-188` | Cukup untuk look Ghibli |
| Rim light + anime sheen + painterly finish | `toon.wgsl:128-143, 171-181` | Sudah ada, tinggal dikendalikan per material |
| Outline inverted hull | `shaders/outline.wgsl` | Lebar per material sudah terbaca dari MToon |
| MSAA 4× | `renderer.rs:14` | Garis outline tidak bergerigi |
| MToon untuk VRM/GLB | `toon.wgsl:111-149`, `gltf_actor.rs:200-250` | Tekstur, alpha cutout, skinning, morph target |
| Humanoid map VRM 0/1, Mixamo, Rigify | `gltf_model.rs:470-514` | Retarget rig eksternal |
| Animasi sekunder | `character_cloth.rs`, spring bone | Kekuatan yang sudah ada |
| QA silhouette | `silhouette_guide.rs:216` | IoU + chamfer OKLab |

### 3.2 Angka baseline yang ada

Dari `scratch/part_spike/baseline.json` (diagnostik, bukan bukti kemiripan):

- `frontIou256 = 0.1987` — siluet prosedural menutup ~20% referensi.
- `chamferRefToRenderOklab100 = 5.92`, `chamferRenderToRefOklab100 = 8.55`.
- Palet dipetakan otomatis per pita vertikal (hair/skin/shirt/pants/shoes).

Angka ini tidak adil untuk `aria` (chibi) versus referensi full-body, tetapi arahnya jelas: pipeline prosedural belum mendekati siluet referensi.

---

## 4. Temuan rinci

### G1 — Sendi tersegmentasi (dampak tertinggi)

**Bukti:** `character_limbs.rs:124-165` merakit lengan/kaki dari `segment_matrix` + sphere di siku/lutut; setiap bagian menjadi `DrawItem` sendiri yang diikat ke satu tulang.

**Dampak:** bahu, siku, lutut, dan pinggang membuka celah atau saling menembus saat dipose. Siluet 3/4 dan profil berubah menjadi “action figure”. Blender memakai satu mesh kontinu dengan bobot halus; inilah pembeda visual terbesar.

**Perbaikan:** SDF tubuh (gabungan capsule/ellipsoid) → *surface nets* deterministik → satu mesh 8–15k vertex → auto weight maksimal 4 pengaruh. Aksesori hard-surface tetap memakai `PartSetSpec`.

---

### G2 — Tidak ada bayangan dan ambient occlusion

**Bukti:** satu-satunya pass bayangan adalah `shadow_25d.wgsl` (quad kontak radial). Tidak ada shadow map directional, tidak ada SSAO, tidak ada occlusion map.

**Dampak:** kontak lengan–torso, rambut–dahi, dagu–leher, dan tas–pinggang tidak punya bayangan. Bagian terlihat ditempel, bukan menyatu. Ini gap visual kedua terbesar.

**Perbaikan:** shadow map 2048 + PCF 3×3, lalu SSAO ringan. Keduanya cukup di wgpu tanpa dependensi baru.

---

### G3 — Pipeline warna belum dikelola

**Bukti:**

- Target render `wgpu::TextureFormat::Rgba8Unorm` (`renderer.rs:260`), bukan `Rgba8UnormSrgb`.
- Tekstur di-upload sebagai `Rgba8Unorm` (`renderer.rs:597`), padahal tekstur glTF menurut spec adalah sRGB.
- Tidak ada tone mapping (tidak ada AgX/Filmic/exposure).

**Dampak:** pencampuran cahaya dilakukan pada nilai yang tidak konsisten, lalu ditulis tanpa encoding. Kontras bayangan dan gradasi bergantung pada kebetulan nilai aset. Untuk still bisa terlihat “oke”; untuk video dan perubahan cahaya terasa kusam dan banding.

**Perbaikan:** `Rgba8UnormSrgb` + tone curve + opsi `renderProfile` agar render lama tetap identik.

---

### G4 — Tidak ada mipmap dan anisotropic filtering

**Bukti:** `mip_level_count: 1` (`renderer.rs:594`), sampler linear tanpa `anisotropy` (`renderer.rs:476-481`).

**Dampak:** tekstur wajah 1024² yang mengecil ke ~200 px berkedip saat kamera bergerak. Dalam video, shimmer ini penanda “murah” yang lebih kuat daripada still.

**Perbaikan:** mipmap chain + anisotropic 8×. Murah, dampak besar untuk output video.

---

### G5 — Material hanya satu tekstur + dua warna

**Bukti:** `DrawItem` hanya memuat `base_color`, `shadow_color`, `outline_color`, `outline_width`, `rim_strength`, `fog_strength`, `texture_key` (`renderer.rs:55-67`). `gltf_model.rs` hanya membaca `pbr.base_color_factor()` + base color texture + alpha mode.

**Dampak:** tidak ada normal map, roughness, metallic, emissive, occlusion, atau blend mode per material. Look anime yang kaya di Blender datang dari lapisan material (base, shadow tint, rim, specular, overlay), bukan dari cabang shader.

**Perbaikan:** perluas `DrawItem` dan loader glTF dengan roughness/spec/emissive/normal key; tambahkan `MaterialSpec` deklaratif untuk parts.

---

### G6 — Rambut masih shell, belum kartu

**Bukti:** `HairStyle` hanya `None`, `Afro`, `NeatPart`, `SweptBack`, `Hijab`, `Ponytail`, `Jambul` (`character_presets.rs:9-17`); `character_head.rs` membangun silhouette shell.

**Dampak:** tidak ada hair card ber-alpha, tidak ada depth sorting, tidak ada highlight anisotropik. Dari belakang rambut terbaca sebagai helm.

**Perbaikan:** `hair_cards.rs` — kartu dari guide scalp, alpha dari `decal_paint`, sorting deterministik, highlight anisotropik di shader.

---

### G7 — Wajah masih patch 2D

**Bukti:** `anime_base.rs` sudah punya kepala dengan shape key dan UV planar 1:1 (`anime_base.rs:89`), plus tekstur wajah `tiny-skia` (`anime_base.rs:199`). Namun hidung, brow, kelopak, dan telinga belum menjadi geometri; wajah adalah patch datar/melengkung.

**Dampak:** profil dan 3/4-belakang adalah sudut paling rawan. Dokumen desain sendiri (`docs/design/aetheria-blender-lite-engine.md` §0.1) menyebut ini kesulitan inti.

**Perbaikan:** volume hidung/brow/bibir menyatu ke kepala (SDF yang sama dengan G1), patch 2D hanya untuk mata/mulut, plus parallax ringan.

---

### G8 — Rig 22 tulang, tanpa twist/korektif

**Bukti:** `BoneId` 22 nama (`skeleton.rs:11-33`); tangan prosedural (`hand_rig.rs`), bukan skinned; tidak ada twist bone, corrective shape key, atau facial rig selain morph target/viseme.

**Dampak:** gerak ekstrem akan memecah deformasi walau mesh sudah kontinu. Untuk pose dance/TikTok, batas ini cepat terlihat.

**Perbaikan:** twist bone di lengan/paha, corrective shape key untuk bahu/siku, IK bake untuk kaki.

---

### G9 — Gerbang G7 memblokir perbaikan render

**Bukti:** `docs/qa/PART-SPIKE-GERBANG.md:17` — “render preset yang sama **tanpa** spec bagian = hash byte identik dengan sebelum perubahan”.

**Dampak:** P0 (sRGB, tone mapping, mipmap, shadow) otomatis melanggar G7. Gate yang didaftarkan untuk melindungi regresi justru mengunci kualitas pada level sekarang.

**Pilihan:**

- **A. Revisi G7 bertanggal oleh owner** — izinkan perubahan pipeline dengan bukti visual sebelum/sesudah.
- **B. Opt-in per scene** — `renderProfile: "legacy" | "npr-v2"`; hash lama tetap identik, scene baru memakai pipeline baru.

Rekomendasi: **B**, karena menjaga G7 tetap sah sekaligus membuka jalan perbaikan.

---

## 5. Skor per dimensi

Skala 1–5, dibandingkan dengan aset VRM yang dibuat di Blender dan dirender engine ini.

| Dimensi | Sekarang | Acuan VRM/Blender | Catatan |
|---|---|---|---|
| Silhouette & proporsi | 2 | 5 | primitif + sphere sendi |
| Deformasi sendi | 1 | 5 | rigid per tulang |
| Material & tekstur | 2 | 5 | 1 tekstur, tanpa lapisan PBR |
| Lighting & bayangan | 2 | 5 | 1 directional, tanpa shadow/AO |
| Rambut | 1 | 4 | shell, bukan kartu |
| Wajah 360° | 2 | 4 | patch 2D, profil rawan |
| Animasi sekunder | 4 | 4 | spring bone + verlet cloth |
| Color management | 1 | 5 | Unorm, tanpa tonemap |
| Authoring aset | 1 | 5 | belum ada sculpt/UV/bake |
| **Rata-rata** | **1,8** | **4,7** | |

---

## 6. Tiga tingkat “setara Blender”

| Tingkat | Isi | Realistis? |
|---|---|---|
| **1. Paritas tampilan gaya rumah** | Mesh kontinu, rambut kartu, bayangan, color management, material berlapis | **Ya** — inilah target yang layak |
| **2. Paritas aset umum** | Karakter apa pun dari JSON, setara hasil sculpt/retopo/UV/bake manusia | **Tidak** — sama dengan membangun DCC penuh |
| **3. Cukup untuk konten TikTok** | VRM sudah; prosedural belum | Hampir, setelah P0–P1 |

Batas keras yang perlu diakui: tidak ada boolean, sculpt brush, UV unwrap, atau texture bake. Empat hal itu yang membuat Blender menjadi Blender. Menyamainya butuh bulan, bukan minggu.

---

## 7. Rencana prioritas

### P0 — Pipeline render (kecil, dampak besar)

| Item | Verifikasi |
|---|---|
| `renderProfile` + target sRGB + tone curve | Turnaround 8 sudut sebelum/sesudah; hash profil legacy tetap |
| Mipmap + anisotropic 8× | Bandingkan frame bergerak; tidak ada shimmer |
| Shadow map 2048 + PCF, SSAO ringan | Kontak lengan–torso dan rambut–dahi terlihat |
| Perluas material (`roughness`, `spec`, `emissive`, `normal`) | Material VRM terbaca; tidak ada regresi warna |

Gate: `cargo test -p aetheria-rig --lib`; G7 hanya untuk profil `legacy`.

### P1 — Tubuh kontinu (dampak terbesar)

| Item | Verifikasi |
|---|---|
| `body_sdf.rs`: SDF capsule/ellipsoid → surface nets deterministik | Dua proses menghasilkan hash mesh identik |
| `auto_weight.rs`: bobot dari jarak ke segmen tulang, maks 4 | `walk` 120 frame tanpa celah; G4 jangkar tetap lulus |
| Ganti tubuh prosedural; aksesori tetap `PartSetSpec` | Turnaround 360°; vertex ≤ 20k |

### P2 — Rambut & wajah

| Item | Verifikasi |
|---|---|
| `hair_cards.rs` + alpha sorting + highlight anisotropik | 8 sudut, tidak ada kartu terbalik |
| Hidung/brow/bibir/telinga menyatu ke kepala | Profil 90° dan 135° tidak “pesek” |
| Patch mata dengan parallax | Kedip dan tatapan tetap benar di 3/4 |

### P3 — Material & animasi lanjutan

| Item | Verifikasi |
|---|---|
| Atlas UV + bake decal ke tekstur | Decal tidak lagi bergantung pada tekstur per bagian |
| Twist bone + corrective shape key | Pose ekstrem tanpa pinch |
| IK bake untuk kaki | Kontak kaki stabil di permukaan miring |

---

## 8. Yang tidak diverifikasi

- Tidak ada render baru dalam audit ini; semua bukti visual berasal dari artefak `scratch/` yang sudah ada.
- Tidak ada pengukuran waktu GPU atau performa shadow map.
- Tidak ada uji model bahasa berbayar (M3); protokolnya masih menunggu `"GO M3 <anggaran maks>"`.
- Klaim “tampil bagus” untuk `Seed-san.vrm` bersifat penilaian visual, bukan metrik.
- Gate G1–G8 belum dijalankan ulang; statusnya masih menunggu pengesahan owner di STOP-0.

---

## 9. Keputusan yang diminta

1. **G7:** revisi bertanggal, atau `renderProfile` opt-in? (Rekomendasi: opt-in.)
2. **Target gaya:** satu gaya rumah yang dipoles 360°, atau variasi bebas? (Rekomendasi: gaya rumah.)
3. **Urutan:** setuju mulai dari P0, lalu P1? P0 bisa selesai dalam hitungan hari dan membuat perbaikan geometri langsung terlihat adil.

---

## Lampiran A — Peta file

| Berkas | Peran dalam audit |
|---|---|
| `core/aetheria-rig/src/renderer.rs` | Format target, sampler, MSAA, `DrawItem` |
| `core/aetheria-rig/src/shaders/toon.wgsl` | Cel shading, MToon, painterly, fog |
| `core/aetheria-rig/src/shaders/outline.wgsl` | Inverted hull |
| `core/aetheria-rig/src/shaders/shadow_25d.wgsl` | Kontak shadow + backdrop |
| `core/aetheria-rig/src/character_limbs.rs` | Segmentasi tubuh |
| `core/aetheria-rig/src/character_head.rs` | Rambut shell |
| `core/aetheria-rig/src/anime_base.rs` | Kepala + tekstur wajah |
| `core/aetheria-rig/src/gltf_model.rs` | Cakupan material glTF |
| `core/aetheria-rig/src/gltf_actor.rs` | Skinning + morph target |
| `core/aetheria-rig/src/skeleton.rs` | 22 `BoneId` |
| `core/aetheria-rig/src/silhouette_guide.rs` | IoU + chamfer |
| `docs/qa/PART-SPIKE-GERBANG.md` | Gate G1–G8, termasuk G7 |
| `docs/design/aetheria-blender-lite-engine.md` | Arah sculpt/paint native |

## Lampiran B — Perintah verifikasi yang disarankan

```bash
# Unit test engine (debug, tanpa --release)
cargo test -p aetheria-rig --lib

# Turnaround 8 sudut untuk aset acuan
cargo run -p aetheria-rig --example vrm_360_turnaround -- --model scratch/vrm_test/Seed-san.vrm

# Baseline silhouette (diagnostik)
cargo run -p aetheria-rig --example part_spike -- baseline --ref <path-referensi>
```

Semua dijalankan pada build debug incremental sesuai `AGENTS.md` §3.3.
