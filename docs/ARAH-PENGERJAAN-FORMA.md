# Pedoman Permanen Pengembangan Forma Geometry Kernel

Dokumen ini adalah **sumber kebenaran tunggal dan permanen** untuk arah pengembangan geometry kernel **Forma** (`core/forma-core`, `core/forma-lang`, `core/forma-wasm`). Setiap agent dan pengembang **wajib** membaca dan mematuhi dokumen ini sebelum melakukan perubahan apa pun pada kernel 3D.

---

## 1. Visi & Tujuan Utama Forma

Meningkatkan kemampuan internal **Forma Core** agar mampu membangun objek 3D kompleks — baik **organik** maupun **mekanis** — dengan kualitas geometri, fleksibilitas, presisi, kontinuitas permukaan, dan detail yang semakin mendekati kemampuan modeling **Blender**.

Target kategori objek yang harus mampu dibangun secara solid:
- Kepala manusia, wajah, tubuh, tangan, dan karakter.
- Hewan, makhluk organik, serta bentuk anatomis kompleks.
- Mobil, kendaraan, mesin, dan komponen mekanis.
- Bangunan, furnitur, ornamen, dan objek arsitektur.
- Pakaian, sepatu, helm, serta objek dengan permukaan tidak beraturan.
- Rakitan kompleks dengan banyak bagian saling terhubung secara presisi.

**Posisi Blender:** Blender adalah **referensi kemampuan algoritma dan kualitas hasil geometri**, bukan target untuk meniru UI/aplikasinya dan **bukan** dependency runtime Forma.

---

## 2. Batasan Ruang Lingkup Pengembangan

### Wajib Dipertahankan (Arsitektur Inti Tidak Boleh Diubah)
1. **Satu Geometry Kernel (`core/forma-core`).** Seluruh kapabilitas geometri baru dikembangkan secara native di dalam `core/forma-core`.
2. **Kontrak Komunikasi & Bahasa Tetap Utuh.**
   - Cara LLM berkomunikasi dengan Forma **tidak diubah**.
   - **Forma-Pipe**, **Forma-Lang**, **grammar GBNF** (`grammar/forma_pipe.gbnf`), parser, evaluator, MCP, dan mekanisme eksekusi transaksional (`eval_script`, CoW `Arc` rollback, `Observation`) **tidak diubah**.
   - Operasi atau peningkatan baru dipanggil melalui pola perintah/keyword opsional Forma-Pipe yang sudah ada (`name = prim(...) | op(kw=val)`), 100% kompatibel mundur.
3. **Single-Path Execution.** Semua operasi baru harus menghasilkan dan mengonsumsi `PolyMesh` dengan *topological lineage*, *semantic selectors*, dan invarian manifold yang sama.

### Eksplisit Dilarang Dikembangkan (Anti-Melebar)
- **Dilarang** menambah LLM atau AI agent baru ke dalam Forma.
- **Dilarang** mengganti sistem komunikasi LLM ↔ Forma atau membuat DSL/protokol kedua.
- **Dilarang** membuat geometry engine kedua, sistem modeling paralel, atau generator mesh terpisah di luar `core/forma-core`.
- **Dilarang** mengubah Forma menjadi Blender clone atau membangun editor 3D baru yang tidak diperlukan.
- **Dilarang** mencampur fitur rendering, animasi, atau aplikasi di luar geometry kernel ke dalam `core/forma-core`.
- **Dilarang** menambah abstraksi/framework kosong atau API placeholder tanpa algoritma nyata yang bekerja.

---

## 3. Gerbang Keputusan Fitur Baru (Wajib Lulus 6 Pertanyaan)

Sebelum mengimplementasikan fitur atau operasi baru apa pun, wajib dijawab dengan jujur:

1. Apakah fitur ini benar-benar meningkatkan kemampuan Forma membangun objek 3D kompleks?
2. Apakah fitur ini seharusnya menjadi bagian dari geometry kernel (`forma-core`)?
3. Apakah kemampuan serupa sudah tersedia di `forma-core` dan lebih baik ditingkatkan algoritmanya daripada dibuat ulang?
4. Apakah fitur ini dapat digunakan melalui arsitektur dan mekanisme komunikasi Forma yang sekarang?
5. Apakah implementasinya dapat diuji, divalidasi secara kuantitatif, dan dipelihara jangka panjang?
6. Apakah fitur ini benar-benar diperlukan untuk mencapai target modeling yang telah ditetapkan?

Jika ada satu saja jawaban **"Tidak"**, **jangan implementasikan**.

---

## 4. Prinsip Pengembangan & Standar Algoritma Geometri

1. **Prioritaskan upgrade algoritma eksisting** sebelum menambah fungsi baru yang menduplikasi tanggung jawab.
2. **Double-precision (`f64`) & stabilitas numerik:** semua komputasi geometri internal menggunakan `f64`, bebas `NaN`/`Inf`, dengan toleransi eksplisit dan fallback aman terhadap kasus degenerat/koplanar.
3. **Deterministik mutlak:** dilarang memakai `thread_rng`, jam sistem, atau iterasi `HashMap` yang mengubah urutan vertex/face/output. Semua noise/field prosedural wajib memakai seed eksplisit (`u64`/`u32`).
4. **Validasi input & error jelas:** setiap fungsi publik di `forma-core` wajib memvalidasi parameter (ukuran > 0, finite, batas resolusi/memori aman) dan mengembalikan `Result<PolyMesh, String>` dengan pesan error informatif, tanpa `panic!`/`unwrap()`.
5. **Menjaga invarian topologi:** hasil operasi wajib memanggil perbaikan orientasi/winding (`ensure_outward_winding`), menghapus face degenerat, dan menjaga *manifoldness* serta *topological lineage*.

---

## 5. Aturan Penggunaan Representasi Geometri

- **Representasi kanonik:** `PolyMesh` (`f64` vertices, polyhedral faces, `LineageId`, materials, UVs) tetap menjadi representasi utama di `Scene`.
- **Representasi hibrida & implisit (SDF / kurva NURBS / permukaan bicubic / half-edge sementara):** diperbolehkan dan didorong **sebagai representasi internal/menengah** saat operasi (mis. SDF smooth-boolean → Surface Nets → `PolyMesh`; kurva/patch NURBS/Catmull-Rom → tessellation adaptif → `PolyMesh`; struktur konektivitas sementara untuk remesh/sculpt/repair → `PolyMesh`).
- **Syarat wajib:** setiap representasi baru harus memiliki manfaat nyata untuk target modeling **dan** mampu dikonversi dengan bersih, deterministik, dan manifold kembali ke `PolyMesh` tanpa memutus ekosistem Forma.

---

## 6. Aturan Integrasi ke Forma-Lang

1. **Kompatibel mundur 100%:** skrip Forma-Pipe & Forma-DSL lama tidak boleh rusak.
2. **Tanpa perubahan grammar GBNF:** operasi baru memanfaatkan sintaks `op(arg, key=val)` dan ekspresi `prim(...)` yang sudah diterima grammar GBNF.
3. **Parameter opsional pada op eksisting diutamakan:** misalnya menambah `smooth=true, v_segs=16` pada `loft(...)`, `smooth=true, subdiv=3` pada `sheet(...)`, mode baru pada `deform("inflate"|"grab"|"pinch"|"flatten"|"crease"|"smooth"|"noise", ...)`, dan operasi terarah (`smooth_union`, `smooth_sub`, `bridge`, `repair`).
4. **Dokumentasi progresif:** tambahkan petunjuk ringkas pada `op_usage_hint` / `spec_topic` di `forma-lang` tanpa membengkakkan `SPEC_PIPE`.

---

## 7. Standar Kualitas, Performa, Memori & Kompatibilitas WASM

- **WASM-safe:** seluruh kode di `core/forma-core` dan `core/forma-lang` wajib bebas dari dependensi OS/filesystem/threading khusus dan lulus `cargo check -p forma-wasm`.
- **Batas memori & resolusi:** operasi voxel/SDF/subdivision wajib membatasi resolusi maksimum secara deterministik agar tidak pernah OOM pada input ekstrem.
- **Performa:** gunakan BVH, scanline/grid spasial, dan alokasi terukur agar operasi berjalan dalam hitungan milidetik hingga detik.

---

## 8. Aturan Pengujian & Validasi

Setiap peningkatan kernel wajib memiliki:
1. **Unit test** di modul `forma-core` yang menguji kasus normal, kasus batas (*edge cases*), dan determinisme.
2. **Integration test** lewat `forma_lang::eval_script` (Forma-Pipe end-to-end) yang memverifikasi `MeshInvariants` (manifold, watertight/boundary sesuai jenis, volume positif, bebas NaN, bebas self-intersection untuk solid).
3. **Benchmark 8 kategori objek kompleks** (`core/forma-core/examples/forma_benchmark.rs` / `cargo test --test complex_benchmarks`):
   - Human head bust
   - Organic creature
   - Mechanical assembly
   - Vehicle body
   - Complex furniture
   - Architectural structure
   - Helmet / Shoe
   - Detailed ornamental object

---

## 9. Peta Prioritas Bertahap

| Tahap | Fokus | Target Utama | Kriteria Lulus |
|---|---|---|---|
| **Tahap 1 — Foundation** | Topologi, repair, stabilitas mesh & Boolean | `repair_mesh` (weld, hapus degenerat, konsistensi normal, Taubin smooth volume-preserving), penguatan invarian & self-intersection | 0 NaN, 0 degenerat, manifold & outward winding terverifikasi di unit + adversarial tests |
| **Tahap 2 — Advanced Modeling** | Surface construction, curves, loft, sweep, bridge, fillet | `loft(..., smooth=true, v_segs=...)` (Catmull-Rom $C^1$), `sheet(..., smooth=true, subdiv=...)` (bicubic Catmull-Rom/B-spline patch), `bridge` edge loops, advanced bevel/fillet | Permukaan mulus kontinu, watertight/tebal konsisten, lulus uji kurva & permukaan |
| **Tahap 3 — Organic Geometry** | Implicit SDF, smooth blending, localized sculpt/deform, adaptive remesh | `sdf_blend` (`smooth_union` / `smooth_sub` dengan polynomial `smin` + Surface Nets), declarative `sculpt` / localized `deform` (`inflate`, `grab`, `pinch`, `flatten`, `crease`, `smooth`), grid FFD, adaptive/isotropic remesh | Transisi organik halus tanpa seam patah, watertight manifold, deformasi lokal terukur |
| **Tahap 4 — Complex Procedural Construction** | Procedural field, noise displacement, komposisi kompleks | Deterministic 3D gradient/fbm noise `deform("noise", ...)`, kombinasi multi-op parametrik | Deterministik identik 100%, mampu membangun 8 kategori objek kompleks |
| **Tahap 5 — Optimization & Quality** | Performa, memori, stabilitas, WASM & benchmark | Benchmark 8 kategori + waktu eksekusi + `cargo check -p forma-wasm` + seluruh test suite hijau | Semua 8 benchmark lulus invarian + `forma-wasm` bersih |
