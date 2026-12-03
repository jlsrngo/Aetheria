# Performa, Lisensi, Tahapan, Testing, Larangan, Deliverable

## 7. Performance and Resource Strategy



Jangan mengasumsikan semua model dapat berjalan di browser.



Pisahkan:



1.  Browser runtime:

    -   playback, FK/LBS, retargeting ringan, procedural motion,

        preview.

2.  Local/sidecar worker:

    -   video decoding, model inference berat, batch processing.

3.  Optional remote provider:

    -   hanya bila user memilih provider dan mengizinkan pengiriman

        data.



Syarat:



-   Model besar tidak boleh otomatis diunduh tanpa persetujuan dan

    penjelasan ukuran.

-   Worker tidak boleh memblokir UI.

-   Cache harus mempunyai batas dan mekanisme cleanup.

-   Inference worker harus mempunyai health check dan graceful shutdown.

-   CPU fallback bila memungkinkan.

-   GPU acceleration bersifat optional.

-   Jangan membuat seluruh aplikasi gagal jika adapter model eksternal

    tidak tersedia.

-   Jangan mengirim video privat ke remote provider tanpa persetujuan

    eksplisit.

-   Dokumentasikan kebutuhan RAM, VRAM, disk, dan waktu proses

    berdasarkan pengukuran nyata.



------------------------------------------------------------------------



## 8. License and Security Gate



Buat inventory dependency dan model yang dipakai.



Untuk setiap item catat:



  -----------------------------------------------------------------------

  Field                               Isi

  ----------------------------------- -----------------------------------

  Name/version                        Nama dan versi



  Repository/source                   URL upstream



  Code license                        Lisensi source code



  Weight license                      Lisensi model weights



  Asset/data license                  Lisensi dataset dan asset



  Commercial use                      Allowed / prohibited / permission

                                      required / unknown



  Redistribution                      Allowed / restricted / unknown



  Attribution                         Kewajiban attribution



  Decision                            Adopt / optional / research-only /

                                      reject

  -----------------------------------------------------------------------



Aturan wajib:



-   Lisensi kode tidak otomatis mencakup model weights, dataset,

    character assets, atau pretrained checkpoints.

-   Hindari dependency non-commercial untuk build komersial.

-   Hindari dependency AGPL/viral copyleft jika bertentangan dengan

    strategi distribusi Aetheria, kecuali telah disetujui secara sadar.

-   Jangan menghapus notice atau attribution.

-   Jangan menyalin kode substansial tanpa mempertahankan kewajiban

    lisensi.

-   Pisahkan optional research adapter dari core commercial build.

-   Jika lisensi tidak jelas, jangan mengintegrasikan sampai

    diverifikasi.

-   Validasi input video/image dan cegah arbitrary URL fetch/SSRF.

-   Batasi file size, duration, frame count, decompression, dan worker

    resources.

-   Jangan mengeksekusi plugin/model code yang tidak dipercaya tanpa

    isolasi.



------------------------------------------------------------------------



## 9. Tahapan implementasi



Jangan mengerjakan semua fitur sekaligus. Prioritaskan fondasi yang bisa

diuji.



### Phase 0 --- Audit and design



-   Audit repository Aetheria.

-   Audit referensi.

-   Buat dependency/license matrix.

-   Identifikasi komponen yang bisa langsung dipakai, diadaptasi, atau

    hanya dipelajari.

-   Buat architecture proposal dan acceptance criteria.

-   Tidak ada rewrite besar.



### Phase 1 --- Canonical motion and rig abstraction



-   Reuse/extend format animation Aetheria yang sudah ada.

-   Buat canonical motion representation.

-   Buat skeleton semantic mapping.

-   Buat rest-pose calibration.

-   Buat retargeting minimal yang dapat diuji dengan dua rig berbeda.

-   Sediakan serialization/import/export.



### Phase 2 --- Procedural Text-to-Motion



-   Implementasikan beberapa primitives yang dapat dikomposisikan.

-   Mulai dari idle, walk, turn, reach, wave, jump/land.

-   Tambahkan phase, timing, root motion, joint targets, dan

    constraints.

-   Semua output melalui canonical motion format.



### Phase 3 --- Video-to-Motion baseline



-   Mulai dengan MediaPipe adapter jika lisensi dan kompatibilitas

    terverifikasi.

-   Buat preprocessing, temporal smoothing, landmark confidence, dan IK

    fitting.

-   Uji kualitas pada video dengan variasi kamera dan gerakan.

-   Jangan menganggap 2D landmarks otomatis memberikan 3D motion akurat.

-   Tambahkan adapter model 3D recovery hanya jika legal dan layak

    secara resource.



### Phase 4 --- Motion processing and quality



-   Foot contact locking.

-   Foot sliding correction.

-   Ground penetration.

-   Joint limits.

-   Temporal continuity.

-   Retarget quality metrics.

-   Motion QA report.



### Phase 5 --- Studio integration



-   Hubungkan dengan Aetheria Studio dan Scene/Asset Manager.

-   Preview, timeline, scrub, playback, edit, blend, dan export.

-   Integrasikan AI capability discovery dan MCP.

-   Pastikan hasil dapat disimpan dan digunakan kembali.



### Phase 6 --- Advanced body, hands, face



-   Hand/finger tracking.

-   Facial blendshape channels.

-   Full-body rig profile compatibility.

-   Optional parametric body model adapter seperti Anny.

-   Jangan menunda kualitas body motion dasar demi mengejar semua fitur

    sekaligus.



------------------------------------------------------------------------



## 10. Testing and acceptance criteria



Buat unit, integration, regression, and E2E tests sesuai struktur

repository.



Minimal test matrix:



### Retargeting



-   Dua rig dengan proporsi berbeda.

-   Rest pose yang berbeda.

-   Bone mapping tidak lengkap.

-   Bone axis berbeda.

-   Root translation dan rotation.

-   Quaternion continuity.

-   No NaN/Infinity.

-   No unexpected bone flips.



### Motion quality



-   Idle.

-   Walk.

-   Run.

-   Turn.

-   Jump and land.

-   Arm raise.

-   Reach and grasp.

-   Fast kick / high angular velocity.

-   Looping clip.

-   Missing/noisy landmarks.



### QA metrics



-   Foot sliding distance.

-   Ground penetration.

-   Root drift.

-   Joint limit violations.

-   Temporal jerk / discontinuity.

-   Contact preservation.

-   Retarget error against reference pose.

-   FPS and memory use.



Jangan menetapkan angka target tanpa baseline. Ukur baseline terlebih

dahulu, lalu tetapkan target berdasarkan hasil nyata.



### Browser/runtime



-   Tidak memblokir main thread.

-   Deterministic sampling pada timestamp yang sama.

-   Stable playback dan timeline scrubbing.

-   Graceful fallback saat adapter tidak tersedia.

-   Tidak ada ketergantungan pada Blender/Remotion.



### Licensing



-   Automated dependency/license report jika memungkinkan.

-   Pastikan build commercial tidak mengaktifkan adapter dengan lisensi

    terlarang/tidak jelas.



------------------------------------------------------------------------



## 11. Larangan dan hal yang tidak boleh dilakukan



-   Jangan rewrite seluruh animation/rig system sebelum membuktikan

    kebutuhan.

-   Jangan membuat Motion Engine hanya sebagai wrapper untuk Prompt2Rig.

-   Jangan menjadikan GVHMR/SMPL-X sebagai mandatory dependency.

-   Jangan menyalin hardcoded Mixamo-only retargeter sebagai

    satu-satunya sistem.

-   Jangan mengunci Aetheria pada satu body model.

-   Jangan membuat LLM menghasilkan ribuan koordinat/frame sebagai

    pendekatan utama.

-   Jangan mengganti procedural Text-to-Motion dengan video generation.

-   Jangan mengharuskan user memiliki fal.ai atau provider video

    generation.

-   Jangan menambah Blender atau Remotion sebagai runtime wajib.

-   Jangan menduplikasi animation schema, skeleton abstraction, asset

    registry, atau scene system yang sudah ada.

-   Jangan menghapus fitur lama hanya karena terlihat tidak dipakai;

    buktikan referensi dan dampaknya.

-   Jangan mengklaim kualitas production-ready hanya berdasarkan demo

    atau README.

-   Jangan menambahkan model weights besar tanpa opt-in, dokumentasi,

    dan license audit.



------------------------------------------------------------------------



## 12. Hasil akhir yang harus diserahkan



1.  `docs/audits/AETHERIA_MOTION_ENGINE_REUSE_AUDIT.md`

2.  `docs/architecture/AETHERIA_MOTION_ENGINE_ARCHITECTURE.md`

3.  `docs/architecture/AETHERIA_CANONICAL_MOTION_SCHEMA.md`

4.  Dependency/model/license inventory.

5.  Implementasi bertahap yang terintegrasi dengan arsitektur Aetheria.

6.  Tests dan laporan hasil eksekusi.

7.  Dokumentasi cara menggunakan Text-to-Motion.

8.  Dokumentasi cara menggunakan Video-to-Motion.

9.  Daftar fitur yang belum selesai dan alasan teknisnya.



Pada akhir pekerjaan, berikan ringkasan:



-   File yang diperiksa.

-   File yang dibuat/diubah.

-   Kode eksternal yang benar-benar diadaptasi.

-   Algoritma yang ditulis native.

-   Model/weights yang digunakan dan lisensinya.

-   Test yang benar-benar dijalankan beserta hasilnya.

-   Keterbatasan yang masih ada.

-   Rekomendasi tahap berikutnya.



**Prioritas utama:** Aetheria harus memiliki Motion Engine miliknya

sendiri. Referensi eksternal dipakai untuk mempercepat pengembangan dan

meningkatkan kualitas, bukan membuat Aetheria bergantung pada aplikasi

atau model pihak ketiga.
