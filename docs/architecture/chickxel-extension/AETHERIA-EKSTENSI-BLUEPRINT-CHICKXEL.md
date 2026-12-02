# AETHERIA — EKSTENSI BLUEPRINT CHICKXEL
## Rencana Implementasi & Penyelesaian Arsitektur

**Repository:** `jlsrngo/Aetheria`  
**Dokumen terkait:** [`CHICKXEL-CLEANROOM-BLUEPRINT.md`](CHICKXEL-CLEANROOM-BLUEPRINT.md) (fondasi Pilar 0–8); dokumen ini mencakup ekstensi Pilar 9–16.
**Tujuan:** Memperluas blueprint clean-room dengan orkestrasi AI, pemahaman proyek, evaluasi visual, dan alur kerja yang masih kurang.

---

# REFERENSI ASLI CHICKXEL — WAJIB

**Repository referensi asli:**  
https://github.com/1000Pro-1997/Chickxel

AI coding agent **WAJIB** memeriksa repository asli sebelum mengimplementasikan kapabilitas yang terinspirasi dari Chickxel.

**Referensi penting:**
- Repository utama: https://github.com/1000Pro-1997/Chickxel
- Fitur: https://github.com/1000Pro-1997/Chickxel/blob/main/FEATURES.md
- Dokumentasi pengembangan: https://github.com/1000Pro-1997/Chickxel/blob/main/DEVELOPMENT.md
- MCP Server: https://github.com/1000Pro-1997/Chickxel/blob/main/src/Chickxel.App/Ai/McpServer.cs
- MCP Bridge: https://github.com/1000Pro-1997/Chickxel/blob/main/src/Chickxel.App/Ai/McpBridge.cs
- Pixel Tools: https://github.com/1000Pro-1997/Chickxel/blob/main/src/Chickxel.App/Ai/PixelTools.cs
- Reference Tools: https://github.com/1000Pro-1997/Chickxel/blob/main/src/Chickxel.App/Ai/PixelTools.References.cs
- AI CLI: https://github.com/1000Pro-1997/Chickxel/blob/main/src/Chickxel.App/Ai/AiCli.cs

**Persyaratan riset:**
1. Periksa implementasi asli dan dokumentasi yang relevan.
2. Identifikasi konsep arsitektur sebenarnya di balik setiap fitur.
3. Bandingkan dengan implementasi Aetheria saat ini.
4. Identifikasi kapabilitas yang belum ada dan celah integrasi (*integration gaps*).
5. Adaptasi konsep dasarnya secara independen ke dalam Aetheria.
6. Jangan menyalin kode sumber (*source code*) Chickxel.
7. Jangan berasumsi bahwa arsitektur Chickxel langsung cocok untuk Aetheria.
8. Pertahankan arsitektur Universal Motion dan pemisahan domain milik Aetheria.
9. Catat file sumber yang tepat dan bukti implementasi yang relevan dalam *gap analysis*.

Gunakan Chickxel sebagai referensi arsitektur dan perilaku, bukan sebagai template kode.

**Dokumen kerja per fase:** rincian cara implementasi Fase 0–8 (pemetaan file Aetheria,
kutipan terbatas dari sumber Chickxel untuk dipelajari/diterjemahkan, deliverable,
acceptance criteria, dan checklist) ada di
[`docs/architecture/chickxel-extension/README.md`](README.md).
Kutipan di dokumen fase bukan izin menyalin kode ke runtime Aetheria.

---

# 1. TUJUAN UTAMA

Tugas Anda adalah mengaudit, merancang, dan mengimplementasikan kapabilitas yang belum ada agar AI Chat yang sudah tersedia di Aetheria mampu memahami proyek, mengeksekusi instruksi pengguna yang kompleks, mengevaluasi output visual yang sebenarnya, dan memperbaiki hasil kerjanya sendiri.

Ini **BUKAN** permintaan untuk membangun ulang Aetheria.

Ini **BUKAN** permintaan untuk membuat AI Chat baru yang lain.

Ini **BUKAN** permintaan untuk mengganti arsitektur Universal Motion yang sudah ada.

Tujuannya adalah memperluas arsitektur yang ada sambil mempertahankan komponen yang sudah berfungsi dengan baik.

## Prinsip arsitektur inti

**LLM memahami maksud pengguna dan menghasilkan instruksi terstruktur. Aetheria memahami proyeknya, mengorkestrasi eksekusi, menerjemahkan instruksi menjadi operasi runtime, merender hasilnya, mengevaluasinya, dan mengelola perbaikan.**

Pembagian tanggung jawab:

- **LLM:** Memahami maksud (*intent*), merencanakan operasi semantik, dan menghasilkan instruksi terstruktur.
- **Project Context Engine:** Menyediakan informasi akurat mengenai proyek yang sedang berjalan.
- **AI Orchestrator:** Mengoordinasikan perencanaan, penggunaan alat (*tools*), dependensi, dan eksekusi.
- **Universal Motion Contract:** Merepresentasikan instruksi animasi semantik.
- **Aetheria Runtime:** Mengeksekusi gerakan dan mengoordinasikan sistem khusus per domain.
- **Renderer:** Menghasilkan output visual yang sebenarnya.
- **Visual Evaluator:** Memeriksa hasil render terhadap hasil yang diharapkan.
- **Correction System:** Mengidentifikasi dan memperbaiki hasil yang gagal atau tidak lengkap.

Jangan biarkan LLM menjadi *animation runtime*.

Jangan membuat LLM menghasilkan kode renderer tingkat rendah atau shader apabila kapabilitas semantik yang ada sudah mampu mengekspresikan operasi yang diminta.

---

# 2. LANGKAH PERTAMA WAJIB — AUDIT REPOSITORY

Sebelum memodifikasi kode sumber apa pun, periksa kondisi terbaru repository.

Repository:  
`https://github.com/jlsrngo/Aetheria`

Periksa:

1. Branch dan commit terbaru.
2. Arsitektur yang sedang berjalan saat ini.
3. Implementasi AI Chat yang sudah ada.
4. Model pool yang sudah ada beserta tanggung jawabnya.
5. Sistem *tool-calling* yang sudah ada.
6. Akses *project context* dan *editor-state* yang sudah ada.
7. Kontrak dan runtime Universal Motion yang sudah ada.
8. Domain evaluator dan renderer yang sudah ada.
9. Mekanisme preview dan *visual feedback* yang sudah ada.
10. Sistem undo, history, transaksi, dan rollback yang sudah ada.
11. Manajemen aset dan referensi yang sudah ada.
12. Infrastruktur pengujian (*tests*) dan *visual regression* yang sudah ada.
13. Status implementasi Chickxel blueprint yang sudah ada.

Baca kode sumber yang sebenarnya. Jangan hanya mengandalkan nama file, deskripsi README, komentar, atau laporan audit sebelumnya.

## Arsitektur penting yang sudah ada

Aetheria sudah memiliki AI Chat di dalam aplikasi (*in-app AI Chat*).

Aetheria juga sudah menggunakan dua *model pool*:

- Satu *model pool* khusus untuk *tool calling*.
- Satu *model pool* khusus untuk respons langsung ke pengguna (*direct user responses*).

Verifikasi implementasi dan tanggung jawabnya saat ini. Jangan berasumsi arsitekturnya masih identik dengan versi sebelumnya.

AI Chat saat ini belum menghasilkan output visual yang cukup optimal.

Oleh karena itu, masalah utama yang harus diinvestigasi adalah keseluruhan **AI-to-Visual Execution Pipeline**, bukan ketiadaan fitur chat atau integrasi MCP.

## Persyaratan audit

Untuk setiap kapabilitas, klasifikasikan sebagai:

- **IMPLEMENTED:** Implementasi fungsional sudah ada dan terintegrasi.
- **PARTIAL:** Sebagian implementasi sudah ada, tetapi kapabilitas penting masih kurang.
- **MISSING:** Belum ada implementasi yang berarti.
- **REDUNDANT:** Implementasi ada tetapi menduplikasi sistem lain.
- **LEGACY:** Implementasi lama atau tidak terpakai.
- **UNVERIFIED:** Kode sumber ada, tetapi fungsionalitasnya belum dibuktikan.

Untuk setiap temuan, sertakan:

- Path file.
- Class, fungsi, atau modul yang relevan.
- Perilaku saat ini.
- Perilaku yang masih kurang.
- Dependensi.
- Apakah ada sistem lain yang sudah menjalankan tanggung jawab yang sama.

Jangan membuat modul duplikat hanya karena dokumen ini mengusulkan komponen baru.

Jika implementasi yang sudah ada dapat memenuhi persyaratan, tingkatkan atau integrasikan implementasi tersebut.

---

# 3. PILAR 9 — PROJECT CONTEXT ENGINE

## Tujuan

Membuat AI memahami kondisi aktual proyek sebelum merencanakan atau mengeksekusi instruksi.

AI tidak boleh mengandalkan asumsi mengenai objek, karakter, aset, timeline, atau status editor.

## Kapabilitas yang dibutuhkan

### 3.1 Project Context Snapshot

Buat atau tingkatkan representasi konteks proyek yang terstruktur.

Representasi ini harus mencakup informasi relevan seperti:

- Proyek aktif.
- Scene aktif.
- Komposisi aktif.
- Hierarki scene.
- Objek yang tersedia.
- Karakter yang tersedia.
- Identifier objek.
- Identifier karakter.
- Hierarki skeleton dan bone.
- Animation controller yang tersedia.
- Kamera aktif.
- Parameter kamera.
- Durasi timeline.
- Frame rate.
- Keyframe yang sudah ada.
- Klip animasi yang sudah ada.
- Transform objek.
- Transform karakter.
- Relasi parent-child.
- Attachment dan constraint.
- Aset yang tersedia.
- Metadata aset.
- Seleksi saat ini (*current selection*).
- Status editor saat ini.
- Konfigurasi rendering yang relevan.
- Error atau peringatan yang sedang terjadi.

Hanya sertakan data yang benar-benar ada di dalam proyek.

Jangan mengarang informasi yang tidak tersedia.

### 3.2 Pengambilan Konteks (*Context Retrieval*)

Implementasikan pengambilan konteks berdasarkan tugas yang diminta.

Contoh:

- Permintaan animasi karakter harus mengambil informasi karakter dan skeleton yang relevan.
- Permintaan kamera harus mengambil informasi kamera dan scene.
- Permintaan interaksi objek harus mengambil informasi objek, transform, dan kapabilitas attachment yang relevan.
- Permintaan *motion graphics* harus mengambil komposisi, layer, teks, bentuk (*shape*), dan timing yang relevan.

Hindari mengirim keseluruhan isi proyek ke LLM untuk setiap permintaan.

### 3.3 Kesegaran Konteks (*Context Freshness*)

Cegah penggunaan konteks proyek yang sudah usang (*stale*).

Persyaratan:

- Lacak versi atau revisi status proyek.
- Segarkan (*refresh*) konteks setelah ada perubahan relevan di editor.
- Deteksi perubahan yang terjadi saat AI sedang bekerja.
- Identifikasi referensi objek yang tidak valid.
- Validasi ulang konteks sebelum eksekusi.
- Dukung pembaruan konteks secara inkremental.

### 3.4 Bukti Konteks (*Context Evidence*)

AI harus mengetahui fakta proyek mana yang sudah terverifikasi dan mana yang masih belum pasti.

Representasikan informasi relevan dengan:

- Sumber (*source*).
- Identifier objek.
- Nilai saat ini.
- Tingkat keyakinan (*confidence*) atau ketersediaan.
- Revisi pembaruan terakhir.

## Kriteria penerimaan (*Acceptance Criteria*)

- AI dapat mengidentifikasi objek proyek yang ada tanpa menebak.
- AI dapat membedakan kapabilitas yang tersedia dan yang tidak tersedia.
- AI dapat mendeteksi aset yang hilang atau referensi tidak valid sebelum eksekusi.
- Konteks diperbarui saat proyek berubah.
- Pengambilan konteks berjalan efisien dan spesifik terhadap tugas.

---

# 4. PILAR 10 — AI INSTRUCTION & SKILL SYSTEM

## Tujuan

Menyediakan instruksi khusus per domain yang dapat digunakan ulang untuk membantu AI menjalankan tugas secara konsisten.

Jangan menyelesaikan semua tugas hanya dengan satu *system prompt* yang sangat besar.

## Kapabilitas yang dibutuhkan

Buat atau tingkatkan sistem instruksi dan *skill* yang modular.

Kategori *skill* yang potensial:

### Animasi Karakter (*Character Animation*)
- Locomotion.
- Berjalan dan berlari.
- Perpindahan beban (*weight transfer*).
- Kontak kaki (*foot contact*).
- Antisipasi (*anticipation*).
- *Follow-through*.
- Gerakan sekunder (*secondary motion*).
- Transisi pose.
- IK/FK.
- Interaksi karakter.

### Animasi Objek (*Object Animation*)
- Animasi transform.
- Attachment objek.
- Kesadaran tabrakan (*collision awareness*).
- Manipulasi objek.
- Interaksi fisik.
- Constraints.

### Pengarahan Kamera (*Camera Direction*)
- Framing kamera.
- Tracking.
- Target fokus (*focus targets*).
- Transisi kamera.
- Komposisi.
- Kedalaman (*depth*) dan perspektif.

### Motion Graphics
- Tipografi.
- Tata letak (*layout*).
- Timing.
- Easing.
- Transisi.
- Animasi bentuk (*shape animation*).
- Koordinasi layer.

### Efek Visual (*Visual Effects*)
- Partikel.
- Compositing.
- Pencahayaan (*lighting*).
- Post-processing.
- Layering efek.

### Komposisi Scene (*Scene Composition*)
- Hierarki visual.
- Penempatan objek.
- Keseimbangan spasial.
- Kedalaman (*depth*).
- Konsistensi komposisi.

## Persyaratan

Setiap *skill* harus mendefinisikan:

- Identifier skill.
- Deskripsi.
- Domain yang berlaku.
- Konteks yang dibutuhkan.
- Tools yang tersedia.
- Batasan (*constraints*).
- Panduan perencanaan (*planning guidelines*).
- Format output yang diharapkan.
- Aturan validasi.
- Kondisi kegagalan (*failure conditions*).

*Skill* harus dapat digabungkan (*composable*).

Sistem harus memilih *skill* yang relevan secara dinamis berdasarkan permintaan pengguna dan kapabilitas proyek yang tersedia.

Jangan memuat *skill* yang tidak relevan.

Jangan biarkan *skill* melewati (*bypass*) validasi runtime atau izin (*permissions*) tool.

## Kriteria penerimaan

- *Skill* dapat digunakan ulang di berbagai percakapan.
- *Skill* dapat dikombinasikan untuk permintaan yang kompleks.
- Planner dapat mengidentifikasi *skill* yang dibutuhkan.
- *Skill* tidak menduplikasi fungsionalitas runtime.
- Operasi yang tidak valid atau tidak didukung ditolak sebelum eksekusi.

---

# 5. PILAR 11 — AGENT PLANNER & ORCHESTRATOR

## Tujuan

Mengubah instruksi bahasa alami (*natural-language*) yang kompleks menjadi rencana terstruktur yang dapat dieksekusi.

Pilar ini sangat penting untuk meningkatkan kualitas AI Chat yang sudah ada.

## Kapabilitas yang dibutuhkan

### 5.1 Pemahaman Maksud (*Intent Understanding*)

Identifikasi:

- Hasil yang diminta pengguna.
- Entitas proyek yang relevan.
- Domain yang dibutuhkan.
- Perilaku visual yang diinginkan.
- Kebutuhan timing.
- Kebutuhan spasial.
- Batasan (*constraints*).
- Ambiguitas.
- Informasi yang kurang.

Tanyakan klarifikasi kepada pengguna hanya jika detail yang kurang benar-benar menghambat eksekusi yang benar.

Jangan mengajukan pertanyaan yang tidak perlu jika konteks proyek sudah memuat jawabannya.

### 5.2 Dekomposisi Tugas (*Task Decomposition*)

Pecah tugas kompleks menjadi operasi-operasi yang lebih kecil.

Contoh:

Instruksi pengguna:  
*"Buat karakter berjalan ke meja, mengambil gelas, dan minum."*

Kemungkinan rencana:

1. Identifikasi karakter, meja, dan gelas.
2. Periksa skeleton dan controller karakter.
3. Periksa posisi dan dimensi objek.
4. Tentukan jalur pergerakan yang valid.
5. Buat animasi berjalan.
6. Buat gerakan tangan meraih gelas.
7. Tempelkan (*attach*) gelas ke tangan.
8. Buat gerakan mengangkat.
9. Buat gerakan minum.
10. Koordinasikan gerakan kepala dan tubuh.
11. Sesuaikan kamera jika diminta.
12. Render dan evaluasi hasilnya.

Ini adalah contoh rencana ilustratif, bukan alur kerja yang di-*hardcode*.

Rencana aktual harus bergantung pada kondisi proyek dan kapabilitas yang tersedia.

### 5.3 Dependency Graph

Representasikan tugas beserta dependensinya.

Contoh:

- Pemeriksaan objek harus dilakukan sebelum *attachment* objek.
- Pemeriksaan rig karakter harus dilakukan sebelum perencanaan gerakan tingkat bone.
- Persiapan timeline harus dilakukan sebelum penyisipan keyframe.
- Eksekusi harus dilakukan sebelum evaluasi visual.

Dukung:

- Tugas berurutan (*sequential*).
- Tugas independen.
- Tugas kondisional.
- Dependensi yang gagal.
- Tugas yang dapat diulang (*retryable*).
- Pembatalan (*cancellation*).

### 5.4 Orkestrasi Eksekusi (*Execution Orchestration*)

Koordinasikan *model pool* yang sudah ada.

Jangan berasumsi kedua *pool* harus menjalankan tugas yang sama.

Tetapkan tanggung jawab dan serah terima (*handoff*) secara eksplisit berdasarkan implementasi yang ada.

Pembagian tanggung jawab yang potensial:

- **Direct-response pool:** percakapan, klarifikasi, penjelasan, dan ringkasan untuk pengguna.
- **Tool-calling pool:** inspeksi proyek, pemilihan tool, dan operasi yang diizinkan.
- **Planner:** dekomposisi semantik dan strategi eksekusi.

Planner dapat berupa peran logis (*logical role*), bukan harus instans model terpisah.

Hindari pemanggilan model tambahan yang tidak perlu.

### 5.5 Execution State Machine

Dukung status seperti:

- `ANALYZING`
- `PLANNING`
- `WAITING_FOR_CLARIFICATION`
- `VALIDATING`
- `EXECUTING`
- `RENDERING`
- `EVALUATING`
- `CORRECTING`
- `COMMITTING`
- `COMPLETED`
- `FAILED`
- `CANCELLED`

Pastikan transisi status valid dan dapat dipulihkan (*recoverable*).

### 5.6 Revisi Rencana (*Plan Revision*)

Saat eksekusi gagal:

- Identifikasi operasi yang gagal.
- Tentukan apakah operasi tersebut dapat diulang (*retryable*).
- Periksa kondisi proyek saat ini.
- Hitung ulang tugas-tugas yang bergantung padanya.
- Hindari mengulang operasi yang sudah berhasil secara tidak perlu.
- Perbarui rencana.
- Pertahankan batasan yang diminta pengguna.

## Kriteria penerimaan

- Instruksi kompleks dipecah menjadi rencana yang mudah dipahami.
- Dependensi dipatuhi.
- Pemanggilan tool terkoordinasi.
- Operasi yang sudah berhasil tidak diulang secara sia-sia.
- Pemulihan kegagalan tidak merusak kondisi proyek.
- Jawaban akhir mencerminkan eksekusi yang sebenarnya terjadi.

---

# 6. PILAR 12 — DYNAMIC TOOL CAPABILITY SYSTEM

## Tujuan

Membuat AI mengetahui tool apa saja yang benar-benar didukung Aetheria dan cara menggunakannya dengan benar.

## Kapabilitas yang dibutuhkan

### 6.1 Katalog Tool (*Tool Catalog*)

Setiap tool harus mengekspos:

- Identifier yang stabil.
- Nama.
- Deskripsi.
- Domain.
- Input schema.
- Output schema.
- Izin yang dibutuhkan (*required permissions*).
- Prasyarat (*preconditions*).
- Efek samping (*side effects*).
- Kondisi error.
- Apakah operasi dapat dibatalkan/dikembalikan (*reversible*).

### 6.2 Penemuan Kapabilitas (*Capability Discovery*)

AI harus dapat menemukan kapabilitas yang tersedia secara dinamis.

Contoh:

- Mendaftar operasi animasi yang tersedia.
- Memeriksa mode interpolasi yang didukung.
- Memeriksa controller karakter.
- Memeriksa efek yang tersedia.
- Memeriksa operasi kamera.
- Memeriksa kapabilitas attachment.
- Memeriksa fitur renderer yang didukung.

Jangan mengharuskan LLM menghafal setiap tool yang tersedia.

### 6.3 Validasi Tool (*Tool Validation*)

Sebelum eksekusi:

- Validasi parameter wajib.
- Validasi tipe parameter.
- Validasi rentang numerik.
- Validasi entitas yang direferensikan.
- Validasi prasyarat (*preconditions*).
- Validasi izin (*permissions*).
- Validasi kompatibilitas domain.

### 6.4 Kontrak Hasil Tool (*Tool Result Contract*)

Setiap tool harus mengembalikan hasil terstruktur, mencakup:

- Status berhasil atau gagal.
- Identifier operasi.
- Perubahan aktual yang terjadi.
- Output yang relevan.
- Peringatan (*warnings*).
- Detail error.
- Kemungkinan pengulangan (*retryability*).
- Revisi proyek.

Jangan mengembalikan status berhasil (*success*) jika operasi di baliknya gagal.

### 6.5 Izin (*Permissions*)

Implementasikan atau tingkatkan batasan izin.

Cakupan (*scopes*) potensial:

- Membaca proyek.
- Membaca aset.
- Memodifikasi scene.
- Memodifikasi animasi.
- Memodifikasi kamera.
- Memodifikasi aset.
- Render.
- Ekspor.
- Operasi destruktif.

Hormati arsitektur izin yang sudah ada.

## Kriteria penerimaan

- AI dapat menemukan tool yang tersedia.
- Operasi tidak valid ditolak sebelum eksekusi.
- Respons tool dapat dibaca mesin (*machine-readable*).
- Izin tool ditegakkan.
- Eksekusi tool dapat diamati (*observable*) dan diaudit (*auditable*).

---

# 7. PILAR 13 — EVALUASI VISUAL & KOREKSI OTOMATIS

## Tujuan

Membuat AI mampu mengevaluasi output render yang sebenarnya, bukan berasumsi bahwa eksekusi JSON yang berhasil berarti hasilnya sudah benar secara visual.

Ini adalah pilar yang sangat krusial.

## 7.1 Pipeline Umpan Balik Visual (*Visual Feedback Pipeline*)

Implementasikan:

```
INSTRUKSI PENGGUNA
→ KONTEKS PROYEK
→ RENCANA (PLAN)
→ VALIDASI
→ EKSEKUSI
→ RENDER
→ TANGKAP (CAPTURE)
→ INSPEKSI
→ EVALUASI
→ KOREKSI
→ RENDER ULANG
```

Sistem *Visual Markup* yang digerakkan pengguna harus tetap tersedia.

Evaluasi otomatis adalah kapabilitas tambahan, bukan pengganti.

## 7.2 Kriteria Evaluasi

Evaluasi properti yang relevan seperti:

### Akurasi Gerakan (*Motion Accuracy*)
- Apakah gerakan sesuai dengan aksi yang diminta?
- Apakah gerakan berkesinambungan (*continuous*)?
- Apakah transisinya natural?
- Apakah timing dan urutannya benar?

### Akurasi Pose (*Pose Accuracy*)
- Apakah karakter mencapai pose yang diharapkan?
- Apakah posisi anggota tubuh sudah benar?
- Apakah tubuh seimbang?
- Apakah target IK dipatuhi?

### Akurasi Spasial (*Spatial Accuracy*)
- Apakah objek berada di posisi yang benar?
- Apakah attachment sudah benar?
- Apakah transform konsisten?
- Apakah tabrakan atau penetrasi terdeteksi (jika didukung)?

### Akurasi Interaksi (*Interaction Accuracy*)
- Apakah tangan mencapai objek yang dituju?
- Apakah objek benar-benar menempel (*attached*)?
- Apakah objek mengikuti gerakan yang dimaksud?
- Apakah transisi interaksi sudah benar?

### Akurasi Kamera (*Camera Accuracy*)
- Apakah subjek terlihat?
- Apakah framing-nya tepat?
- Apakah tracking kamera stabil?
- Apakah target fokus yang dimaksud sudah benar?

### Kualitas Visual (*Visual Quality*)
- Apakah ada artefak *clipping*?
- Apakah ada objek yang hilang?
- Apakah ada kegagalan rendering?
- Apakah transisi koheren secara visual?

Tidak setiap kriteria berlaku untuk setiap permintaan.

Pilih kriteria evaluasi berdasarkan tugasnya.

## 7.3 Evaluasi Hibrida (*Hybrid Evaluation*)

Gunakan metode paling andal yang tersedia untuk setiap kriteria:

- Pemeriksaan geometri deterministik.
- Validasi status runtime.
- Validasi constraint.
- Perbandingan gambar (*image comparison*).
- Perbandingan lintasan gerakan (*motion trajectory comparison*).
- Computer vision.
- Evaluasi LLM berkemampuan visi (*vision-capable LLM*) bila diperlukan.

Jangan hanya mengandalkan LLM untuk menilai kondisi geometris yang objektif.

Jangan mengklaim kebenaran objektif jika yang dilakukan hanyalah inspeksi visual subjektif.

## 7.4 Koreksi Otomatis (*Automatic Correction*)

Ketika evaluasi gagal:

1. Identifikasi kriteria yang gagal.
2. Temukan kemungkinan penyebabnya.
3. Identifikasi operasi yang bertanggung jawab.
4. Hasilkan koreksi minimal.
5. Validasi koreksi.
6. Terapkan koreksi.
7. Render ulang.
8. Evaluasi ulang.

Hindari mengulang seluruh animasi dari awal jika hanya satu bagian yang perlu diperbaiki.

## 7.5 Batasan Koreksi (*Correction Limits*)

Cegah *infinite loop*.

Implementasikan:

- Batas maksimum percobaan koreksi.
- Ambang batas (*thresholds*) evaluasi.
- Kebijakan pengulangan (*retry policies*).
- Anggaran waktu dan sumber daya (*time & resource budgets*).
- Eskalasi kegagalan.
- Persetujuan pengguna untuk operasi berisiko.

Jika hasil tidak dapat diverifikasi, laporkan ketidakpastian tersebut.

## Kriteria penerimaan

- Sistem menangkap output render yang sebenarnya.
- Evaluasi menggunakan kriteria yang relevan.
- Kriteria yang gagal dapat ditelusuri (*traceable*).
- Koreksi bersifat terarah (*targeted*).
- Sistem berhenti ketika kriteria penerimaan terpenuhi atau batas tercapai.
- Respons akhir melaporkan apa yang benar-benar telah diverifikasi.

---

# 8. PILAR 14 — TRANSAKSI AI & RIWAYAT (*HISTORY*)

## Tujuan

Membuat setiap eksekusi AI aman, dapat dibatalkan (*reversible*), dan dapat dipulihkan (*recoverable*).

## Kapabilitas yang dibutuhkan

### 8.1 Transaksi Giliran AI (*AI Turn Transaction*)

Satu giliran (*turn*) AI harus dikelompokkan ke dalam satu transaksi logis.

Contoh:

**AI TURN**
- Buat animasi.
- Modifikasi pose karakter.
- Tempelkan (*attach*) objek.
- Modifikasi kamera.
- Render preview.

Keseluruhan transaksi harus dapat diidentifikasi sebagai satu unit kerja.

### 8.2 Commit dan Rollback

Dukung:

- Commit perubahan yang berhasil.
- Rollback operasi yang gagal.
- Pulihkan kondisi proyek sebelumnya.
- Pemulihan parsial (*partial recovery*) jika aman.
- Checkpoint di antara operasi-operasi besar.

### 8.3 Undo dan Redo

Apabila didukung oleh arsitektur yang ada, integrasikan perubahan AI dengan sistem undo/redo normal milik editor.

Satu giliran AI tidak boleh menciptakan puluhan langkah undo yang membingungkan, kecuali editor dasarnya memang mewajibkan operasi granular.

### 8.4 Perlindungan Konkurensi (*Concurrency Protection*)

Tangani situasi di mana:

- Pengguna mengedit saat AI sedang mengeksekusi.
- Operasi lain memodifikasi objek yang sama.
- Revisi proyek berubah.
- Sebuah tool beroperasi pada konteks yang usang (*stale*).

Gunakan pemeriksaan revisi (*revision checks*) atau kontrol konkurensi yang setara.

### 8.5 Pembatalan (*Cancellation*)

Ketika pengguna membatalkan operasi AI:

- Hentikan penjadwalan operasi baru.
- Batalkan operasi aktif yang mendukung pembatalan.
- Pertahankan checkpoint yang sudah selesai jika sesuai.
- Rollback perubahan parsial yang tidak aman.
- Laporkan kondisi akhir proyek.

## Kriteria penerimaan

- Eksekusi AI yang gagal tidak dapat merusak kondisi proyek secara diam-diam.
- Undo/redo berperilaku konsisten.
- Konteks usang (*stale*) terdeteksi.
- Pembatalan berjalan aman.
- Riwayat transaksi dapat diperiksa.

---

# 9. PILAR 15 — PENGETAHUAN VISUAL & PUSTAKA REFERENSI

## Tujuan

Memperluas pencarian referensi visual menjadi pengetahuan visual yang dapat digunakan ulang untuk perencanaan dan evaluasi.

Pertahankan infrastruktur pencarian referensi yang sudah ada.

## Kapabilitas yang dibutuhkan

### 9.1 Tipe Referensi

Dukung kategori yang relevan:

- Referensi karakter.
- Referensi pose.
- Referensi gerakan (*motion*).
- Referensi kamera.
- Referensi komposisi.
- Gaya visual (*visual styles*).
- Efek.
- Transisi.
- Contoh motion graphics.
- Referensi aset.

### 9.2 Metadata

Referensi harus mendukung:

- Identifier.
- Kategori.
- Tag.
- Deskripsi.
- Sumber.
- Gaya (*style*).
- Domain.
- Parameter relevan.
- Aset terkait.
- Anotasi opsional.

### 9.3 Pengambilan (*Retrieval*)

Kombinasikan strategi pengambilan yang sesuai:

- Pencarian teks.
- Filter metadata.
- Kemiripan visual.
- Kemiripan siluet.
- Kemiripan palet warna.
- Kemiripan gerakan.
- Pengambilan semantik.

Gunakan BM25, hash, atau sistem pengambilan yang sudah ada jika sesuai.

Jangan mengganti algoritma pengambilan yang ada tanpa bukti bahwa algoritma tersebut tidak memadai.

### 9.4 Integrasi Planner

Planner harus dapat mengambil referensi yang relevan ketika hal tersebut secara nyata meningkatkan kualitas tugas.

Contoh:

- Animasi berjalan dapat mengambil referensi gaya berjalan (*gait*).
- Permintaan kamera dapat mengambil contoh framing.
- Permintaan motion graphics dapat mengambil contoh transisi.

Referensi harus memberi masukan bagi perencanaan tanpa menimpa instruksi eksplisit dari pengguna.

## Kriteria penerimaan

- Referensi dapat dicari dan digunakan ulang.
- Hasil pengambilan relevan dengan tugas.
- Metadata konsisten.
- Planner dapat memanfaatkan hasil referensi.
- Fungsionalitas referensi yang sudah ada tetap kompatibel.

---

# 10. PILAR 16 — BENCHMARK AI END-TO-END

## Tujuan

Mengukur apakah Aetheria dapat secara andal mengubah instruksi bahasa alami menjadi hasil visual yang benar.

Jangan mengukur kematangan hanya dari keberadaan modul.

## 10.1 Kategori Pengujian

Buat pengujian representatif untuk:

1. Animasi karakter sederhana.
2. Animasi karakter kompleks.
3. Manipulasi objek.
4. Interaksi karakter-objek.
5. Pergerakan kamera.
6. Motion graphics.
7. Koordinasi multi-objek.
8. Animasi berbasis referensi.
9. Revisi yang diminta pengguna.
10. Koreksi visual otomatis.
11. Pemulihan dari kegagalan tool.
12. Perubahan konteks proyek selama eksekusi.

## 10.2 Artefak Pengujian

Setiap pengujian harus menyimpan:

- Prompt pengguna.
- Konteks proyek.
- *Skill* yang dipilih.
- Rencana eksekusi.
- Dependency graph.
- Pemanggilan tool.
- Universal Motion JSON yang dihasilkan.
- Output validasi.
- Output runtime.
- Frame atau video hasil render.
- Hasil evaluasi.
- Riwayat koreksi.
- Hasil akhir.

## 10.3 Metrik

Ukur:

- Akurasi maksud (*intent accuracy*).
- Akurasi konteks.
- Kelengkapan rencana.
- Akurasi pemilihan tool.
- Keberhasilan eksekusi tool.
- Validitas JSON.
- Keberhasilan eksekusi runtime.
- Akurasi gerakan.
- Kualitas visual.
- Keberhasilan koreksi.
- Keberhasilan tugas end-to-end.
- Waktu eksekusi.
- Konsumsi sumber daya.

Definisikan kriteria terukur untuk setiap metrik.

## 10.4 Regresi

Buat *regression test* yang dapat direproduksi.

Bila memungkinkan:

- Gunakan scene deterministik.
- Gunakan *seed* tetap.
- Gunakan pengaturan kamera yang stabil.
- Gunakan pengaturan render yang tetap.
- Bandingkan frame-frame penting.
- Gunakan toleransi untuk output non-deterministik.

Jangan hanya mengandalkan perbandingan gambar *pixel-perfect*.

## Kriteria penerimaan

- Benchmark dapat dijalankan berulang kali.
- Hasilnya terukur.
- Regresi dapat dideteksi.
- Peningkatan AI dapat dibandingkan antarversi.
- Skenario yang gagal memberikan informasi diagnostik yang dapat ditindaklanjuti.

---

# 11. INTEGRASI DENGAN CHICKXEL BLUEPRINT YANG SUDAH ADA

Jangan mengganti pilar-pilar asli.

Pertahankan dan integrasikan:

- **Pilar 0:** OKLab Color Foundation.
- **Pilar 1:** Raster Vectorization.
- **Pilar 2:** NPR V3 G-buffer Anime Outlines.
- **Pilar 3:** Camera Fit dan Skeletal Retargeting.
- **Pilar 4:** Part-tree, Skin, dan Palette Swap.
- **Pilar 5:** Composable Effects.
- **Pilar 6:** Studio Visual Markup.
- **Pilar 7A:** Visual Reference Search.
- **Pilar 7B:** MCP Bridge.
- **Pilar 8:** Optional SDF Extrusion.

Tambahkan Pilar 9–16 sebagaimana dijelaskan dalam dokumen ini.

Perbarui `docs/architecture/chickxel-extension/CHICKXEL-CLEANROOM-BLUEPRINT.md` sehingga menjadi rencana arsitektur yang koheren dan terintegrasi.

Bedakan secara jelas antara:

- Implementasi yang sudah ada.
- Implementasi yang direncanakan.
- Implementasi parsial.
- Kapabilitas opsional.
- Kapabilitas eksperimental.

Jangan menandai sebuah pilar sebagai selesai hanya karena dokumentasinya sudah ada.

---

# 12. BATASAN ARSITEKTUR (*ARCHITECTURAL CONSTRAINTS*)

Batasan-batasan ini bersifat wajib.

## 12.1 Pertahankan Arsitektur Universal Motion

Universal Motion JSON tetap menjadi kontrak animasi semantik.

LLM harus mengekspresikan maksud melalui data terstruktur yang memiliki versi (*versioned*).

Aetheria harus menjalankan:

- Parsing.
- Validasi.
- Target resolution.
- Scheduling.
- Evaluasi timeline.
- Interpolasi.
- Evaluasi transform.
- Constraint solving.
- IK/FK.
- Blending.
- Domain dispatch.
- Koordinasi rendering.

## 12.2 Pertahankan Pemisahan Domain

Jangan memaksa setiap domain animasi masuk ke dalam satu evaluator.

Pertahankan implementasi khusus domain yang sesuai untuk:

- Karakter.
- Objek.
- Kamera.
- Grafis 2D.
- SVG.
- Teks.
- Bentuk (*shapes*).
- Efek.
- Compositing.

Bagikan kontrak dan orkestrasi jika sesuai, bukan keharusan untuk menyamakan seluruh detail implementasi.

## 12.3 Hindari Sistem Duplikat

Sebelum membuat modul baru, identifikasi implementasi yang sudah ada dengan tanggung jawab setara.

Utamakan integrasi daripada duplikasi.

## 12.4 Kompatibilitas Mundur (*Backward Compatibility*)

Pertahankan proyek dan kontrak yang sudah ada sebisa mungkin.

Jika migrasi schema diperlukan:

- Beri versi pada schema.
- Sediakan dukungan migrasi.
- Tambahkan pengujian kompatibilitas.
- Dokumentasikan perubahan yang memutus kompatibilitas (*breaking changes*).

## 12.5 Keamanan (*Security*)

Perlakukan output LLM sebagai input yang tidak tepercaya (*untrusted input*).

Validasi semua operasi.

Jangan pernah membiarkan instruksi yang dihasilkan melewati:

- Izin (*permissions*).
- Validasi input.
- Keamanan runtime.
- Batasan proyek.
- Pengaman operasi destruktif.

## 12.6 Performa

Hindari hal-hal yang tidak perlu seperti:

- Serialisasi konteks seluruh proyek.
- Pemuatan aset berulang.
- Render pass duplikat.
- Pemanggilan model berlebihan.
- Loop koreksi tanpa batas.
- Payload prompt yang terlalu besar.

Ukur terlebih dahulu sebelum mengoptimasi.

---

# 13. STRATEGI IMPLEMENTASI

Kerjakan secara inkremental.

Jangan mengimplementasikan semua pilar dalam satu perubahan besar.

## Fase 0 — Audit dan Gap Analysis

- Periksa repository terbaru.
- Verifikasi implementasi yang sudah ada.
- Petakan arsitektur dan dependensi.
- Identifikasi kode redundan atau legacy.
- Buat matriks kesenjangan (*gap matrix*).
- Tentukan urutan implementasi.

**Deliverable:**  
`docs/architecture/chickxel-extension/CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`

## Fase 1 — Project Context

Implementasikan atau tingkatkan Pilar 9.

**Deliverable:**
- Arsitektur konteks.
- Kontrak snapshot.
- Pengambilan konteks (*context retrieval*).
- Penanganan kesegaran (*freshness*) dan revisi.
- Pengujian (*tests*).

## Fase 2 — Instruksi dan Kapabilitas

Implementasikan Pilar 10 dan 12.

**Deliverable:**
- Skill registry.
- Sistem instruksi domain.
- Katalog tool.
- Penemuan kapabilitas (*capability discovery*).
- Validasi.

## Fase 3 — Perencanaan dan Orkestrasi

Implementasikan Pilar 11.

**Deliverable:**
- Representasi maksud (*intent*).
- Rencana tugas (*task plan*).
- Dependency graph.
- Execution state machine.
- Pemulihan (*recovery*) dan pembatalan (*cancellation*).

## Fase 4 — Evaluasi Visual

Implementasikan Pilar 13.

**Deliverable:**
- Pengambilan hasil render (*render capture*).
- Pipeline evaluasi.
- Kriteria spesifik tugas.
- Loop koreksi.
- Batasan koreksi.

## Fase 5 — Transaksi dan Riwayat

Implementasikan Pilar 14.

**Deliverable:**
- Transaksi AI.
- Commit dan rollback.
- Integrasi undo/redo.
- Perlindungan konkurensi.

## Fase 6 — Pengetahuan Visual

Implementasikan Pilar 15.

**Deliverable:**
- Metadata referensi.
- Peningkatan retrieval.
- Integrasi planner.

## Fase 7 — Benchmark dan Regresi

Implementasikan Pilar 16.

**Deliverable:**
- Suite skenario.
- Metrik.
- Pengujian yang dapat direproduksi.
- Laporan regresi.

## Fase 8 — Integrasi dan Dokumentasi

- Integrasikan semua pilar.
- Perbarui blueprint asli.
- Hapus dokumentasi yang sudah usang.
- Verifikasi konsistensi arsitektur.
- Jalankan semua *gate* yang tersedia.

---

# 14. PERSYARATAN PENGUJIAN

Untuk setiap kapabilitas yang diimplementasikan, sediakan:

- Unit tests.
- Integration tests.
- Failure-path tests.
- Compatibility tests (jika relevan).
- Performance tests (jika relevan).

Untuk alur kerja AI, sertakan pengujian end-to-end.

Minimal, verifikasi bahwa:

1. AI mengidentifikasi objek scene yang ada dengan benar.
2. AI tidak mengarang aset yang tidak tersedia.
3. AI dapat merencanakan aksi karakter multi-langkah.
4. AI memilih tool yang valid.
5. AI menghasilkan Universal Motion JSON yang valid.
6. Runtime mengeksekusi instruksi tersebut.
7. Renderer menghasilkan output aktual.
8. Evaluator mengidentifikasi kegagalan visual yang diketahui.
9. Koreksi memperbaiki hasil yang gagal.
10. Undo memulihkan kondisi sebelumnya.
11. Pembatalan tidak meninggalkan perubahan parsial yang tidak aman.
12. Edit dari pengguna tidak berkonflik secara diam-diam dengan operasi AI.

Jalankan *project gates* yang sudah ada.

Jangan mengklaim pengujian lulus kecuali benar-benar telah dieksekusi.

Jika pengujian tidak dapat dijalankan, laporkan alasannya.

---

# 15. DEFINISI SELESAI (*DEFINITION OF DONE*)

Sebuah pilar tidak dianggap selesai hanya karena kode sumbernya sudah ada.

Sebuah pilar selesai hanya jika:

- Tanggung jawabnya terdefinisi dengan jelas.
- Terintegrasi dengan arsitektur yang ada.
- Memiliki validasi.
- Memiliki pengujian yang bermakna.
- Menangani kondisi kegagalan.
- Memiliki dokumentasi batasan.
- Tidak menduplikasi subsistem lain.
- Kriteria penerimaannya telah dibuktikan.

Keseluruhan ekstensi selesai ketika Aetheria dapat secara andal:

1. Memahami proyek saat ini.
2. Memahami hasil visual yang diminta pengguna.
3. Memilih *skill* domain yang sesuai.
4. Merencanakan tugas kompleks.
5. Menemukan dan menggunakan tool yang tersedia.
6. Menghasilkan instruksi gerakan semantik yang valid.
7. Mengeksekusi melalui runtime yang ada.
8. Merender output aktual.
9. Mengevaluasi hasil render.
10. Memperbaiki kegagalan yang terdeteksi.
11. Melakukan commit atau rollback perubahan secara aman.
12. Melaporkan hasil aktual secara akurat.

---

# 16. LAPORAN AKHIR

Buat file:  
`docs/architecture/chickxel-extension/CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md`

Sertakan:

## A. Kondisi Repository
- Branch.
- Commit awal.
- Commit akhir.
- File yang berubah.
- Modul yang ditambahkan.
- Modul yang dimodifikasi.
- Modul yang dihapus.

## B. Status Pilar

Untuk setiap pilar 0–16, laporkan:

- Persentase implementasi.
- Bukti (*evidence*).
- Pengujian (*tests*).
- Kesenjangan yang tersisa (*remaining gaps*).
- Batasan (*limitations*).

Gunakan persentase numerik, bukan label yang samar.

## C. Pipeline AI-to-Visual

Laporkan kematangan dari:

- Project Context.
- Intent Understanding.
- Skill Selection.
- Planning.
- Tool Discovery.
- Tool Execution.
- JSON Generation.
- Runtime Execution.
- Render Feedback.
- Visual Evaluation.
- Automatic Correction.
- Transaction Safety.
- End-to-End Accuracy.

## D. Hasil Pengujian

Cantumkan:

- Pengujian yang dieksekusi.
- Pengujian yang lulus.
- Pengujian yang gagal.
- Pengujian yang dilewati (*skipped*).
- Hasil build.
- Hasil visual regression.
- Observasi performa.

## E. Pekerjaan yang Tersisa

Prioritaskan pekerjaan yang tersisa berdasarkan:

- Dampak yang terlihat oleh pengguna.
- Kepentingan arsitektur.
- Keandalan (*reliability*).
- Dependensi.
- Biaya implementasi.

## F. Penilaian Kematangan yang Jujur

Sediakan persentase terpisah untuk:

1. Kelengkapan implementasi kode sumber.
2. Kelengkapan integrasi.
3. Cakupan dan keandalan pengujian.
4. Kualitas output visual.
5. Keberhasilan tugas AI end-to-end.

Jangan menggabungkan semuanya menjadi satu skor yang menyesatkan.

Implementasi kode sumber 100% tidak berarti kualitas visual 100%.

Validasi JSON yang berhasil tidak berarti animasi berhasil.

Render yang berhasil tidak berarti hasil yang diminta telah tercapai.

---

# 17. INSTRUKSI AKHIR

1. Mulailah dengan mengaudit repository terbaru.
2. Jangan berasumsi laporan sebelumnya menggambarkan kode saat ini.
3. Jangan membangun ulang sistem yang sudah ada tanpa perlu.
4. Jangan membuat sistem chat, MCP, runtime, atau rendering duplikat.
5. Pertahankan dua *model pool* yang ada kecuali audit menunjukkan alasan arsitektural yang konkret untuk mengubahnya.
6. Prioritaskan *AI-to-Visual Execution Pipeline*.
7. Implementasikan secara inkremental.
8. Jaga setiap perubahan tetap terfokus.
9. Uji setiap perubahan yang berarti.
10. Pertahankan fungsionalitas yang sudah bekerja.
11. Dokumentasikan keputusan arsitektur.
12. Laporkan file, fungsi, commit, dan bukti pengujian secara tepat.
13. Jangan pernah mengklaim selesai tanpa bukti.
14. Jangan berhenti setelah membuat rencana: setelah audit, lanjutkan dengan implementasi prioritas tertinggi yang aman dan cukup dipahami.
15. Jika keputusan arsitektur besar bersifat ambigu atau berisiko merusak perilaku yang ada, dokumentasikan masalahnya dan tanyakan sebelum membuat perubahan yang tidak dapat dibatalkan.

**Tujuan akhir:**

Aetheria harus berperilaku seperti lingkungan produksi visual yang cerdas.

Pengguna mendeskripsikan hasil yang diinginkan melalui AI Chat yang ada. AI memahami proyek, merencanakan pekerjaan, menggunakan kapabilitas yang tepat, mengeksekusi melalui arsitektur Aetheria, memeriksa hasil render yang sebenarnya, dan memperbaikinya bila diperlukan.

LLM mendeskripsikan apa yang harus terjadi.

**Aetheria bertanggung jawab untuk membuatnya terjadi dengan benar.**