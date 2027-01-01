# Cara Uji `head_predictor_convnext_int8.onnx` di Aetheria

## 1. Download 3 file dari Google Drive
Dari folder **`MyDrive/Aetheria_head_ml/output/`**, download **3 file ini saja** (total ~27,5 MB) lalu taruh di root folder `F:\JS\Aetheria\`:
1. `head_predictor_convnext_int8.onnx` (~27,5 MB)
2. `schema.json` (~3 KB)
3. `training_metrics.json` (~1 KB)

> Jangan commit file `.onnx` ke git. File `best_model.pt`, `last_model.pt`, `fp32.onnx`, dan `.onnx.data` cukup dibiarkan sebagai backup di Google Drive.

## 2. Pastikan dependency Python terpasang
```powershell
pip install onnxruntime pillow numpy
```

## 3. Uji prediksi JSON saja (CPU, tanpa GPU)
```powershell
python scripts/test_head_predictor.py --image "path\ke\foto_wajah.jpg"
```
Output: waktu inferensi CPU (ms) dan JSON `head_spec` hasil prediksi model.

## 4. Uji end-to-end: prediksi JSON + render 3D di Aetheria
Pastikan `target\debug\aetheria-engine.exe` sudah ter-build (`npm run build:engine`), lalu jalankan:
```powershell
python scripts/test_head_predictor.py --image "path\ke\foto_wajah.jpg" --render
```
Atau mode clay hangat (untuk membandingkan dengan referensi *clay sculpt*):
```powershell
python scripts/test_head_predictor.py --image "path\ke\foto_wajah.jpg" --render --clay
```

Hasil render 3 sudut otomatis tersimpan di `predicted_out\`:
- `predicted_front.png`
- `predicted_3q.png`
- `predicted_side.png`
- `models\predicted_head.glb`

## Opsi lengkap
| Flag | Default | Fungsi |
|---|---|---|
| `--model` | `head_predictor_convnext_int8.onnx` | Path file ONNX INT8 |
| `--schema` | `schema.json` | Path file `schema.json` |
| `--image` | *(wajib)* | Path foto/ilustrasi referensi |
| `--render` | off | Bangun GLB via `forma_pipe` & render 3 sudut |
| `--clay` | off | Pakai warna *warm clay* |
| `--out-dir` | `predicted_out` | Folder output PNG & GLB |
| `--engine` | `target\debug\aetheria-engine.exe` | Path binary engine |
| `--port` | `4250` | Port headless engine |
