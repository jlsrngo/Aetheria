# Addendum Audit Geometri Aetheria — Perkembangan UV & Verifikasi Gap

- **HEAD yang diperiksa:** `7d530639cb2c8ca752e0190824ef589ee567f681`
- **Dokumen induk:** `AUDIT-DAN-ROADMAP-GEOMETRY-100.md`
- **Baseline audit induk:** `f50e834`
- **Tujuan dokumen:** melengkapi audit induk tanpa menyalin ulang diagnosis K1–K18, Sculpt, Dyntopo, Boolean, XPBD, VDB, dan sensus Geometry Nodes yang sudah dijelaskan di sana.

> **Batas pemeriksaan:** isi dokumen induk yang dapat diperiksa adalah salinan di GitHub pada repository `jlsrngo/Aetheria`. File lokal `E:\JS\Aetheria\AUDIT-DAN-ROADMAP-GEOMETRY-100.md` tidak dapat dibaca langsung dari komputer pengguna pada sesi ini. Jika salinan lokal berbeda atau memiliki perubahan yang belum di-push, hasil addendum ini perlu diselaraskan lagi.

---

## 1. Ringkasan perubahan sejak baseline dokumen induk

Perbandingan `f50e834...7d530639` menunjukkan perkembangan yang nyata pada subsistem UV. Perubahan yang relevan antara lain:

- `core/geometry/src/core/surface/uv/layers.rs` — penambahan multi-UV layers, UDIM, dan UV transfer.
- `core/geometry/src/core/surface/uv/edit.rs` — penambahan operasi UV island editing, UV sculpt, selection, diagnostics, dan export.
- `core/geometry/src/core/surface/uv/projections.rs` — penambahan operator proyeksi UV K-MAT2.
- `core/geometry/src/core/surface/uv/minimize.rs` — penambahan pengurangan stretch/polish.
- `core/geometry/src/core/surface/uv/api.rs`, `charts.rs`, `lscm.rs`, `types.rs` — pengembangan pipeline unwrap.
- `core/geometry/tests/uv_parity_tests.rs` — penambahan pengujian UV.
- `apps/src/components/studio/panels/UvEditorPanel.tsx` — panel UV Editor K-MAT19.
- `core/geometry/src/core/io/import.rs` dan `export/glb.rs` — perubahan jalur import/export yang perlu tetap diuji terhadap round-trip atribut UV.

Ini merupakan **kemajuan kemampuan dan integrasi**, tetapi tidak otomatis membuktikan paritas Blender. Penilaian paritas harus tetap didasarkan pada perilaku, kasus uji, dan hasil pembanding.

---

## 2. Temuan tambahan UV yang belum dijelaskan rinci dalam dokumen induk

### 2.1 Multi-UV Layers — K-MAT4

**Kode utama:** `core/geometry/src/core/surface/uv/layers.rs`

Yang sudah tersedia:
- Membuat, menghapus, mengganti nama, dan memilih UV layer aktif.
- Menyimpan data UV per-face/per-corner pada layer bernama.
- Menghitung tile UDIM yang digunakan oleh suatu layer.
- Transfer UV dengan topology identik melalui penyalinan per-corner.
- Transfer lintas-topology melalui nearest-surface query pada BVH dan interpolasi barycentric.

**Mengapa masih parsial terhadap Blender:**

1. Jalur transfer lintas-topology hanya menggunakan UV layer aktif dari mesh sumber karena BVH mengambil UV dari `Face::uvs`. Layer nonaktif harus diaktifkan terlebih dahulu.
2. Sudut target yang tidak menemukan permukaan sumber dalam `max_dist` diberi koordinat `[0, 0]`. Ini membuat kegagalan transfer berpotensi tampak seperti data UV valid jika pemanggil tidak memeriksa jumlah corner yang berhasil ditulis.
3. Transfer berbasis nearest surface belum membuktikan kesetaraan untuk permukaan berdekatan/bertumpuk, mesh dengan sisi berlawanan yang berdekatan, atau kasus seam dan island yang ambigu.
4. Belum ada bukti differential test yang membandingkan hasil transfer Aetheria dan Blender pada fixture yang sama, termasuk UV seam, overlap, dan mesh dengan topology berbeda.

**Pekerjaan pelengkap:**
- Kembalikan status transfer per-corner, termasuk jumlah gagal dan alasan kegagalan; jangan hanya mengandalkan `[0, 0]` sebagai penanda.
- Tambahkan mode pemilihan sumber transfer yang eksplisit: layer tertentu atau layer aktif, tanpa keharusan mengubah state aktif.
- Buat fixture untuk permukaan berdekatan, permukaan bertumpuk, seam, island overlap, dan target di luar `max_dist`.
- Bandingkan UV hasil transfer dengan Blender menggunakan toleransi numerik dan pemeriksaan island/seam.

### 2.2 UV Island Editing — K-MAT5

**Kode utama:** `core/geometry/src/core/surface/uv/edit.rs`

Yang sudah tersedia:
- Deteksi UV island.
- Weld dan stitch.
- Rip island.
- Align.
- Arrange islands.
- Copy/paste UV isomorphic dan mirrored UV.
- Select by winding, similar area, shortest path, dan overlap.
- UV sculpt Grab, Pinch, dan Relax.
- Stretch heatmap, checker texture, dan ekspor SVG/PNG.

**Temuan yang perlu dikoreksi atau diperjelas:**

| Operasi | Implementasi yang terlihat | Mengapa belum boleh dianggap setara Blender |
|---|---|---|
| `uv_rip_island` | Memvalidasi daftar face dan menghitung jumlah boundary/stitch point | Belum melakukan pemisahan corner/UV island secara mutatif; deskripsi Rip dapat menimbulkan kesan operasi sudah benar-benar memisahkan island |
| `uv_arrange_islands` | Shelf packing berdasarkan bounding box island, urutan tinggi, dan margin | Tidak melakukan packing berdasarkan bentuk poligon aktual, tidak melakukan rotasi optimal, dan tidak menjamin pemanfaatan atlas sebaik packer Blender |
| `uv_weld` | Menggabungkan koordinat dalam toleransi melalui clustering/averaging | Perlu oracle untuk kasus chain proximity, island berbeda, dan corner yang memiliki vertex mesh sama tetapi seam UV berbeda |
| `uv_stitch_islands` | Menarik pasangan UV ke koordinat rata-rata | Belum membuktikan perilaku stitching pada batas dengan jumlah/urutan edge berbeda dan island yang tidak cocok |
| `uv_sculpt_relax` | Menghaluskan UV corner berdasarkan rata-rata corner tetangga pada vertex yang sama dalam seleksi | Bukan bukti bahwa seluruh adjacency, boundary, pin, dan constraint UV Blender sudah ditangani |

**Prioritas koreksi tertinggi:**

1. Implementasikan Rip sebagai operasi nyata pada corner/UV topology, atau ubah nama dan dokumentasinya menjadi operasi validasi/boundary-count sampai pemisahan benar-benar tersedia.
2. Buat `Arrange` yang memakai bentuk island, bukan hanya bounding box. Minimal tambahkan rotasi 90 derajat dan pemeriksaan overlap poligon.
3. Tambahkan tes weld/stitch untuk chain tolerance, UV seam, island dengan boundary tidak sepadan, dan kasus UV bertumpuk.
4. Untuk UV Relax, tambahkan tes yang memastikan pin, boundary, dan vertex bersama tidak menyebabkan island yang seharusnya terpisah ikut tertarik.

### 2.3 UV Projection — K-MAT2

**Kode utama:** `core/geometry/src/core/surface/uv/projections.rs`

Operator yang sudah ada:
- Cube Projection.
- Cylinder Projection.
- Sphere Projection.
- Smart UV Project.
- Project from View.
- Lightmap Pack.
- Reset.
- Follow Active Quads.

**Mengapa masih parsial:**

1. Fungsi `shelf_pack` yang digunakan proyeksi merupakan packing deterministik berbasis shelf dan tidak melakukan rotasi island. Ini bukan bukti parity dengan seluruh strategi packing Blender.
2. Smart UV Project sudah memiliki pengelompokan normal dan proyeksi axis-dominant, tetapi perlu pembandingan pada mesh kompleks: hard-surface dengan banyak sudut, permukaan tipis, normal tidak konsisten, dan island kecil.
3. Follow Active Quads perlu dibandingkan pada quad strip melengkung, perubahan ukuran edge, pole, dan transisi topology. Tes sederhana pada mesh quad belum cukup.
4. Project from View harus diuji untuk perspektif/ortografis, aspect ratio, clipping, kamera miring, serta mesh di belakang kamera.
5. Lightmap Pack mendelegasikan ke pipeline unwrap dan packing. Keberadaan operator tidak membuktikan seluruh heuristik lightmap Blender, terutama margin per resolusi dan pencegahan bleeding.

**Pekerjaan pelengkap:**
- Buat fixture yang sama dengan Blender untuk setiap mode proyeksi.
- Ukur jumlah island, overlap, inverted triangles, texel density, dan deviasi UV.
- Pisahkan hasil penilaian proyeksi dari hasil penilaian packing agar gap algoritmanya tidak tercampur.

### 2.4 UV Unwrap dan Minimize Stretch

**Kode utama:** `core/geometry/src/core/surface/uv/api.rs`, `lscm.rs`, `minimize.rs`, `pack.rs`, dan `charts.rs`.

Yang sudah terlihat:
- Pipeline LSCM.
- Seam segmentation dan chart splitting.
- Penanganan inverted/collapsed UV triangles.
- Pin vertices dan manual seams melalui options.
- Aspect correction.
- Minimize-stretch polish.
- Multi-strategy MaxRects packing dan policy-driven chart splitting.

**Mengapa masih parsial:**

1. Nama `unwrap_lscm` tidak berarti seluruh metode unwrap Blender sudah tersedia. LSCM merupakan satu keluarga metode; Angle Based/ABF dan Conformal harus diverifikasi sebagai implementasi tersendiri, bukan disimpulkan dari label UI.
2. `minimize.rs` menggunakan energi stretch dan optimasi lokal. Perlu dibuktikan bahwa konvergensi, constraint pin, dan kualitas hasil setara dengan solver/parameter Blender pada mesh yang sama.
3. Chart splitting yang memilih kandidat terbaik merupakan pendekatan internal Aetheria. Kesetaraan keputusan seam/chart dengan Blender belum dibuktikan hanya dengan tes bahwa UV tidak inverted.
4. MaxRects dan policy packing adalah kemajuan algoritmik, tetapi hasilnya perlu dibandingkan dengan Blender untuk efisiensi atlas, margin, rotasi, dan overlap aktual.

**Pekerjaan pelengkap:**
- Catat metode unwrap yang benar-benar tersedia pada backend dan jangan menyamakan pilihan UI dengan implementasi solver.
- Buat benchmark pada mesh kanonik: sphere, cylinder, torus, hard-surface, karakter, mesh non-manifold, dan mesh dengan seam manual.
- Ukur stretch, area distortion, angular distortion, inverted triangles, overlap, jumlah chart, dan utilisasi atlas.
- Simpan output Blender sebagai golden oracle agar perubahan algoritma dapat diuji regresinya.

### 2.5 UV Editor Studio — K-MAT19

**Kode utama:** `apps/src/components/studio/panels/UvEditorPanel.tsx`

Yang terlihat pada panel:
- Canvas untuk menampilkan UV triangles dan island.
- Grid integer untuk visualisasi UDIM.
- Pemilihan island melalui klik.
- Pilihan LSCM, ABF, dan Smart UV Project.
- Tombol Unwrap, Pack Exact, Arrange, Mark Seam, Sculpt, Export SVG, dan Export PNG.

**Batasan yang harus dibedakan:**

1. Komponen UI ini secara eksplisit hanya menampilkan island dan mengirim `onAction`; algoritma unwrap/pack/sculpt tetap harus dijalankan oleh backend Rust.
2. `UvAction` mendeklarasikan action `align`, tetapi panel yang diperiksa belum menampilkan kontrol Align.
3. Pilihan `ABF` ada pada UI. Namun, keberadaan pilihan tersebut saja belum membuktikan backend menjalankan solver ABF yang sesungguhnya. Jalur dispatch dan algoritmanya harus ditelusuri sebelum fitur ini dinilai selesai.
4. Canvas menggambar triangle dan memilih island; ini belum sama dengan UV Editor Blender secara penuh, misalnya manipulasi vertex/edge/corner langsung, transform gizmo, snapping, pinning, selection mode, dan sinkronisasi selection 3D/UV.
5. Tombol yang mengirim action belum membuktikan action tersebut tersambung end-to-end sampai perubahan mesh dan refresh tampilan. Perlu tes UI → bridge → Rust kernel → mesh state → render ulang.

**Pekerjaan pelengkap:**
- Audit seluruh `UvAction` dari UI sampai handler backend.
- Pastikan setiap pilihan method memiliki implementasi backend yang sesuai.
- Tambahkan tes end-to-end untuk tiap tombol, bukan hanya tes render panel.
- Tambahkan interaksi UV vertex/edge/face, transform, pin, dan selection synchronization jika memang masuk target parity.

---

## 3. Koreksi penting terhadap tabel ringkasan geometri

Tabel ringkasan lama perlu diperbarui pada area UV agar tidak tertinggal dari HEAD terbaru.

| Area | Deskripsi yang lebih akurat pada HEAD terbaru | Status yang disarankan |
|---|---|---|
| UV Unwrap | LSCM, manual seams/pins, chart splitting, minimize-stretch polish, dan multi-strategy packing | Parsial |
| UV Projection | Cube, Cylinder, Sphere, Smart UV, Project from View, Follow Active Quads, Lightmap Pack, Reset | Parsial |
| UV Multi-Layer | Layer bernama, active layer, create/remove/rename, UDIM tile enumeration, UV transfer | Parsial |
| UV Island Editing | Stitch, weld, align, arrange, mirrored/copy-paste UV, selection tools; Rip belum benar-benar memisahkan island | Parsial — Rip perlu koreksi |
| UV Sculpt | Grab, Pinch, Relax berbasis corner UV dan falloff | Parsial |
| UV Diagnostics & Export | Stretch heatmap, checker texture, overlap diagnostics, SVG/PNG layout export | Parsial |
| UV Editor Studio | Canvas island, selection, unwrap/pack/arrange/sculpt/export action requests | Integrasi parsial sampai E2E terverifikasi |
| Geometry Nodes | Kernel UV dapat tersedia di `core/geometry`, tetapi belum otomatis tersedia sebagai node graph | Tetap mengikuti sensus GeoNodes pada dokumen induk |

**Catatan penting tentang Geometry Nodes:** dokumen induk menyebut `uv_unwrap` dan `uv_pack_islands` sebagai node yang belum ada dalam `GeoNodeKind`. Itu tidak bertentangan dengan adanya fungsi UV di `core/geometry`. Kernel/operator biasa dan node yang bisa dipakai di graph adalah dua lapisan berbeda. Jangan mengubah status sensus GeoNodes hanya karena operator UV sudah tersedia.

---

## 4. Prioritas kerja yang disarankan

Urutan berikut melengkapi roadmap induk dan tidak mengulang roadmap Boolean, Sculpt, Dyntopo, XPBD, VDB, atau 278 GeoNodes.

### P0 — Pastikan kebenaran operasi
1. Perbaiki atau ubah kontrak `uv_rip_island`; saat ini fungsi belum melakukan rip mutatif.
2. Audit jalur UI `ABF`, `Pack Exact`, `Align`, `Mark Seam`, dan Export sampai backend.
3. Pastikan hasil gagal UV Transfer tidak diam-diam menjadi UV `[0,0]` tanpa status kegagalan yang dapat diperiksa.

### P1 — Tingkatkan kualitas algoritma
1. Ganti/tingkatkan shelf bounding-box arrangement untuk island packing yang mempertimbangkan bentuk dan rotasi.
2. Perkuat Stitch/Weld untuk kasus seam dan boundary kompleks.
3. Uji UV Relax terhadap pin, boundary, dan adjacency island.
4. Verifikasi ABF sebagai solver nyata atau hapus label ABF dari UI sampai tersedia.

### P2 — Buktikan parity
1. Buat fixture Blender dan Aetheria yang identik.
2. Bandingkan hasil UV dengan metrik numerik dan topologis.
3. Tambahkan regression tests untuk semua kasus yang sebelumnya gagal.
4. Pisahkan skor kernel, packing, UI integration, dan Geometry Nodes exposure.

---

## 5. Matriks bukti minimum sebelum menaikkan status menjadi setara

| Sub-sistem | Bukti minimum |
|---|---|
| Unwrap | Perbandingan UV koordinat, stretch, flipped triangles, jumlah chart, dan pin preservation |
| Projection | Perbandingan proyeksi pada mesh dan kamera identik |
| Packing | Overlap poligon nol, margin terukur, utilisasi atlas, dan rotasi |
| Stitch/Weld/Rip | Perubahan corner topology/UV yang benar dan tidak merusak seam lain |
| UV Transfer | Error UV pada topology sama/berbeda, termasuk permukaan ambigu dan corner gagal |
| UV Sculpt | Falloff, pin preservation, boundary preservation, dan kontinuitas island |
| UDIM/Multi-layer | Round-trip layer, tile, import/export, dan pemilihan active layer |
| Studio UI | Tes end-to-end setiap action sampai mesh berubah dan tampilan diperbarui |

---

## 6. Kesimpulan addendum

HEAD `7d530639` menunjukkan kemajuan nyata pada UV: pipeline unwrap diperluas, projection operators bertambah, multi-layer/UDIM/transfer tersedia, island editing dan UV sculpt ditambahkan, serta panel UV Editor mulai hadir di Studio.

Namun, status UV secara keseluruhan tetap **Parsial**. Alasan utamanya bukan lagi sekadar kurangnya daftar fitur, melainkan beberapa operasi belum memiliki perilaku penuh (terutama Rip), packing tertentu masih berbasis bounding box/shelf, transfer lintas-topology memiliki batasan, dan integrasi UI belum boleh dianggap selesai tanpa verifikasi end-to-end.

Dokumen ini **tidak mengganti** `AUDIT-DAN-ROADMAP-GEOMETRY-100.md`. Gunakan sebagai addendum khusus perubahan UV setelah baseline `f50e834`. Jangan mengubah skor B_score/T_score atau persentase gap keseluruhan hanya berdasarkan penambahan file/fungsi; skor baru harus berasal dari oracle test yang terukur.
