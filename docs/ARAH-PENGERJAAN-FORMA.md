# Aturan & Arah Pengerjaan Forma Core

Dokumen ini adalah **aturan arah pengerjaan tunggal** untuk pengembangan kemampuan 3D di repositori ini. Semua agen dan pengembang wajib mematuhinya tanpa pengecualian.

---

## 1. Prinsip Inti (Wajib, Tidak Boleh Dilanggar)

1. **Satu Geometry Kernel (`forma-core`).**
   Seluruh peningkatan kemampuan pemodelan 3D wajib dikembangkan langsung di dalam kernel **`core/forma-core`** yang sudah ada.
2. **Dilarang Membuat Mesin Lain atau Sistem Paralel.**
   - **Dilarang** menambahkan geometry engine alternatif (eksternal maupun internal).
   - **Dilarang** membuat sistem pemodelan paralel atau jalur generator mesh terpisah di crate lain untuk menggantikan/menyaingi Forma.
   - **Dilarang** menambahkan LLM baru atau mengubah arsitektur komunikasi multi-model demi menutupi keterbatasan geometri.
3. **Kontrak Komunikasi & Bahasa Tetap Utuh.**
   - Cara komunikasi LLM ↔ Forma **tidak diubah**.
   - Dialek **Forma-Pipe**, **Forma-Lang**, **grammar GBNF** (`grammar/forma_pipe.gbnf`), dan mekanisme eksekusi transaksional (`eval_script`, rollback, `Observation`) **tidak diubah**.
   - Jika suatu peningkatan membutuhkan opsi tambahan, gunakan parameter keyword opsional yang 100% kompatibel mundur dengan sintaks & grammar yang ada — atau tingkatkan langsung perilaku internal dari perintah eksisting.
4. **Fokus pada Kualitas Algoritma Internal.**
   Tujuan utama adalah membuat perintah Forma yang sama mampu membangun objek 3D yang jauh lebih kompleks, detail, bersih topologinya, dan presisi — mendekati kapabilitas modeling Blender untuk workflow deklaratif/parametrik.

---

## 2. Tujuh Pilar Peningkatan Internal `forma-core`

Pengembangan internal kernel diarahkan ke tujuh kapabilitas berikut:

1. **Organic Modeling**
   - Catmull-Clark subdivision (`subsurf`) dengan *weighted edge/vertex crease* dan aturan batas tajam/halus.
   - *Smooth boolean / SDF-blended union* + konversi ke mesh manifold bersih agar transisi organik tidak kaku.
   - Profil `loft` dan `sweep` organik yang mulus tanpa artefak jepit.
2. **Advanced Surface Construction**
   - Evaluasi permukaan NURBS / bicubic sejati pada `loft` dan `sheet` (bukan interpolasi linear kasar).
   - Tessellation adaptif berbasis kelengkungan (*curvature-adaptive*).
   - *Rotation-Minimizing Frame* (Bishop frame) pada `sweep` dan `tube` agar bebas puntiran tak diinginkan, plus dukungan *guide rails* / *Coons patch*.
3. **Boolean Presisi Tinggi**
   - *Exact geometric predicates* agar operasi `add`, `cut`, `intersect` stabil pada bidang koplanar, bersinggungan (*tangent*), dan detail mikro.
   - Penyambungan *half-edge* ketat, perbaikan manifold otomatis, serta opsi *chamfer/fillet* atau *smooth blend* pada garis potong (*seam*).
4. **Declarative / Field-Based Sculpting**
   - Karena Forma bersifat headless dan deklaratif (bukan brush mouse interaktif), sculpting diwujudkan sebagai operasi bidang (*field-based*) deterministik: *inflate, pinch, crease, flatten, grab, smooth* pada region selector, titik, atau kurva dengan *falloff radius* + *voxel remesh*.
5. **Deformation Lanjutan**
   - Perluasan `deform`: FFD lattice bergrid (`nx×ny×nz`, bukan hanya 8 sudut), *proportional/radial falloff*, deformasi *ARAP / Laplacian* (menjaga detail lokal saat permukaan ditarik), dan *shrinkwrap* (proyeksi presisi ke permukaan target).
6. **Procedural Geometry**
   - *Spatial field* deterministik di dalam kernel (3D Simplex/Perlin/Voronoi/curl noise, *surface-aligned scatter*, pemetaan kurva ke displacement/mask) yang dapat langsung dikonsumsi oleh `deform`, `sheet`, `array`, dan `inst`.
7. **Topology Management**
   - Struktur konektivitas internal *half-edge* untuk operasi topologi yang cepat dan akurat.
   - *Isotropic*, *curvature-adaptive*, dan *quad-dominant remeshing* (penting untuk `subsurf`, deformasi, dan rigging).
   - *QEM decimation* yang menjaga *crease*, batas, UV seam, dan *topological lineage*, serta *auto-repair* non-manifold dan *self-intersection*.

---

## 3. Aturan Teknis & Verifikasi

1. **Deterministik:** Tidak boleh ada `thread_rng`, ketergantungan waktu, atau urutan `HashMap` yang tidak stabil di dalam algoritma geometri; gunakan seed deterministik bila butuh variasi/noise.
2. **Double-Precision & Invarian:** Pertahankan presisi `f64`, *topological lineage*, *semantic selectors*, dan transaksi *copy-on-write* (`Arc`) yang sudah menjadi fondasi `forma-core`.
3. **Performa:** Algoritma baru (exact boolean, remeshing, ARAP, SDF) wajib memanfaatkan BVH dan struktur data efisien agar waktu eksekusi tetap cepat.
4. **Bukti Nyata:** Setiap peningkatan kapabilitas kernel wajib dibuktikan dengan tes unit/integrasi nyata di `forma-core` (dan uji skrip Forma-Pipe end-to-end) sebelum dinyatakan selesai.
