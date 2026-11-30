# PART-SPIKE-VOCAB — Kosakata Deklaratif 3D & Decal untuk LLM (M3)

Dokumen ini adalah kontrak ringkas (≤ 1.500 token) yang diberikan ke LLM saat menulis aksesori 3D (`PartSetSpec`) dan decal 2D (`PaintSpec`) untuk `aetheria-rig`. Semua masukan divalidasi oleh Rust (`validate_part_set`, `validate_paint_spec`) sebelum dirender; pelanggaran menghasilkan pesan `[PERIKSA] ...` tanpa panic.

---

## 1. Skema `PaintSpec` (Decal 2D, `tiny-skia`)

```json
{
  "version": 1,
  "size": [512, 512],
  "ops": [
    { "op": "fill", "color": "#242c47" },
    { "op": "grad_linear", "x0": 0, "y0": 0, "x1": 0, "y1": 512, "stops": [[0.0, "#7d5536"], [1.0, "#4f321e"]] },
    { "op": "rect", "x": 24, "y": 24, "w": 464, "h": 464, "radius": 24, "color": null, "stroke": { "color": "#e8dec8", "w": 6 } },
    { "op": "ellipse", "cx": 256, "cy": 256, "rx": 18, "ry": 18, "color": "#d4a243", "stroke": { "color": "#1a1622", "w": 3 } },
    { "op": "poly", "points": [[32, 432], [54, 450], [32, 468], [10, 450]], "color": "#e8dec8", "stroke": { "color": "#d4a243", "w": 3 } },
    { "op": "path", "d": [["M", 0, 396], ["L", 512, 396]], "fill": null, "stroke": { "color": "#e8dec8", "w": 4 } },
    { "op": "repeat", "count": 8, "dx": 64, "dy": 0, "op_ref": { "op": "ellipse", "cx": 32, "cy": 76, "rx": 12, "ry": 12, "color": "#1a1622" } }
  ]
}
```

**Batas G2/G3:** `version == 1`; `size` di `[1, 1024]`; `ops.len()` di `1..=256`; warna hex `#RRGGBB` / `#RRGGBBAA`; `path.d` perintah `["M",x,y]`, `["L",x,y]`, `["C",x1,y1,x2,y2,x,y]`, `["Z"]`; `repeat.count <= 64`. Catatan shader: `DrawKind::MToon` memotong alpha `< 0.45` (hard cutout), jadi hindari pinggiran semi-transparan tipis.

---

## 2. Skema `PartSetSpec` (Bagian 3D Deklaratif)

```json
{
  "version": 1,
  "parts": [
    {
      "id": "satchel_body",
      "bone": "Pelvis",
      "prim": "box",
      "size": [0.15, 0.16, 0.08],
      "round": 0.014,
      "color": "#6b4a2f",
      "at": [0.16, -0.02, 0.02],
      "rotDeg": [0, 90, -6]
    },
    {
      "id": "satchel_flap",
      "bone": "Pelvis",
      "prim": "box",
      "size": [0.155, 0.09, 0.028],
      "round": 0.008,
      "color": "#8a623f",
      "at": [0.02, -0.02, 0.0],
      "rotDeg": [0, 90, -6],
      "rel": { "placeOn": "satchel_body", "face": "+y", "gap": -0.015 },
      "decal": { "targetFace": "+z", "paint": "satchel_flap.json" }
    }
  ]
}
```

### Primitif (`prim`)
1. `box`: butuh `size: [x, y, z]`, opsional `round` (`0..=0.5`). UV `[0,1]^2` per sisi.
2. `sphere`: elipsoid, butuh `size: [x, y, z]`.
3. `capsule`: kapsul vertikal `+Y`, butuh `size: [x, y, z]`.
4. `lathe`: rotasi sekitar `+Y`, butuh `profile: [[y, r], ...]` (`2..=48` titik). UV silindris `(u=theta/2pi, v=panjang busur)`.
5. `sweep`: tabung/pita sepanjang `path: [[x,y,z], ...]` (`2..=64` titik) + `radiusProfile: [r, ...]`. Opsional `size: [sx, sy, sz]` untuk rasio lebar-tebal pita (mis. jubah/tali).

### Tulang yang Diizinkan (`bone` & `mirrorBone`)
`Pelvis`, `SpineLower`, `SpineUpper`, `Neck`, `Head`, `ShoulderL`, `UpperArmL`, `ForeArmL`, `HandL`, `ShoulderR`, `UpperArmR`, `ForeArmR`, `HandR`, `ThighL`, `ShinL`, `FootL`, `ToeL`, `ThighR`, `ShinR`, `FootR`, `ToeR`.

### Operator Relasional & Cermin
- `rel.placeOn`: ID bagian acuan; `face` salah satu `"+x" | "-x" | "+y" | "-y" | "+z" | "-z"`; `gap` di `[-1, 1]`.
- `rel.alignTo` + `rel.alignAxis` (`"x" | "y" | "z"`).
- `mirrorBone`: membuat mesh CCW terpisah yang dicerminkan pada sumbu X dan dipasang ke `mirrorBone` (tanpa skala negatif).

### Batas G2/G3
- `parts.len()` di `1..=24`, semua `id` unik.
- Dimensi/radius di `[0.005, 2.0]` m, offset `|at[i]| <= 2.0` m, kedalaman rantai `rel <= 4` tanpa siklus.
- `decal.paint` wajib path relatif aman (tanpa `..`, awalan `/`, atau drive letter).
- Anggaran mesh: `<= 4.000` vertex/part, `<= 20.000` total vertex/karakter.

---

## 3. Protokol Uji M3 (Praregistrasi — Status: **BELUM DIJALANKAN**)

Eksekusi LLM berbayar **tidak dijalankan** dalam spike ini sampai owner memberi persetujuan tertulis `"GO M3 <anggaran maks>"`.

- **Tugas (`N = 3`):** (1) tas selempang kulit + tutup bermotif, (2) sepatu bot kulit tinggi kiri/kanan + trim manset, (3) jubah bahu kaku + bordir tepi + bros.
- **Kondisi (2 × 3 = 6 run per model):**
  - **Kondisi A (0-round):** LLM hanya menerima dokumen kosakata ini + deskripsi teks singkat, lalu keluaran JSON langsung divalidasi & dirender offline lewat:
    ```bash
    cargo run -p aetheria-rig --example part_spike -- validate-render --spec <path.json> --out <dir>
    ```
  - **Kondisi B (1-round visual feedback):** LLM menerima pesan `[PERIKSA]` (jika gagal) atau lembar 4-sudut `validate_sheet.png` dari Kondisi A, lalu mengirim maksimal 1 revisi JSON.
- **Metrik wajib dilaporkan:** laju lulus first-pass G2/G3/G4, jumlah token & biaya aktual, jumlah vertex/byte, dan lembar A/B buta untuk dinilai owner.
