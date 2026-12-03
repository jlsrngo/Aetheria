# Unified Motion Orchestration — Roadmap & Dokumen Implementasi per Fase

> **Spesifikasi Utama:** [`UNIFIED-MOTION-ORCHESTRATION.md`](../UNIFIED-MOTION-ORCHESTRATION.md)  
> **Audit Baseline (`d5fb992`):** [`UNIFIED-MOTION-ORCHESTRATION-AUDIT.md`](../../audit/UNIFIED-MOTION-ORCHESTRATION-AUDIT.md)  
> **Laporan Akhir (diisi pasca-eksekusi):** [`UNIFIED-MOTION-IMPLEMENTATION-REPORT.md`](../../audit/UNIFIED-MOTION-IMPLEMENTATION-REPORT.md)

---

## 1. Tujuan Folder Ini

Memecah arsitektur **Unified Motion Orchestration & Intelligent Feature Selection** menjadi batch terfokus (`AGENTS.md §2`) agar agen atau developer dapat mengeksekusinya satu fase per batch dengan uji nyata tanpa membangun motion runtime kedua atau merusak jalur produksi existing.

---

## 2. Urutan & Ketergantungan Fase

```text
FASE 0  Audit Seluruh Jalur, Engine, Tool & Konflik (Selesai di Docs)
   │
   └──► FASE 1  Specialized Engine Registry Berbasis Capability
           │
           ├──► FASE 2  Ekstensi Kontrak Universal v1 & Motion Conflict Coordinator
           │
           └──► FASE 3  Intelligent Feature Selector Kontekstual (LLM -> Engine Set)
                   │
                   └──► FASE 4  Unified Motion Orchestrator & Adapter Seluruh Workflow
                           │
                           └──► FASE 5  Sinkronisasi Timeline, Browser Preview, QC & Render
                                   │
                                   └──► FASE 6  Uji Integrasi Nyata (8 Skenario Wajib) & Laporan Akhir
```

| Fase | Judul | File | Status |
|---|---|---|---|
| **0** | Audit Jalur, Fitur & Konflik | [`FASE-0-AUDIT-JALUR-DAN-GAP.md`](FASE-0-AUDIT-JALUR-DAN-GAP.md) | Selesai (Audit Baseline) |
| **1** | Specialized Engine Registry | [`FASE-1-SPECIALIZED-ENGINE-REGISTRY.md`](FASE-1-SPECIALIZED-ENGINE-REGISTRY.md) | Selesai (`motion_registry.rs`, `3 passed`) |
| **2** | Unified Contract Extensions & Coordinator | [`FASE-2-CONTRACT-EXTENSIONS-DAN-COORDINATOR.md`](FASE-2-CONTRACT-EXTENSIONS-DAN-COORDINATOR.md) | Selesai (`contract.rs` + `coordinator.rs`, `17 passed`) |
| **3** | Intelligent Feature Selector | [`FASE-3-INTELLIGENT-FEATURE-SELECTOR.md`](FASE-3-INTELLIGENT-FEATURE-SELECTOR.md) | Selesai (`feature_selector.rs`, `4 passed`) |
| **4** | Unified Orchestrator & Workflow Adapters | [`FASE-4-ORCHESTRATOR-WORKFLOW-ADAPTERS.md`](FASE-4-ORCHESTRATOR-WORKFLOW-ADAPTERS.md) | Selesai (`motion_orchestrator.rs` + `universal_motion_tool.rs`) |
| **5** | Integrasi Preview, Timeline, QC & Export | [`FASE-5-INTEGRASI-PREVIEW-TIMELINE-RENDER.md`](FASE-5-INTEGRASI-PREVIEW-TIMELINE-RENDER.md) | Selesai (`film_project` + `render_cache.rs` + `film_qc.rs`) |
| **6** | Uji Integrasi 8 Skenario & Laporan | [`FASE-6-INTEGRATION-TESTS-8-SKENARIO.md`](FASE-6-INTEGRATION-TESTS-8-SKENARIO.md) | Selesai (`unified_motion_orchestration_e2e.rs`, `8 passed`) |

---

## 3. Aturan Kerja Saat Mengeksekusi Nanti

1. **Satu runtime & satu kontrak:** pertahankan [`core/aetheria-motion/`](../../../core/aetheria-motion/) (`aetheria.universal-motion/v1`), [`core/aetheria-rig/`](../../../core/aetheria-rig/), HTML5 `window.AM` (tanpa Remotion), serta audio engine [`core/voicebox/`](../../../core/voicebox/).
2. **Jangan duplikasi solver:** orchestrator hanya memilih, menyusun dependensi, memvalidasi ownership transform/joint, lalu mendelegasikan ke engine spesialisasi masing-masing.
3. **Verifikasi per batch (`AGENTS.md §2`):** jalankan `cargo test -p <crate>` + `vitest` setiap akhir fase sebelum lanjut ke fase berikutnya, dan simpan full `test:fast` di akhir Fase 6.
