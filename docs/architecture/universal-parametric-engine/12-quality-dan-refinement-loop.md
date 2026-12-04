[← Index](README.md) · [← Bagian 11](11-descriptive-style-system.md) · [Bagian 13 →](13-performance-dan-scalability.md)

---

## 12. QUALITY DAN REFINEMENT LOOP

Hasil procedural tidak dianggap berhasil hanya karena geometri berhasil dibuat.

### 12.1 Geometry checks

* Valid topology.

* Correct dimensions dan scale.

* Tidak ada bagian wajib yang hilang.

* Tidak ada invalid transforms.

* Tidak ada intersection yang tidak disengaja jika bisa dihindari.

* Attachment dan alignment benar.

* Tidak ada generator expansion yang berlebihan.

### 12.2 Scene checks

* Semua objek wajib tersedia.

* Spatial relations terpenuhi.

* Camera framing mencakup objek penting.

* Tidak ada objek tanpa sengaja berada di luar scene.

* Material dan lighting terpasang.

* Complexity tetap dalam budget.

### 12.3 Visual evaluation

Jika image-based evaluation tersedia:

1. Render preview.

2. Evaluasi terhadap design intent.

3. Identifikasi perbedaan konkret.

4. Buat parameter adjustment yang terarah.

5. Rebuild hanya node yang terdampak jika memungkinkan.

6. Bandingkan hasil sebelum dan sesudah.

Jangan menggunakan LLM untuk mengklaim akurasi fisik atau geometri tersembunyi tanpa bukti.


---

[← Index](README.md) · [← Bagian 11](11-descriptive-style-system.md) · [Bagian 13 →](13-performance-dan-scalability.md)
