# Fase 1 — Audit Source Terbaru & Refaktor Image-to-Character Menjadi Workflow Tool

## 1. Audit Kondisi Aktual (`HEAD`)

Audit source code terbaru (`HEAD`, tanpa bergantung pada asumsi laporan audit lama) pada seluruh subsistem berikut beserta dependensinya:

- AI Artist (`studio/artist_3d.rs`, `studio/artist_3d_knowledge.rs`, `tool/image_to_3d.rs`)
- Image-to-Character & Image understanding
- Semantic segmentation
- Character anatomy & Character Blueprint
- Visual Hull, Auto Rig, Cutout Rig, & SDF Extrude
- Parametric Generator (`aetheria-rig::parametric`) & Forma Bridge (`forma_bridge.rs`)
- Forma Core & Forma Lang (`core/forma-core`, `core/forma-lang`, `core/forma-print`, `core/forma-wasm`)
- Scene construction & Mesh validation
- Rigging and animation
- Browser / WASM execution (`apps/src/lib/forma/`)

**Output Audit:** Daftar lengkap sisa implementasi geometri yang masih menduplikasi Forma beserta pemanggilnya.

---

## 2. Refaktor Image-to-Character Menjadi AI Workflow Tool

Image-to-Character wajib terdaftar dan dapat dipanggil melalui **Aetheria AI Artist** sebagai workflow coordinator saja — **tanpa** memiliki kernel geometri terpisah atau generator primitif karakter sendiri.

### 11 Tahap Koordinasi Tool

1. Image input & preprocessing.
2. Visual understanding.
3. View identification.
4. Semantic component decomposition.
5. Anatomy & spatial relationship analysis.
6. Construction IR generation.
7. Forma geometry execution.
8. Mesh & proportion validation.
9. Targeted repair.
10. Rigging integration.
11. Preview & final asset generation.
