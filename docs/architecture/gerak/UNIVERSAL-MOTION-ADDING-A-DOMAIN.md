# Panduan Menambah Domain Baru ke Universal Motion Runtime

Arsitektur Universal Motion Aetheria memisahkan kontrak JSON (`aetheria.universal-motion/v1`), scheduler dependensi runtime (`core/aetheria-motion`), dan backend evaluator/renderer masing-masing domain.

## Langkah Menambahkan Domain Baru

1. **Tambahkan varian pada `UniversalDomain` (`core/aetheria-motion/src/contract.rs`):**
   - Tambahkan enum variant baru hanya jika domain memang diperlukan dan migration/versioning backward-compatible sudah dirancang. `Audio` atau `Particle` hanyalah contoh; jangan anggap domain tersebut sudah ada atau wajib ditambahkan.
   - Perbarui `domain_compatible_with_channel` dan aturan validasi `timeline[].domain` bila perlu.

2. **Daftarkan Channel & Evaluator Spesifik (`core/aetheria-motion/src/registry.rs`):**
   - Tambahkan channel bawaan domain pada `ChannelRegistry::with_builtin_domains()` lengkap dengan `ChannelValueType`, `min/max/default`, `unit`, `depends_on`, dan nama evaluator.
   - Bila domain memiliki aturan sanitasi khusus, daftarkan `ChannelEvaluatorFn` tersendiri agar metadata terpisah bersih dari logika evaluasi.

3. **Implementasikan `DomainEvaluator` (`core/aetheria-motion/src/runtime.rs`):**
   - Buat struct `<Domain>DomainEvaluator` yang mengimplementasikan trait `DomainEvaluator` (`fn domain(&self)` & `fn evaluate(&self, ctx: &DomainEvalContext<'_>)`).
   - Daftarkan di `UniversalMotionRuntime::with_builtin_evaluators()` dan posisikan di urutan `schedule_order` sesuai dependensi (`Rig -> Object -> Camera -> ...`).

4. **Sambungkan ke Backend Renderer Khusus (`core/aetheria-rig` atau `core/aetheria-engine/src/studio/universal_interpreter.rs`):**
   - Adapter domain membaca entitas milik domain tersebut dari `UniversalMotionDoc` / `UniversalFrameSnapshot` dan mengeksekusi ke backend spesifiknya (misal `wgpu` untuk 3D, `window.AM`/DOM/SVG untuk 2D) tanpa memaksa domain lain memakai backend yang sama.

5. **Tambahkan Uji Regresi & Dokumentasi:**
   - Tambahkan contoh ke `core/aetheria-motion/examples/` + uji multi-domain di `contract_and_examples.rs` serta skenario pada `m6_visual_regression.rs`.
