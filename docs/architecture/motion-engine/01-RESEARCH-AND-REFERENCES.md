# Referensi Eksternal & Audit Aetheria

## 1. Referensi yang wajib diteliti



Audit source code aktual, bukan hanya README. Catat commit/versi yang

diperiksa dan file/fungsi spesifik yang relevan.



### A. Prompt2Rig



Repository: https://github.com/blendi-remade/prompt2rig



Area yang perlu diperiksa:



-   `public/retarget.js`

    -   Mapping MediaPipe landmarks ke rig.

    -   Mapping SMPL joint rotations ke Mixamo.

    -   Konversi world/local quaternion.

    -   Rest pose, hips/root translation, floor correction.

    -   Pose snapshot, apply snapshot, blending/copy pose.

    -   Hand/finger constraints bila tersedia.

-   `hq/worker.py`

    -   Cara worker memuat GVHMR.

    -   Model lifecycle, GPU warm-up, batching, caching, progress, error

        handling.

    -   Input/output kontrak worker.

    -   Video preprocessing dan recovery pipeline.

-   `server.mjs`

    -   Pemisahan API, worker, inference provider, dan browser client.

-   `public/app.js` dan file stage/preview terkait

    -   Playback, sampling, take recording, export GLB, serta pemisahan

        UI dan engine.



**Yang ingin dipelajari:** retargeting, worker orchestration, pose

representation, floor/foot correction, dan alur pengolahan take.



**Jangan menyalin seluruh aplikasi Prompt2Rig.** Aetheria tidak

membutuhkan UI, server, atau provider video generation Prompt2Rig

sebagai fondasi.



### B. VideoIntoBlenderModel (v2bm)



Repository: https://github.com/s0ck3t/VideoIntoBlenderModel



Periksa source dan tes untuk memverifikasi apakah implementasi

benar-benar sesuai klaim README:



-   MediaPipe Pose, Hand, dan Face Landmarker.

-   Sliding-window 2D reprojection / inverse kinematics.

-   Stance-phase foot contact locking.

-   Temporal smoothing / One Euro filter.

-   Finger articulation dan forearm twist.

-   Facial blendshape mapping.

-   Humanoid rig normalization.

-   Swing-twist retargeting.

-   GLB export dan pengujian numerik.

-   CPU, CUDA, dan Apple Silicon execution path.



**Peringatan:** repository ini relatif baru dan klaim "commercial-free"

berasal dari pemilik repository. Jangan menerima klaim tersebut begitu

saja. Periksa: - `LICENSE` - `NOTICE.md` - `assets/LICENCES.md` -

`assets/licences.json` - dependency lockfile / `pyproject.toml` - sumber

setiap model weight dan asset - apakah weight yang diunduh otomatis

benar-benar mempunyai lisensi yang sesuai - apakah semua aset contoh

boleh didistribusikan ulang.



Jangan mengadopsi dependency atau asset hanya karena README menyebutnya

komersial. Jika provenance tidak jelas, tandai sebagai belum

terverifikasi dan jangan bundel.



### C. Motion2MixamoRig



Repository: https://github.com/MaxLiu22/Motion2MixamoRig



Periksa:



-   Pipeline video → pose/motion → skeleton → target rig.

-   Ekspor skeleton motion yang dapat dipakai ulang.

-   Pemisahan extraction dari retargeting agar motion extraction tidak

    perlu diulang saat target karakter berubah.

-   CPU/CUDA/MPS fallback jika tersedia.

-   Error handling, preflight, caching, dan quality checks.

-   `LICENSE`, `NOTICE`, dan lisensi GVHMR, SMPL-X, detector, serta

    weight yang diunduh.



Gunakan untuk mempelajari pipeline dan format perantara. Jangan

mengasumsikan semua dependency dapat digunakan dalam produk komersial.



### D. Anny dan anny-js



Repositories: - https://github.com/naver/anny -

https://github.com/datar-psa/anny-js



Periksa secara terpisah:



-   Model body parametric Anny, struktur bone, shape parameters,

    blendshapes, skinning.

-   Runtime TypeScript/browser di anny-js.

-   Forward kinematics (FK).

-   Linear blend skinning (LBS).

-   Pose API dan landmark-to-pose driver.

-   Perbandingan hasil implementasi JS dengan referensi Python.

-   Format model binary, ukuran, waktu load, dan lisensi model/weights.



Anny/anny-js berpotensi menjadi referensi penting untuk runtime humanoid

browser-native. Namun jangan mengganti rig/character system Aetheria

dengan Anny secara otomatis. Evaluasi apakah lebih baik: 1. mengadopsi

algoritma tertentu, 2. membuat adapter/importer, 3. mendukung Anny

sebagai salah satu rig/model provider opsional, atau 4. membangun

implementasi native yang kompatibel dengan data/konsepnya.



Periksa lisensi repository, model, weights, dan asset secara terpisah.

Jangan menyimpulkan lisensi hanya dari README.



------------------------------------------------------------------------



## 2. Audit Aetheria terlebih dahulu



Telusuri repository terbaru dan buat peta implementasi yang benar-benar

ada.



Cari seluruh sistem terkait:



-   Character Blueprint / character construction.

-   Skeleton, bone hierarchy, rest pose, skinning, IK.

-   Animation clips, tracks, timeline, interpolation, easing.

-   Motion/animation runtime dan browser rendering.

-   GLTF/GLB import/export.

-   Scene graph dan asset registry.

-   Existing rigging / retargeting.

-   Existing MCP tools dan AI-facing tool contracts.

-   Existing procedural motion atau physics.

-   Existing QA, validation, and E2E tests.

-   Rust ↔ browser/TypeScript boundaries.

-   Worker/process orchestration jika ada.



Untuk setiap temuan, klasifikasikan:



  -----------------------------------------------------------------------

  Status                              Arti

  ----------------------------------- -----------------------------------

  Implemented and integrated          Kode ada dan terhubung ke workflow



  Implemented but isolated            Kode ada tetapi belum digunakan

                                      end-to-end



  Partial                             Baru sebagian kemampuan



  Missing                             Belum ditemukan



  Unverified                          Tidak dapat dibuktikan tanpa

                                      menjalankan/test lebih lanjut

  -----------------------------------------------------------------------



Jangan menganggap file atau fungsi yang namanya mirip berarti fiturnya

sudah selesai.



Jangan mengklaim tes berhasil kecuali benar-benar dijalankan. Catat

perintah, hasil, dan keterbatasan environment.



### Deliverable audit



Buat laporan:



`docs/audits/AETHERIA_MOTION_ENGINE_REUSE_AUDIT.md`



Isi minimal:



1.  Kondisi Aetheria saat ini.

2.  Arsitektur motion/rig/animation yang ditemukan.

3.  Fitur yang sudah ada dan gap-nya.

4.  Komponen eksternal yang dapat diadaptasi.

5.  Komponen yang lebih baik ditulis native.

6.  Dependency dan lisensi.

7.  Risiko performa/browser.

8.  Rekomendasi prioritas dan tahapan implementasi.



------------------------------------------------------------------------
