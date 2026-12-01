# Fase 5 — Visual Quality Regression & Benchmark Suite

Dokumen rencana dan spesifikasi teknis untuk **Fase 5** (Area H: Visual Quality Regression 45% → 100%).

## 1. Tujuan
Setiap perubahan pada interpolator, overlay, interaksi objek, atau renderer dapat diverifikasi secara objektif terhadap baseline deterministik tanpa regresi visual maupun kinematika.

## 2. Delapan Benchmark Scene Standar

| # | Scene | Fokus Pengujian | Metrik Utama |
|---|---|---|---|
| 1 | `character_walk` | Locomotion & foot contact | `ikFootDriftMaxM`, `groundPenetrationMaxM`, kontralateral |
| 2 | `character_gesture` | IK & overlay blending | Root travel terjaga, sudut sendi <= batas, zero NaN |
| 3 | `character_interaction` | Grab, carry, place, release | Jarak kontak tangan-anchor, kontinuitas transform |
| 4 | `object_animation` | Timed transform & attachment | Kontinuitas posisi/rotasi SLERP, zero cycle |
| 5 | `camera_movement` | Tracking, orbit & easing | Kehalusan lintasan kamera & akurasi target |
| 6 | `motion_graphics_2d` | Text, shape, SVG (`window.AM`) | Akurasi nilai channel per-frame & determinisme |
| 7 | `multi_domain_scene` | Sinkronisasi Rig + Object + Camera + 2D | Sinkronisasi timestamp lintas evaluator |
| 8 | `complex_composition` | Timing, blending & resolusi/FPS berbeda | Konsistensi 24fps vs 30fps vs 60fps + pixel hash / IoU |

## 3. Rencana Implementasi
1. **Suite Benchmark Otomatis (`core/aetheria-rig/tests/m6_visual_regression.rs` & `scripts/run-visual-regression.mjs`):**
   - Menyimpan definisi 8 scene standar, konfigurasi kamera, dan baseline numerik + visual (siluet IoU, pixel diff / SSIM, foot sliding, timing accuracy, transform continuity).
   - Menjalankan perbandingan otomatis lintas frame rate (`24/30/60 fps`) dan resolusi (`320×320` vs `540×960`).
2. **Deteksi Regresi & Laporan:**
   - Gagal lantang bila metrik turun di bawah ambang baseline atau determinisme G1/K8 pecah.
   - Menghasilkan ringkasan laporan regresi JSON yang dapat dijalankan ulang kapan saja.

## 4. Perintah Reproduksi & Hasil Verifikasi
```bash
node scripts/run-visual-regression.mjs
```
Suite ini menjalankan:
- `cargo test -p aetheria-motion` (kontrak v1, migrasi v0→v1, registry + cycle check, interpolasi SLERP/Bézier lintas FPS, overlay stack, interaction DAG, dan runtime multi-domain).
- `cargo test -p aetheria-rig --test m6_visual_regression -- --nocapture` (seluruh 8 benchmark standar di atas, termasuk render GPU headless multi-resolusi `256×256` & `180×320` dengan determinisme bit-exact & Silhouette IoU = `1.0`).
