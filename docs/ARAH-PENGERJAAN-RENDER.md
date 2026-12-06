# Aturan & Arah Pengerjaan Aetheria Render (WAJIB)

Dokumen ini adalah pedoman permanen untuk pengembangan mesin rendering & lookdev **Aetheria Render** (`core/aetheria-render`) sebagai pasangan visual dari 3 kernel pure-CPU (**Forma**, **Rig**, **Motion**).

---

## 1. Visi Multi-Style & Urutan Prioritas

`core/aetheria-render` adalah **satu-satunya GPU renderer (`wgpu`/WGSL) & glTF/VRM runtime** di AetheriaNexus. Dilarang membuat renderer kedua atau memindahkan perhitungan geometri/rigging/fisika ke dalam renderer (jalur studio HTML5/CDP preview yang sudah ada tetap dijaga sebagai lapisan kompatibilitas UI/video, bukan renderer geometri 3D kedua).

Target gaya visual didukung secara multi-style melalui profil material/shader di atas pipeline yang sama, dengan urutan prioritas pengerjaan:

1. **Prioritas #1 — Anime Film Halus (ala Genshin Impact / Makoto Shinkai / VRM Modern):**
   - Permukaan bersih, lembut, sinematik — **bukan** kartun kasar ber-outline hitam pekat atau warna plastik rata.
2. **Prioritas #2 — 3D Stylized (ala Pixar / Disney):**
   - Subsurface scattering lembut, rim light sinematik, proporsi ekspresif, tanpa outline tinta.
3. **Prioritas #3 — Semi-Realistis (PBR-lite):**
   - Roughness/metallic PBR, micro-normal, pantulan lingkungan lembut, tanpa cel-banding keras.

---

## 2. 4 Pilar Kualitas Visual Anime Film Halus (Prioritas #1)

Setiap peningkatan shader, material, atau tekstur karakter di `core/aetheria-render` wajib mengarah pada 4 pilar berikut:

1. **Colored Thin Outline (`outline.wgsl`):**
   - Garis tepi harus tipis (1–2.5 mm efektif, jarak-adaptif) dan **berwarna gelap senada dengan warna material (`base_color`)**, bukan hitam pekat tebal yang membuat karakter terlihat seperti mainan/kartun.
2. **Warm Terminator & Soft Cel-Ramp (`toon.wgsl`):**
   - Perbatasan antara area terang dan bayangan diberi pita **warm subsurface terminator** tipis (terutama untuk kulit & kain) sehingga transisi cel-shading tampak hidup dan hangat ala anime film, bukan patah kaku 2 warna.
3. **Hair "Angel Ring" Specular + Directional Fresnel Rim Light (`toon.wgsl`):**
   - Highlight specular pita lembut pada rambut/logam dan rim light Fresnel tajam yang mengikuti sisi datang cahaya utama (*lit-side rim*), menjaga siluet karakter terbaca jelas di segala latar.
4. **Wajah & Mata Anime Berlapis + Gradasi Material (`face_atlas.rs`, MToon UV):**
   - Mata anime wajib berlapis (sklera berbayang atas, iris gradasi 3-lapis gelap→utama→cahaya bawah, pupil lembut, *catchlight* ganda, bulu mata atas melengkung tegas, kelopak atas, dan rona pipi lembut) — dilarang memakai bola mata hitam polos untuk karakter utama.
   - Pakaian & rambut mendorong pemakaian gradasi/tekstur UV (MToon) agar tidak terlihat rata seperti plastik.

---

## 3. Batas Tanggung Jawab (Dilarang Dicampur)

- **Forma (`core/forma-core` + `core/forma-lang`)**: membangun & menghaluskan geometri 3D (`PolyMesh`).
- **Rig (`core/rig-core` + `core/rig-lang`)**: tulang *arbitrary*, IK/drivers, dan skinning DQS/LBS.
- **Motion (`core/motion-core` + `core/motion-lang`)**: trajektori, simulasi fisika (`PhysicsWorld`, `ClothSim`), dan timeline deterministik.
- **Render (`core/aetheria-render`)**: **hanya** GPU rendering (`wgpu`/WGSL), lookdev/shader multi-style, `face_atlas`, glTF/VRM runtime, kamera, lighting, dan jembatan `rig_core_bridge`.

---

## 4. Disiplin Kompatibilitas

- Profil `RenderProfile::Legacy` tetap dijaga untuk regresi golden lama.
- Peningkatan kualitas visual Genshin-style / anime film halus diterapkan pada jalur modern (`RenderProfile::NprV2` & `RenderProfile::NprV3`) serta `face_atlas.rs`.
- Setiap perubahan shader WGSL wajib lulus validasi `naga` (0 error) dan `cargo test -p aetheria-render`.
