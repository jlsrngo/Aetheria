# Temuan & Roadmap Pengembangan: Anatomical Control Rig vs Motion Capture Markers

Dokumen ini merangkum temuan evaluasi visual dan rencana pengembangan lanjutan untuk sistem animasi karakter 3D (`.vrm` / `.glb`) di `core/aetheria-rig/` dan `core/ref_extractor/`.

---

## 1. Status Saat Ini (Terverifikasi)

1. **Anatomical Control Rig** (`core/aetheria-rig/src/control_rig.rs`, commit `e9ed7e8`)
   - LLM mengarahkan keyframe `controlRigKeys` di `rig-film.json` (`turnYawDeg`, `crouch`, `leanForward`, `leanSide`, `chestTwist`, `hipSway`, `headYaw/Pitch/Roll`, `armL/R`, `legL/R`).
   - Engine Rust menegakkan engsel siku/lutut 1-DOF ketat, anti-clipping dada otomatis, 2-Bone Foot IK *ground-lock*, F-Curve *easing*, serta sinkronisasi rotasi root VRM.
   - **Hasil evaluasi:** pose tegas, bertenaga, mulus, tanpa kaki terbalik maupun *clipping*.

2. **LLM-Guided Motion Capture Markers v1** (`core/ref_extractor/marker_tracker.py` & `core/aetheria-rig/src/marker_solver.rs`, commit `6154de6`)
   - LLM menandai 13 marker anatomis di frame kunci menggunakan grid koordinat (`--grid-sheet`), lalu *bidirectional pyramidal Lucas-Kanade Optical Flow* melacak seluruh video menjadi `markers.json`, yang dibaca `marker_solver.rs` (juga tersedia via `markerTrackPath` di `rig-film.json`).
   - **Hasil evaluasi:** berhasil menstabilkan segmen profil `-90°` yang sebelumnya rusak/terbalik pada deteksi pose mentah, **namun masih banyak detail gerakan cepat dan nuansa tubuh yang hilang** dibanding `control_rig.rs`.

---

## 2. Akar Masalah: Mengapa Banyak Gerak Hilang di Marker Pipeline v1

1. **Pakaian polos + jarak anchor terlalu renggang (~1,2 detik):**
   - Optical flow OpenCV bergantung pada tekstur piksel. Pada karakter berbaju polos dan tarian cepat (2–3 hentakan per detik), posisi titik di antara dua anchor cenderung ter-rata-rata (*oversmoothed*) sehingga *bounce* dan hentakan cepat hilang.
2. **Dimensi gerak yang belum dipetakan di `marker_solver.rs` v1:**
   - `chest_twist` (puntiran bahu terhadap pinggul / *counter-rotation*) dan `head_pitch` (anggukan kepala) masih statis `0.0`.
   - `lean_forward` (bungkuk ke depan) hanya diaproksimasi dari `crouch * 0.25`, sehingga postur bungkuk dalam saat posisi menyamping masih terlihat terlalu tegak.
   - `turn_yaw_deg` diredam filter EMA (`0.35`) sehingga putaran badan cepat menjadi tumpul/terlambat.
3. **Belum ada ekstraksi *motion peak* + F-Curve *easing*:**
   - Sampling linear 180 frame mentah membuat gerakan terasa lebih lembek dibanding keyframe puncak dengan *easing* (`in_out_cubic`, *anticipation*, *overshoot*) seperti pada `control_rig.rs`.

---

## 3. Rencana Pengembangan Lanjutan

### A. Perkaya `Anatomical Control Rig` (`control_rig.rs`)
Menambah dimensi gerak yang saat ini belum tersedia agar LLM bisa menyutradarai animasi orisinal secara penuh:
- `jumpHeight`: lompatan / fase melayang kedua kaki dengan busur gravitasi (melepas *ground-lock* secara terkendali saat melompat).
- `shoulderShrugL` / `shoulderShrugR`: naik-turun klavikula/bahu untuk aksen tarian dan emosi.
- `handPoseL` / `handPoseR`: pose jari independen per tangan (*fist*, *open*, *point*, *peace*, *relax*).
- `lookAtCamera`: menjaga orientasi mata/kepala tetap melirik kamera meskipun badan berputar `±90°`.

### B. Pulihkan Semua DOF Hilang & Konversi ke `controlRigKeys` (`marker_solver.rs`)
- Hitung `lean_forward` nyata dari sudut kemiringan tulang belakang (`pelvis -> chest`) saat profil serta rasio pemendekan torso.
- Hitung `chest_twist` dari selisih orientasi garis bahu terhadap garis pinggul, dan `head_pitch` dari elevasi relatif `head` terhadap `chest`.
- Tambahkan ekstraktor **keyframe puncak gerak (*motion peaks*, tiap ~0,25–0,4 detik)** yang mengekspor hasil tracking langsung menjadi `controlRigKeys` dengan *easing* F-Curve agar gerakan tetap *snappy* dan bisa dipoles manual maupun oleh LLM.

### C. Hybrid Tracker (Pose Detector + LLM Re-Anchor) (`core/ref_extractor/`)
- Gabungkan detektor pose per-frame (untuk menangkap seluruh hentakan cepat tiap 0,1 detik meski baju polos) dengan **anchor marker LLM** khusus pada frame berkepercayaan rendah (*low-confidence* / oklusi / putaran profil 90°–180°).
- Target akhir: menangkap detail kecepatan penuh dari video referensi sambil mempertahankan keamanan anatomis dan kualitas *craft* `control_rig.rs`.
