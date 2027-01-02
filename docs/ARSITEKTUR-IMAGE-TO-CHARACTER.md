# Arsitektur: Gambar → Karakter 3D (100% lokal, tanpa Image-to-3D)

Prinsip: **model ML hanya mengukur**, **LLM jadi sutradara**, **engine Aetheria yang membentuk mesh**. Tidak ada model yang menghasilkan mesh langsung.

## Alur besar

```mermaid
flowchart TD
    U["User: upload gambar + prompt"] --> LLM["LLM Aetheria (sutradara)<br/>core/llm-runtime"]

    LLM -->|"1. kirim gambar"| PERC["Lapisan Persepsi (ONNX, CPU)"]

    subgraph PERC_BOX["Lapisan Persepsi - hanya mengukur"]
        P1["anime-seg ISNet<br/>siluet karakter"]
        P2["Segmentasi bagian<br/>rambut/topi/baju/celana/sepatu"]
        P3["MediaPipe Pose + Hands<br/>33 sendi + jari"]
        P4["Depth Anything V2 Large/Small<br/>peta kedalaman"]
        P5["DINOv2-Base<br/>proporsi, gaya, domain, framing"]
        P6["Palet warna per mask"]
    end
    PERC --> PERC_BOX

    PERC_BOX -->|"2. JSON ukuran"| MJ["MeasureDoc JSON<br/>sendi, kontur per bagian,<br/>lebar×kedalaman per tinggi,<br/>warna, gaya"]

    MJ -->|"3. dibaca"| LLM
    LLM -->|"4. tulis skrip"| FP["Forma-Pipe / Rig / Material script"]

    subgraph ENGINE["Engine Aetheria - membentuk"]
        G["core/geometry<br/>human_base_mesh, garment_fit,<br/>hair_lock, loft, sculpt"]
        R["core/rigging<br/>rig + pose dari sendi"]
        M["core/material<br/>anchored_visage_stylized,<br/>palet warna"]
        S["core/scene-core<br/>rakit scene, export GLB"]
        RG["core/render-gpu<br/>npr_v3 / pbr / clay"]
    end
    FP --> G
    FP --> R
    FP --> M
    G --> S
    R --> S
    M --> S
    S --> RG

    RG -->|"5. render PNG"| CRIT["Critic: bandingkan render<br/>vs gambar asli<br/>(mask IoU, sendi, warna)"]
    CRIT -->|"6. selisih"| LLM
    LLM -->|"7. koreksi parameter"| FP
    RG --> OUT["Hasil: GLB rigged + PNG/MP4"]
```

## Siapa mengerjakan apa

| Tahap | Pemilik | Input | Output |
|---|---|---|---|
| 1. Persepsi | Model ONNX (CPU) | Gambar | Mask, sendi, depth, proporsi, warna |
| 2. MeasureDoc | Lapisan persepsi | Output model | JSON ukuran terstruktur |
| 3–4. Sutradara | LLM (`core/llm-runtime`) | MeasureDoc + prompt | Skrip Forma-Pipe / rig / material |
| 5. Bentuk | `core/geometry` | Skrip | Mesh tubuh, pakaian, rambut |
| 5. Rig & pose | `core/rigging` | Sendi dari Pose | Skeleton + skinning + pose |
| 5. Wajah & warna | `core/material` | Gaya + palet | Tekstur wajah anime, warna |
| 5. Render | `core/render-gpu` | Scene | PNG `npr_v3` |
| 6–7. Loop koreksi | LLM + Critic | Render vs gambar | Parameter baru sampai selisih kecil |

## Dari ukuran ke bentuk (contoh nyata)

| Data ukuran | Operasi engine |
|---|---|
| Lebar & kedalaman siluet per tinggi badan | `human_base_mesh` morph + `loft` sections |
| Batas mask baju / celana / sepatu | `garment_fit(region, z_min, z_max, ease, flare)` |
| Kurva tepi rambut (skeleton dari mask rambut) | `hair_lock(points, width, taper)` per helai |
| Titik sendi (siku, tangan di saku, lutut) | Pose rig di `core/rigging` |
| Warna rata-rata tiap mask | `mat(color=...)` / palet style pack |
| Gaya & domain (DINOv2) | Pilih `npr_v3` / `pbr` / `clay`, preset wajah |

## Kenapa ada loop Critic

Satu gambar tidak memberi bagian belakang dan sering salah sedikit di proporsi. Render Aetheria cepat (~80 ms/frame), jadi engine bisa **render → bandingkan mask/sendi dengan gambar asli → LLM koreksi** beberapa kali dalam hitungan detik. Ini yang membuat hasil mendekati gambar tanpa model Image-to-3D.

## Status saat ini

| Komponen | Status |
|---|---|
| `human_base_mesh` (fix midline) | Selesai, di-push `d955baca` |
| `hair_lock`, `garment_fit` | Sedang dites & di-build |
| DINOv2-Base FP32 | Ada lokal |
| anime-seg, Depth Anything V2 Small/Large, MediaPipe | Sedang diunduh |
| `MeasureDoc` compiler + data-driven `ParametricSpec` | Selesai di `core/scene-core/src/construction/measure_doc.rs`, `parametric_maps.rs`, `assets/parametric_maps.json`, & `grammar.rs` |
| Persepsi (`measure_reference`) + Critic (`critique_render`) | Selesai di `core/llm-runtime/src/tool/perception/` (`measure_image.rs`, `critic.rs`, `spec_from_measure.rs`) |
| Skrip uji ONNX kepala (`test_head_predictor.py`) | Dipindahkan ke `scripts/test_head_predictor.py` |

> [!NOTE]
> Penempatan permanen lapisan persepsi disetujui oleh Julio (terkonfirmasi tertulis pada `2027-01-02`) di `core/llm-runtime/src/tool/perception/` (dengan compiler `MeasureDoc -> SemanticConstraint` di `core/scene-core/src/construction/measure_doc.rs`) sesuai gerbang `docs/ARCHITECTURE.md` §3.
