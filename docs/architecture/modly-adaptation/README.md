# Riset Modly dan Adaptasi Arsitektur Aetheria

**Status:** dokumen riset dan proposal; bukan implementasi atau klaim kesiapan. Audit source Aetheria mengacu pada `5391fd295f8d58feeccc2af6d13e6c59e5a82e79`; working tree saat audit memiliki banyak perubahan aktif yang belum ter-commit. Ulangi pemeriksaan sebelum implementasi.

Folder ini menyusun riset Modly menjadi audit upstream, audit source Aetheria, pemetaan, target architecture, dan roadmap, mengikuti pola navigasi [`chickxel-extension`](../chickxel-extension/README.md). Dokumen riset awal di root sudah dihapus sesuai permintaan; bukti dan rekomendasi yang terverifikasi dipertahankan di dokumen ini.

## Urutan baca

1. [Audit Modly](MODLY_ARCHITECTURE_AUDIT.md) — fakta source upstream dan batasnya.
2. [Audit Aetheria](AETHERIA_CURRENT_ARCHITECTURE_AUDIT.md) — bukti kode lokal, status parsial, serta hal yang belum dibuktikan.
3. [Pemetaan](MODLY_TO_AETHERIA_MAPPING.md) — konsep upstream dibandingkan sistem lokal.
4. [Arsitektur target](AETHERIA_TARGET_ARCHITECTURE.md) — kontrak yang diusulkan; belum tersedia sampai diimplementasikan.
5. [Roadmap](AETHERIA_IMPLEMENTATION_ROADMAP.md) — urutan berdasarkan dependensi dan acceptance criteria.

## Metode dan batas bukti

- Modly: inspeksi README, tree GitHub, dan source `api/runner.py`, `api/services/generator_registry.py`, `api/main.py`, agent/workflow routes, serta image/mesh operation registries pada commit upstream di bawah.
- Aetheria: pencarian dan pembacaan source repo lokal pada baseline di atas. File yang tidak ditemukan dengan pencarian terbatas dinyatakan belum ditemukan, bukan bukti fitur tidak ada.
- Label **Fakta** merujuk source; **Interpretasi** menjelaskan konsekuensi arsitektur; **Proposal** bukan klaim implementasi.
- Audit ini tidak menjalankan Modly atau E2E Aetheria. Tidak menguji kualitas mesh, provider live, runtime extension, maupun workflow UI.
- Jangan menyalin source Modly. Gunakan pola dan kontrak secara clean-room. Modly menyatakan MIT; Aetheria tetap mengikuti lisensi dan atribusi root project.

## Baseline upstream

- Repo: <https://github.com/lightningpixel/modly>
- Branch `main` tree SHA yang diamati: `ac9baa5068332c125b2a9cd3fc565ece967ad337`
- Gunakan permalink commit, bukan `main`, untuk temuan kode:
  `https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/<path>`
- README menyebut desktop local-AI image-to-3D; app memisahkan Electron, React UI, FastAPI backend, dan extension Python. Mesh processing juga punya operasi built-in; bukan seluruh kerja dilakukan model.

## Ringkasan keputusan

Modly berguna sebagai bukti pola **manifest + registry + typed execution boundary + subprocess + workflow graph + history**. Aetheria sudah memiliki `ToolCapability` catalog/validation, skills/audit, serta `TaskPlan` DAG dan `PlanExecutor`; batasnya: catalog diturunkan dari LLM tool definitions dan executor adalah agent-plan flow, bukan otomatis plugin registry atau visual workflow product. Rekomendasi: reuse dan audit batas sistem existing; jangan bangun duplikat atau adopsi extension runtime Python tanpa use case.
