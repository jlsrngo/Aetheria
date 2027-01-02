# Perception Benchmark (`benchmarks/perception/`)

Benchmark pengukuran gambar referensi (`measure_reference`) dan loop `critique_render` pada render nyata dari engine (bukan siluet 2D analitik) serta slot untuk foto/gambar nyata dari manusia.

## Struktur `manifest.json`

```json
{
  "version": 1,
  "tolerance_policy": "Provisional un-tuned reporting tolerances (final gate thresholds to be set by Julio)",
  "real_photo_status": "0, menunggu gambar dari Julio",
  "engine_rendered_cases": [
    {
      "id": "vessel_front_dark",
      "shape": "tapered_vessel",
      "category": "non_organic_loft",
      "condition": "front_level_navy_bg_top_key",
      "image": "renders/vessel_front_dark.png",
      "ground_truth_source": "geometry::measure on 3D PolyMesh (not image pixels)",
      "ground_truth": {
        "reference_height_m": 1.0,
        "aspect_ratio": 0.6,
        "slice_widths": [
          { "z_frac": 0.25, "width_ratio": 0.44 },
          { "z_frac": 0.50, "width_ratio": 0.60 },
          { "z_frac": 0.75, "width_ratio": 0.40 }
        ],
        "landmarks": {
          "top": [0.5, 1.0],
          "bottom": [0.5, 0.0],
          "mid_l": [0.0, 0.5],
          "mid_r": [1.0, 0.5]
        }
      },
      "tolerance": {
        "aspect_ratio": 0.08,
        "slice_width": 0.08,
        "landmark": 0.08
      }
    }
  ],
  "real_photo_cases": []
}
```

## Cara Menambah Foto / Gambar Nyata (Untuk Julio)

1. Taruh file foto/gambar referensi (`.png` / `.jpg` / `.webp`) di `benchmarks/perception/photos/`.
2. Tambahkan entri ke array `real_photo_cases` di `benchmarks/perception/manifest.json` dengan format kasus yang sama di atas (`id`, `shape`, `category`, `condition`, `image: "photos/<nama>.jpg"`, `ground_truth_source`, `ground_truth`, dan `tolerance` pilihan Anda).
3. Jalankan benchmark lokal:

```bash
node scripts/run-perception-bench.mjs
```

> Catatan: `benchmarks/` tidak pernah dibundel secara statis ke binary engine (`AGENTS.md` §1.4). Runner gagal otomatis bila total kasus yang dijalankan = 0.
