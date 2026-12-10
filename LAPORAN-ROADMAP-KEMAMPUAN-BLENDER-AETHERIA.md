# Laporan Roadmap Peningkatan Kemampuan Aetheria Menuju Setara Blender

**Tanggal:** 9 Desember 2026  
**Ruang Lingkup:** Rencana peningkatan 4 pilar domain inti (`Forma + Hullyeah`, `BoneDry + Rig Core + Motion Core`, `Material Core + aetheria-render + Jolteon`, serta `Studio UI`) untuk mendekati kapabilitas produksi 3D setara Blender tanpa melanggar aturan *single-authority* (`docs/ARCHITECTURE.md`).

> **Catatan:** Pilar penyambungan kabel pipeline antar-kernel pada `LAPORAN-AUDIT-KONEKTIVITAS-PIPELINE-KARAKTER.md` telah dikeluarkan dari daftar kerja karena sudah diselesaikan.

---

## Ringkasan Posisi Saat Ini

Secara fondasi, seluruh komponen padanan mesin Blender sudah tersedia di masing-masing crate otoritatif Aetheria:

| Domain Blender | Otoritas di Aetheria | Fondasi yang Sudah Ada |
|---|---|---|
| **Modeling, Sculpt & Geometry Nodes** | `core/geometry` (`src/core/*`, `src/lang/*`), `core/conditioning` | `PolyMesh` presisi `f64`, CSG BVH, loft/sheet/sweep, SDF, `quad.rs`, `repair.rs`, `remesh.rs`, `uv.rs` |
| **Rigging, Deformasi & Animasi** | `core/bonedry-*`, `core/rig-core`, `core/motion-core` | Auto-rig, GVB, CoR, DQS/LBS, `constraints.rs`, `skin_metrics.rs`, JoltPhysics, XPBD cloth |
| **Shader, Baking & Rendering** | `core/material-core`, `core/aetheria-render`, `core/jolteon-cpu` | Material IR DAG, `paint.rs`, `bake.rs`, 7 WGSL shader (`toon`, `shadow_25d`, `outline`), `path_cycles.rs`, `fast_eevee.rs` |
| **Viewport & Direct Editing** | `apps/` + `core/aetheria-engine/src/studio/` | `StudioPreview`, `RigStudioPanel`, `UnifiedCharacterStudioPanel`, `RigMannequinModal`, `Timeline`, `MotionEditorSuite` |

Agar kualitas dan fleksibilitas produksinya mendekati Blender, pengembangan difokuskan langsung di masing-masing *owner crate* pada 4 pilar berikut.

---

## 1. Perdalam Modeling, Sculpt & Retopology (`core/geometry`, `core/conditioning`)

**Tujuan:** Meningkatkan kualitas bentuk organik, detail mekanikal/hard-surface, pemodelan non-destruktif, dan topologi quad siap animasi.

### A. Operasi Organik & Hard-Surface Tingkat Tinggi (`core/geometry/src/core/`)
- **Anatomi & Organik (`surfaces.rs`, `primitives.rs`, `sdf.rs`):**
  - Tambahkan primitif/kompositor organik parametrik dengan transisi mulus (otot/limb blend, lipatan sendi, fillet SDF adaptif, dan *variable-radius blending*).
  - Perkuat *declarative sculpting* (`deform.rs`) dengan brush volume-preserving (clay strips, pinch lipatan tajam, cloth/crease fold, dan symmetrize topologi).
- **Garment & Lipatan Kain (`primitives.rs`, `surfaces.rs`):**
  - Tambahkan generator panel pola kain (*garment panels*), keliman (*seam/hem*), ketebalan (*solidify* dengan bevel tepi), dan lipatan prosedural terarah.
- **Hard-Surface Detail:**
  - Perkuat bevel variabel/chamfer multi-segmen tahan artefak di sudut valensi tinggi, array/mirror/lattice/curve-deform presisi, dan boolean berbasis `SoS` (`boolean.rs`) untuk potongan panel kompleks.

### B. Modifier Stack Non-Destruktif di `core/forma-lang`
- Kembangkan `core/forma-lang/src/pipeline.rs` dan `session.rs` agar mendukung graf/tumpukan modifier non-destruktif (mirip konsep *Modifier Stack* / *Geometry Nodes* di Blender):
  - Setiap operasi menyimpan parameter & *lineage* (`LineageId` + `FaceSelector`/`EdgeSelector`) sehingga parameter awal (lebar bevel, jumlah segmen, ketebalan shell, offset boolean) dapat diubah ulang tanpa membangun ulang mesh dari nol.
  - Pertahankan sifat deterministik dan snapshot transaksional (`Arc` rollback) agar aman diedit oleh LLM maupun UI Studio.

### C. Auto-Retopo Quad Bersih (`core/hullyeah-core`)
- Tingkatkan `core/hullyeah-core/src/quad.rs` dan `remesh.rs`:
  - Arahkan *quad flow* mengikuti fitur kelengkungan utama (*curvature-aligned edge loops*) di area artikulasi karakter (bahu, siku, lutut, wajah/mulut/mata).
  - Kurangi *pole* bervalensi ekstrem di zona deformasi tinggi dan pastikan hasil retopo tetap menjaga batas *UV seam* / material ID.

---

## 2. Lengkapi Deformasi, Rigging & Animasi (`core/bonedry-*`, `core/rig-core`, `core/motion-core`)

**Tujuan:** Menyamai kelengkapan alat rigging karakter produksi Blender (ekspresi wajah, koreksi volume, kontrol animator penuh, dan verifikasi kualitas otomatis).

### A. Blendshapes / Shape Keys (`core/rig-core`, `core/bonedry-bind`)
- Tambahkan representasi dan evaluator **morph targets / shape keys** di `core/rig-core/src/skinning.rs` dan `rig_scene.rs`:
  - **Facial Blendshapes:** dukungan ekspresi standar (misal set ARKit/FACS dasar: blink, smile, brow, jaw/viseme untuk sinkronisasi dengan `core/voicebox/`).
  - **Pose-Driven Corrective Shapes:** *Corrective Shape Keys* yang aktif otomatis berdasarkan sudut rotasi tulang (misal menjaga volume bahu, siku, pinggul, dan lutut saat menekuk ekstrem di atas efek DQS/LBS).

### B. Constraint Lengkap untuk Animator & Solver (`core/rig-core/src/constraints.rs`, `core/bonedry-solve`)
- Lengkapi sistem constraint selain IK dasar:
  - **IK/FK Seamless Snap:** konversi bolak-balik posisi pose FK ↔ target IK pada frame tertentu tanpa loncatan visual.
  - **Pole Target & Aim/Track-To:** kontrol arah tekukan lutut/siku dan tatapan mata/kepala.
  - **Parent Space Switching & Copy Transforms:** perpindahan parent dinamis (misal tangan menempel ke objek/senjata lalu kembali ke ruang tubuh/dunia), `LimitRotation`/`LimitLocation`, serta *Twist Bone* distribusi rotasi lengan/betis (`bonedry-bind/src/twist.rs`).

### C. Loop Evaluasi Kualitas Kulit Otomatis (`core/bonedry-bind/src/skin_metrics.rs`, `core/motion-core`)
- Jadikan `skin_metrics.rs` sebagai gerbang umpan balik otomatis setelah binding:
  - Uji rig pada pose ekstrem standar (T-pose, squat, angkat lengan penuh, putar torso) untuk mendeteksi *volume collapse*, *self-intersection*, atau bobot skinning bocor.
  - Kembalikan metrik terukur untuk penyetelan otomatis parameter GVB/CoR/smooth weights di `bonedry-bind` maupun koreksi dari Agent/Studio.
  - Perkuat blending multi-track, *root motion*, kontak kaki anti-slip, dan interaksi fisik `jolt_physics.rs` + `xpbd_softbody.rs` di `core/motion-core`.

---

## 3. Tingkatkan Lookdev, Material & Rendering (`core/material-core`, `core/aetheria-render`, `core/jolteon-cpu`)

**Tujuan:** Menghasilkan tampilan visual setara render produksi Blender (EEVEE untuk viewport/anime real-time dan Cycles untuk raytracing offline).

### A. Material Graph Prosedural & 3D Baking (`core/material-core`)
- Perkaya `core/material-core/src/{ir.rs,procedural.rs,generators.rs,filters.rs,bake.rs}`:
  - Tambah node prosedural baru (Worley/Voronoi 3D, Musgrave/ridge noise, triplanar projection, curvature/AO/thickness-driven smart masks memakai `geometry::surface_signals`).
  - Dukung baking peta lengkap resolusi tinggi (Albedo, Normal tangent-space, Roughness, Metallic, AO, Emissive, serta SDF Shadow/MatCap masks khusus gaya *Smooth Anime Film*).
  - Manfaatkan `core/material-core/src/paint.rs` sebagai fondasi *3D texture painting* berbasis UV/surface-view.

### B. Lighting, Shadow, GI & Post-Processing GPU (`core/aetheria-render`)
- Tingkatkan kapabilitas `core/aetheria-render` (tetap sebagai *pure leaf `wgpu` crate* tanpa dependency domain kernel):
  - **Anime & Stylized (#1 Priority):** bayangan wajah/rambut bebas artefak (*face SDF shadow map*, *hair specular ribbon*), kontrol ketebalan garis tepi adaptif jarak kamera di `outline.wgsl` / `gbuffer_outline.wgsl`, dan *rim light* terarah per karakter.
  - **Lighting & GI Real-Time:** *cascaded shadow maps* (CSM) atau *PCSS soft shadows*, *screen-space ambient occlusion / GI* ringan, *reflection probes / IBL*, serta *bloom*, *depth of field*, *tonemapping* (AgX/ACES/Filmic), dan *color grading* di `oklab.rs` / post-process pass.

### C. Offline Path-Tracing & Parity Lookdev (`core/jolteon-cpu`)
- Perdalam `core/jolteon-cpu/src/{path_cycles.rs,bsdf.rs,fast_eevee.rs,postfx.rs,filmic_lut.rs}`:
  - Tingkatkan konvergensi *denoising* dan *importance sampling* pada `path_cycles.rs` (OpenPBR / Principled BSDF, subsurface scattering untuk kulit/kain tipis, transmisi/kaca, dan hair BSDF).
  - Jaga konsistensi warna dan pencahayaan antara preview cepat `aetheria-render` (`wgpu`) dan render final `jolteon-cpu`.

---

## 4. Beri Direct Manipulation di Studio (`apps/` + `core/aetheria-engine/src/studio/`)

**Tujuan:** Menutupi keterbatasan workflow berbasis prompt semata dengan alat edit interaktif langsung di viewport 3D — namun semua perubahan tetap tersimpan kembali ke IR deterministik (`Forma`, `Rig`, `Motion`, `Material`), bukan menumpuk state liar di browser.

### A. Gizmo Transformasi Objek & Pose Bone (`StudioPreview.tsx`, `RigMannequinModal.tsx`, `MannequinViewport.tsx`)
- Tambahkan gizmo 3D interaktif (`Translate`, `Rotate`, `Scale`, lokal/global space, snap grid/sudut) di viewport untuk:
  - Menggeser/memutar/menskalakan komponen scene (`UnifiedScene`) atau target IK/FK bone secara langsung dengan mouse.
  - Mengirim delta edit terstruktur ke backend `studio/unified_scene_bridge.rs` agar tersimpan balik ke state IR (`Forma` / `Rig` / `Motion`) lengkap dengan undo/redo transaksional.

### B. Sculpt Brush & Edit Topologi Lokal di Viewport
- Bangun mode *Direct Sculpt* ringan di UI yang meneruskan titik raycast BVH (`render-cpu` / `geometry::bvh`) + radius/kekuatan kuas menjadi operasi sculpt deklaratif (`geometry::deform`) sehingga hasil pahatan mouse tetap terekam dalam riwayat transaksi IR.

### C. Weight Painting & Material/Texture Painting Interaktif
- **Weight Paint Mode:** tampilkan heatmap bobot tulang langsung di mesh dan izinkan sapuan kuas tambah/kurang/smooth weight yang memodifikasi data skinning `rig-core` + dicek ulang lewat `bonedry-lint` / `skin_metrics`.
- **Material & Texture Paint Mode:** sambungkan sapuan kuas viewport ke `core/material-core/src/paint.rs` untuk melukis mask wear, blush wajah, atau detail warna langsung di permukaan model 3D.

### D. Keyframe & F-Curve Editor Lengkap (`apps/src/components/studio/timeline/MotionEditorSuite.tsx`)
- Kembangkan `MotionEditorSuite.tsx` dan `motionCurveMath.ts` menjadi *Dope Sheet* + *Graph/Curve Editor* penuh:
  - Edit handle Bezier tangent, easing, copy/mirror pose antar frame, dan scrubbing sinkron dengan simulasi `Motion Core` + track audio `Voicebox`.
  - Setiap editan kurva langsung menulis ulang track di `Universal Motion IR` sehingga bisa dikombinasikan bolak-balik dengan revisi dari Agent/LLM.

---

## Catatan Kepatuhan Arsitektur

Seluruh pengembangan pada 4 pilar di atas wajib mengikuti aturan `AGENTS.md` dan `docs/ARCHITECTURE.md`:
1. **Fix at the Owner:** perubahan algoritma wajib ditaruh di crate pemilik domainnya (`forma-core`, `hullyeah-core`, `bonedry-*`, `rig-core`, `motion-core`, `material-core`, `aetheria-render`, `jolteon-cpu`), bukan membuat solver duplikat di `aetheria-engine` atau JavaScript di `apps/`.
2. **Isolasi Pure-Leaf Renderer:** `core/aetheria-render` tidak boleh mengimpor crate domain kernel mana pun.
3. **Single Scene Authority:** `UnifiedScene` tetap menjadi satu-satunya pemilik state scene aktif yang melayani baik Agent/LLM maupun alat manipulasi langsung di Studio UI.

---

> **Status Terkini:** Implementasi inti lintas 4 pilar di crate Rust otoritatif (`render-cpu`, `material`, `rigging`, `geometry`, `conditioning`, `render-gpu`, `motion`, `scene-core`, `studio-host`, `llm-runtime`) telah dijalankan dan dicatat rinci pada [`LAPORAN-IMPLEMENTASI-LANJUTAN-BLENDER-HEADLESS.md`](LAPORAN-IMPLEMENTASI-LANJUTAN-BLENDER-HEADLESS.md) §4.
