# Laporan Implementasi Pipeline Raster-to-360° & Turnaround Atlas (F0–F3)

Dokumen ini mencatat implementasi teknis nyata berdasarkan [`RASTER-TO-360-RESEARCH.md`](RASTER-TO-360-RESEARCH.md) pada workspace `e:\JS\ArunakiNexus`. Seluruh klaim kapabilitas mengikuti matriks kejujuran (§13.4) agar agen tidak mengklaim 2.5D tunggal sebagai rekonstruksi 3D belakang penuh.

---

## Ringkasan Jalur & Kemampuan Terpasang

| Tier / Jalur | Implementasi di Repo | Masukan | Keluaran | Klaim Teknis Jujur |
| --- | --- | --- | --- | --- |
| **F0: Perbaikan Vectorizer Ilustrasi** | `core/aetheria-rig/src/raster_vectorize.rs` | 1 PNG/JPG raster (pixel art maupun anime cel-shaded) | SVG + PNG OKLab tanpa blotch outline hitam di area shading | Kontras OKLab lokal menjaga garis wajah tipis; hanya region ink gelap (`l <= DARKNESS_L + 0.06`) diberi outline hitam |
| **F1: Orthographic N-Angle Turnaround Baker + Runtime Hysteresis** | `core/aetheria-rig/src/camera.rs`, `camera_fit.rs`, `turnaround_bake.rs`, `scene.rs`, `rig_studio.rs`, `apps/public/script/aetheria-motion.js` (`AM.pickTurnaroundFrame`, `AM.drawTurnaroundAtlas`) | Aset `.glb`/`.vrm`/prosedural/`blueprint`/`cutout`/`visual_hull` | Sprite sheet transparan `.atlas.png` + `.atlas.json` (`aetheria.turnaround-atlas/v1`) + QA (`pivotDriftPx`, `bboxHeightVarPct`, `missingFrames`, `adjacentSilhouetteIou`) | Kamera ortografis terkunci di Union-AABB menjaga anchor kaki (`<= 1 px`) & skala stabil penuh 360° tanpa wobble |
| **F2: Bridge `image_to_3d` Sidecar** | `core/aetheria-engine/src/tool/image_to_3d.rs` | 1 gambar PNG/JPG workspace + endpoint `AETHERIA_IMAGE_TO_3D_URL` / `sidecarUrl` | File 3D `.glb` + `.provenance.json` + opsional rantai `bake_turnaround` | Memerlukan sidecar 3D eksternal (Pixal3D / Hunyuan3D-2.1 / TripoSR); menolak jujur dengan `[PERIKSA]` bila tidak aktif |
| **F3: Non-AI Multi-View Visual Hull 3D + Ekstensi Cut-out** | `core/aetheria-rig/src/visual_hull.rs`, `cutout_rig.rs` (`threeQuarter`, `back`), `generate_image.rs` (`cutout_back`, `turnaround_sheet`) | 2–12 gambar directional multi-view (`angleDeg`, `pitchDeg`, `imagePath`) | Mesh 3D `.glb` bertesktur atlas proyeksi normal (`front`/`side`/`back`/`3/4`) | Pematungan volume 3D deterministik murni di Rust via interseksi SDF siluet & Naive Surface Nets tanpa halusinasi mata depan di punggung |
| **Tier 3 Stopgap: 2.5D Relief SDF Extrude** | `core/aetheria-rig/src/sdf_extrude.rs` | 1 gambar raster | Mesh `.glb` relief 2.5D + tekstur RGBA solid yang didilatasi anti-bleed | Relief 2.5D depan-belakang simetris; cocok untuk prop/stiker/chibi standee, bukan sisi belakang karakter asimetris |

---

## Verifikasi Ulang (`autonomy/docs-closure`, Topik `T006`)

- `cargo test -p aetheria-rig --lib -- visual_hull sdf_extrude sheet_split auto_rig_hull cutout_rig turnaround_bake decal_paint raster_vectorize` -> **24 passed; 0 failed**.
- `cargo test -p aetheria-engine --lib -- image_to_3d rig_blueprint_cmds rig_studio` -> **5 passed; 0 failed** (menguji jalur mock sidecar `image_to_3d` dan penolakan jujur `[PERIKSA]` bila `AETHERIA_IMAGE_TO_3D_URL` belum dikonfigurasi).
