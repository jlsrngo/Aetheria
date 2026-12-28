# Panduan Lengkap & Handoff: `Aetheria-Forma-VL v2` (`Qwen2.5-VL-7B` QLoRA)

Dokumen ini adalah panduan lengkap lintas-komputer untuk memahami **tujuan training 15 jam**, **struktur file output di Google Drive**, **cara menjalankan & menguji model end-to-end dengan Aetheria Engine**, serta **cara melanjutkan tuning Tahap 2 / DPO** tanpa mengulang dari nol.

> **Branch & Baseline Repo:** `feat/head-groom-polish` (minimal commit `67335e4a` ke atas)  
> **Notebook Training:** [`train_aetheria_forma_vl.ipynb`](train_aetheria_forma_vl.ipynb)  
> **Dokumen Arsitektur Terkait:** [`docs/ARSITEKTUR-IMAGE-TO-CHARACTER.md`](docs/ARSITEKTUR-IMAGE-TO-CHARACTER.md), [`docs/HOW-LLM.md`](docs/HOW-LLM.md)

---

## 1. Tujuan & Posisi Model di Arsitektur Aetheria

Model ini **BUKAN** pengganti Aetheria Engine dan **BUKAN** generator segitiga acak seperti Hunyuan3D-2.  
Tujuannya adalah menjadi **Spesialis 3D Grammar-Compliant (*Inverse Procedural 3D*)** yang menerima **gambar referensi + angka ukuran (`CoordinateJSON`) / laporan revisi**, lalu mengeluarkan **koordinat & skrip deklaratif yang 100% patuh pada kontrak Aetheria** (`Forma-Pipe`, `Material IR`, `Rig-Pipe`).

```text
User (Chat + Gambar Referensi)
  │
  ▼
[LLM UTAMA / Sutradara (`core/llm-runtime`)]
  ├──► Tool 1: Model Persepsi Ringan (ONNX CPU: anime_seg / SegFormer / MediaPipe / Depth)
  │             -> Menghasilkan `CoordinateJSON` (proporsi, sendi, lebar per z, palet warna murni)
  │
  ├──► Tool 2: Aetheria-Forma-VL v2 (MODEL INI + kunci `grammar/*.gbnf`)
  │             -> Menerjemahkan Gambar + CoordinateJSON -> Skrip `Forma-Pipe` / `Material IR` / `Rig-Pipe`
  │             -> Juga menerima Critic Report JSON untuk revisi bedah di dalam Loop!
  │
  └──► Tool 3: Engine Aetheria (`core/geometry`, `core/material`, `core/rigging`, `core/render-gpu`)
                -> Membentuk mesh 3D asli 360° (part terpisah, siap rig) -> Render 4 sudut
                -> Jika masih kurang -> Critic Report balik ke LLM Utama -> LOOP!
```

### Kenapa Pendekatan Ini Dipilih (Ringkasan Eksperimen Sebelumnya)
- **Hunyuan3D-2 (Image-to-Mesh):** bagus secara bentuk, tapi butuh GPU besar (VRAM 8–24 GB), lambat/OOM di CPU RAM 12 GB, dan hasilnya 1 bongkahan *soup mesh* menyatu (susah di-rig & tidak masuk Forma-Pipe).
- **Dual-Depth 2.5D:** sangat mirip dari depan/belakang (IoU `0.936`), tapi tampak samping 90° gepeng seperti bantal.
- **Forma-Pipe Pahat ala Blender (`sculpt`, `loft(smooth=true)`, `sweep`, `hair_lock`, `garment_fit`) + `Aetheria-Forma-VL`:** 100% 3D asli 360° (bukan bantal), bagian terpisah siap rig, jalan lokal di CPU RAM 12 GB (`GGUF Q4_K_M` ~4,8 GB), dan 0% error sintaks saat dikunci `grammar/*.gbnf`.

---

## 2. Spesifikasi Training yang Baru Diselesaikan (~15 Jam di Colab Pro L4)

| Item | Nilai Aktual |
| :--- | :--- |
| **Base Model** | `unsloth/Qwen2.5-VL-7B-Instruct-bnb-4bit` (`8,5B` total parameter) |
| **Adapter Fine-Tuning** | QLoRA 4-bit + **RSLoRA `r=64, alpha=128`** (Vision + Language + Attention + MLP) |
| **Parameter Dilatih** | `206.086.144` parameter (`2,43%`) |
| **Dataset Latih / Val** | **`11.328` sampel latih** (`6.366` gambar multimodal preloaded di RAM) + `200+` validasi |
| **Jadwal Training** | **3 Epoch = `2.124` step**, `batch_size = 8 × grad_accum 2 = 16`, BF16 + TF32, cosine LR `1e-4` |
| **Hardware Training** | Google Colab Pro **NVIDIA L4 (22,5 GB VRAM)**, ~15 jam |
| **Validasi Data** | **100% sampel lulus validator grammar** (`forma_pipe.gbnf`, `aetheria_material.gbnf`, `aetheria_rig.gbnf`) |

### 7 Aliran Dataset yang Dilatih
1. **Full-Body Anime (`skytnt/fbanimehq`, CC0-1.0):** gambar anime full-body + MediaPipe Pose → `CoordinateJSON` → resep *Blender-style Chibi/Anime Sculpt* (`loft(smooth=true)`, `sweep`, `sculpt`, `hair_lock`) dan *Modular Character* (`human_base_mesh`, `garment_fit`, `hair_lock`).
2. **Portrait Realistis & Anime (`flwrlabs/celeba` + `huggan/anime-faces`):** MediaPipe Face → `head_base_mesh` + `head_sculpt` + `head_hair_groom` + `head_brows` + `head_eyes` + `head_bust_trim`.
3. **4-View Stylized Turnaround (`okho2479/roblox-multiview-avatars`):** grid 2×2 (Front/Back/Left/Right) + `CoordinateJSON` → karakter 360° Forma-Pipe.
4. **Hard-Surface Multimodal (`redcathode/thingiverse-openscad` thumbnails + `prithivMLmods/OpenSCAD-Code-to-3D-HF` dengan auto-render blueprint Front+Top):** AST-transpiled ke `Forma-Pipe`.
5. **Blender `bpy` Parametrik (`3dcodeverse/3dcodeverse-2m`):** transpiled ke `Forma-Pipe`.
6. **Critic-Loop Self-Correction (*Perturbation-to-Fix*):** skrip cacat (geser posisi/skala/warna) + `Critic Report JSON` → patch perbaikan bedah `Forma-Pipe`.
7. **Material IR (`aetheria_material.gbnf`) & Rig-Pipe (`aetheria_rig.gbnf`):** JSON material PBR/Toon/Face-SDF/Anisotropic-Hair dan kerangka rig IK/mirror/shapekey.

---

## 3. File di Google Drive & Apa yang Harus Di-Download ke Komputer Lain

Semua hasil training tersimpan di Google Drive:
**`MyDrive/Aetheria_forma_vl_7b_v2/`**

```text
MyDrive/Aetheria_forma_vl_7b_v2/
├── training_metrics.json            <- Catatan train_loss, eval_loss, peak_vram_gb, waktu
├── lora_adapter/                    <- SIMPAN DI DRIVE! Untuk lanjut fine-tune Tahap 2 / DPO
├── dataset_cache/                   <- Cache JSONL train/val (untuk evaluasi atau Tahap 2)
├── checkpoints/                     <- Checkpoint sementara (boleh dihapus jika export sudah beres)
└── export/                          <- DOWNLOAD ISI FOLDER INI KE KOMPUTER PENGUJI!
    ├── aetheria-forma-vl-7b-Q4_K_M.gguf         (4,4 GB — model utama siap jalan CPU/GPU)
    ├── mmproj-aetheria-forma-vl-7b-F16.gguf     (1,3 GB — vision encoder untuk baca gambar!)
    ├── forma_pipe.gbnf                          (grammar pengunci Forma-Pipe)
    ├── aetheria_material.gbnf                   (grammar pengunci Material IR)
    ├── aetheria_rig.gbnf                        (grammar pengunci Rig-Pipe)
    └── README_RUN_LOCAL.txt
```

### Langkah Download di Komputer Baru
Buat folder **`forma_vl_models/`** di root repo Aetheria (sudah masuk `.gitignore`, **JANGAN commit `.gguf` ke git!**) lalu taruh file dari `export/` ke dalamnya:
- `forma_vl_models/aetheria-forma-vl-7b-Q4_K_M.gguf`
- `forma_vl_models/mmproj-aetheria-forma-vl-7b-F16.gguf`

*(Jika Sel 8 sempat terputus sebelum export GGUF selesai, jangan khawatir: selama `lora_adapter/` sudah tersimpan di akhir Sel 6, Anda cukup buka Colab, mount Drive, jalankan Sel 1–2, muat `lora_adapter/` dengan `FastVisionModel.from_pretrained(LORA_DIR, load_in_4bit=True)`, lalu jalankan Sel 8 saja — cuma butuh ~10 menit!)*

---

## 4. Persiapan Lingkungan di Komputer Baru

### A. Ambil Kode Terbaru & Build Engine Aetheria
```powershell
git fetch origin
git checkout feat/head-groom-polish
git pull origin feat/head-groom-polish
npm run build:engine
```
Pastikan binary `target\debug\aetheria-engine.exe` sudah terbentuk (sudah mencakup primitif baru `hair_lock` dan `garment_fit` + fix `human_base_mesh` & `head_hair_groom`).

### B. Pasang `llama.cpp` (`llama-server`)
Unduh rilis terbaru `llama.cpp` untuk Windows/Linux dari https://github.com/ggml-org/llama.cpp/releases:
- **Komputer tanpa GPU (CPU RAM 12 GB+):** ambil paket `llama-...-bin-win-cpu-x64.zip` (atau `avx2`).
- **Komputer dengan GPU NVIDIA (VRAM ≥ 8 GB):** ambil paket `llama-...-bin-win-cuda-12.x-x64.zip` (jauh lebih cepat, ~20–60 token/detik!).

### C. Jalankan `llama-server` Lokal
**Mode CPU (RAM 12 GB, tanpa GPU):**
```powershell
llama-server.exe `
  -m forma_vl_models\aetheria-forma-vl-7b-Q4_K_M.gguf `
  --mmproj forma_vl_models\mmproj-aetheria-forma-vl-7b-F16.gguf `
  --host 127.0.0.1 --port 8081 --ctx-size 4096 --threads 4
```

**Mode GPU NVIDIA (VRAM ≥ 8 GB, super cepat):**
```powershell
llama-server.exe `
  -m forma_vl_models\aetheria-forma-vl-7b-Q4_K_M.gguf `
  --mmproj forma_vl_models\mmproj-aetheria-forma-vl-7b-F16.gguf `
  --host 127.0.0.1 --port 8081 --ctx-size 4096 -ngl 99
```

Cek server hidup:
```powershell
curl http://127.0.0.1:8081/health
```
Jika mengembalikan `{"status":"ok"}`, model siap diuji!

---

## 5. Cara Menguji Model (4 Level Uji Lengkap)

Simpan skrip berikut (misal di luar repo atau di folder scratch sementara seperti `test_forma_vl_e2e.py` — jangan di-commit) untuk menguji **semua 4 kemampuan model langsung melawan Aetheria Engine**:

```python
import base64
import json
import os
import subprocess
import sys
import time
import urllib.request

LLAMA_URL = "http://127.0.0.1:8081/v1/chat/completions"
ENGINE = r"target\debug\aetheria-engine.exe"
GRAMMAR_FORMA = open(r"grammar\forma_pipe.gbnf", "r", encoding="utf-8").read()
GRAMMAR_MAT = open(r"grammar\aetheria_material.gbnf", "r", encoding="utf-8").read()
GRAMMAR_RIG = open(r"grammar\aetheria_rig.gbnf", "r", encoding="utf-8").read()

SYSTEM_PROMPT = (
    "You are Aetheria-Forma-VL, the dedicated 3D geometry, material, and rigging specialist invoked by Aetheria's Main LLM Director. "
    "Given a reference image, CoordinateJSON measurements, or a Critic-Loop revision report, emit strictly valid "
    "Aetheria Forma-Pipe code (grammar/forma_pipe.gbnf), Material IR JSON (grammar/aetheria_material.gbnf), or Rig-Pipe (grammar/aetheria_rig.gbnf). "
    "Output ONLY the executable code or JSON with zero markdown fences, zero prose, and zero invalid operators."
)


def call_forma_vl(prompt_text, image_path=None, grammar=None, max_tokens=1024, temp=0.15):
    user_content = []
    if image_path and os.path.exists(image_path):
        b64 = base64.b64encode(open(image_path, "rb").read()).decode("ascii")
        ext = os.path.splitext(image_path)[1].lower().lstrip(".")
        mime = "image/png" if ext == "png" else "image/jpeg"
        user_content.append({"type": "image_url", "image_url": {"url": f"data:{mime};base64,{b64}"}})
    user_content.append({"type": "text", "text": prompt_text})

    body = {
        "model": "aetheria-forma-vl-7b",
        "messages": [
            {"role": "system", "content": SYSTEM_PROMPT},
            {"role": "user", "content": user_content},
        ],
        "temperature": temp,
        "max_tokens": max_tokens,
    }
    if grammar:
        body["grammar"] = grammar

    t0 = time.time()
    req = urllib.request.Request(
        LLAMA_URL,
        data=json.dumps(body).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=600) as resp:
        res = json.loads(resp.read().decode("utf-8"))
    dt = time.time() - t0
    text = res["choices"][0]["message"]["content"].strip()
    return text, dt


def compile_and_render_aetheria(forma_script, out_dir, port=4295, strict=False, profile="npr_v2"):
    os.makedirs(os.path.join(out_dir, "models"), exist_ok=True)
    open(os.path.join(out_dir, "generated.forma"), "w", encoding="utf-8").write(forma_script)

    env = os.environ.copy()
    env["PORT"] = str(port)
    proc = subprocess.Popen(
        [ENGINE, "--headless", "--port", str(port)],
        cwd=out_dir, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    base = f"http://127.0.0.1:{port}"

    def auth():
        raw = open(os.path.join(os.path.expanduser("~"), ".aetheria", "dev-server-password")).read().strip()
        return "Basic " + base64.b64encode(raw.encode()).decode()

    def req(m, p, b=None):
        r = urllib.request.Request(
            base + p,
            data=json.dumps(b).encode() if b else None,
            headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream", "Authorization": auth()},
            method=m,
        )
        with urllib.request.urlopen(r, timeout=180) as resp:
            return json.loads(resp.read().decode())

    try:
        for _ in range(60):
            try:
                if req("GET", "/api/health").get("healthy"):
                    break
            except Exception:
                time.sleep(0.3)
        req("POST", "/api/desktop/init-workspace", {"folderPath": os.path.abspath(out_dir)})

        fp = req("POST", "/mcp", {
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "rig_studio", "arguments": {
                "action": "forma_pipe",
                "script": forma_script,
                "scene": True,
                "session": False,
                "strict": strict,
                "outputPath": "models/out.glb",
            }},
        })
        is_err = fp["result"].get("isError", False)
        txt = fp["result"]["content"][0]["text"]
        print(f"AETHERIA FORMA_PIPE isError={is_err}\n{txt[:600]}")
        glb = os.path.join(out_dir, "models", "out.glb")
        if is_err or not os.path.exists(glb):
            return False

        for lbl, orbit, pitch in [("front", 0.0, 2.0), ("3q", -28.0, 6.0), ("side", 90.0, 2.0), ("back", 180.0, 2.0)]:
            rr = req("POST", "/api/studio/viewport/render", {
                "modelPath": os.path.abspath(glb),
                "width": 768, "height": 768,
                "orbitDeg": orbit, "pitchDeg": pitch, "distance": 2.35,
                "pan": [0.0, 0.0], "profile": profile, "showFloor": False,
                "backgroundColor": [0.96, 0.96, 0.97, 1.0],
            })
            op = os.path.join(out_dir, f"render_{lbl}.png")
            open(op, "wb").write(base64.b64decode(rr["data"]["pngBase64"]))
            print(f"  SAVED {op} (tris={rr['data']['triangleCount']}, ms={rr['data']['renderMs']})")
        return True
    finally:
        proc.terminate()
        proc.wait(timeout=5)


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "all"
    img = sys.argv[2] if len(sys.argv) > 2 else None

    if mode in ("all", "text"):
        print("\n=== UJI 1: Hard-Surface Text -> Forma-Pipe (GBNF Locked) ===")
        code, dt = call_forma_vl(
            "Generate GBNF-valid Aetheria Forma-Pipe geometry for: A cylindrical sci-fi pedestal base 80mm diameter, 20mm height, with a centered 40mm diameter pillar 90mm tall and a 16mm through-hole.",
            grammar=GRAMMAR_FORMA,
        )
        print(f"Generated in {dt:.1f}s:\n{code}\n")
        compile_and_render_aetheria(code, "predicted_out_test_hardsurface", port=4291, strict=True, profile="clay")

    if mode in ("all", "image") and img:
        print("\n=== UJI 2: Image + CoordinateJSON -> 360° Character Forma-Pipe ===")
        coord = {
            "schema": "aetheria.coordinate_doc/v1",
            "style": "chibi",
            "height_m": 1.25, "shoulder_width": 0.92, "waist_width": 0.94, "hip_width": 0.96,
            "chest_depth": 0.92, "limb_thickness": 0.94, "head_scale": 1.18, "has_hat": True,
            "lower_kind": "shorts",
            "palette_rgb": {
                "skin": [0.99, 0.88, 0.79], "hair": [0.30, 0.21, 0.17],
                "head": [0.95, 0.62, 0.26], "upper": [0.96, 0.92, 0.86],
                "lower": [0.31, 0.38, 0.49], "feet": [0.49, 0.36, 0.28],
            },
        }
        code, dt = call_forma_vl(
            f"Build a 360-degree anime 3D character in GBNF-valid Aetheria Forma-Pipe matching this reference image and exact CoordinateJSON measurements:\n{json.dumps(coord)}",
            image_path=img,
            grammar=GRAMMAR_FORMA,
        )
        print(f"Generated in {dt:.1f}s:\n{code}\n")
        compile_and_render_aetheria(code, "predicted_out_test_char", port=4292, strict=False, profile="npr_v2")

    if mode in ("all", "critic"):
        print("\n=== UJI 3: Critic-Loop Self-Correction Patch ===")
        buggy = 'hat_crown = sphere(0.145, 32) | scale(1.12, 1.06, 0.72) | move(0.0, 0.004, 1.020) | smooth(60) | mat("hat", color=(0.750, 0.420, 0.060), roughness=0.74)'
        rep = {"part": "hat_crown", "issues": [{"type": "position_offset", "delta_x": 0.0, "delta_z": 0.045, "zone_iou": 0.71}, {"type": "color_mismatch", "target_rgb": [0.95, 0.62, 0.26], "delta_luma": 0.20}]}
        fixed, dt = call_forma_vl(
            f"CRITIC LOOP REVISION REQUEST (from Main LLM Director):\nCritic Report JSON: {json.dumps(rep)}\nCurrent Forma-Pipe script with defects:\n{buggy}\n\nReturn the corrected, GBNF-valid Forma-Pipe script fixing all reported defects.",
            grammar=GRAMMAR_FORMA,
        )
        print(f"Critic Fixed in {dt:.1f}s:\n{fixed}\n")

    if mode in ("all", "mat_rig"):
        print("\n=== UJI 4: Material IR (aetheria_material.gbnf) & Rig-Pipe (aetheria_rig.gbnf) ===")
        mat_json, dt1 = call_forma_vl(
            'Author an Aetheria Material IR JSON (grammar/aetheria_material.gbnf) for material "stylized_anime_skin" with base_color=[0.99, 0.88, 0.79], roughness=0.78, metallic=0.0, toon=True, surfaceMode="face_sdf".',
            grammar=GRAMMAR_MAT, max_tokens=512,
        )
        print(f"Material IR ({dt1:.1f}s):\n{mat_json}\n")
        rig_code, dt2 = call_forma_vl(
            "Generate a GBNF-valid Aetheria Rig-Pipe skeleton (grammar/aetheria_rig.gbnf) for a character with height_m=1.25, pelvis_z=0.60, shoulder_x=0.14, shoulder_z=0.92, hip_x=0.09, head_top_z=1.20.",
            grammar=GRAMMAR_RIG, max_tokens=512,
        )
        print(f"Rig-Pipe ({dt2:.1f}s):\n{rig_code}\n")
```

### Cara Menjalankan Skrip Uji
```powershell
# Uji semua mode (text + critic + material + rig + image jika path gambar diberikan):
python test_forma_vl_e2e.py all "path\ke\gambar_karakter.jpg"

# Atau uji satu per satu:
python test_forma_vl_e2e.py text
python test_forma_vl_e2e.py image "path\ke\gambar_karakter.jpg"
python test_forma_vl_e2e.py critic
python test_forma_vl_e2e.py mat_rig
```

---

## 6. Cara Menilai Kualitas Hasil (Checklist Evaluasi)

Periksa 5 kriteria ini setelah menjalankan uji:
1. **Kepatuhan Grammar & Eksekusi Engine (`isError=False`):** skrip hasil model langsung ter-compile oleh `aetheria-engine.exe` menjadi `.glb` tanpa error operator/argumen.
2. **Keutuhan 3D 360° (Cek `render_side.png` & `render_back.png`):** kepala, topi, lengan, torso, celana, dan sepatu harus bulat 3D nyata (**bukan bantal gepeng**).
3. **Kepatuhan Koordinat:** angka `height_m`, `palette_rgb`, `has_hat`, `lower_kind` yang diberikan di `CoordinateJSON` benar-benar diikuti oleh model (tidak mengarang warna/proporsi sendiri).
4. **Akurasi Critic Loop (Uji 3):** `z` bergeser tepat `+0.045` (`1.020 -> 1.065`) dan `color` kembali ke `(0.950, 0.620, 0.260)`.
5. **Kualitas Visual `render_front.png` vs Referensi:** cek apakah perlu:
   - Dipasangkan dengan **Vector UV Painter** (untuk mata anime tajam + detail jahitan denim tanpa piksel kotor 2D), atau
   - **Lanjut Fine-Tuning Tahap 2 / DPO** dari `lora_adapter/` di Google Drive!

---

## 7. Catatan Penting Engine (Supaya Komputer Baru Tidak Mengulang Temuan Lama)

1. **Bug Renderer `npr_v3`/`pbr` pada GLB Bertekstur Padat:** gunakan `profile: "npr_v2"` atau `"clay"` untuk hasil render tekstur yang tajam (pada `npr_v3`/`pbr` masih ditemukan artefak *stipple/checkerboard* halus pada mesh padat bertekstur).
2. **Pewarnaan Anime yang Bersih:** jangan menempel piksel foto 2D mentah ke UV kepala/baju (garis tinta & bayangan 2D akan bocor di dagu/pipi/samping). Gunakan warna material bersih + **Vector UV Texture** (mata gradasi, bulu mata, blush, jahitan denim) atau `anchored_visage_stylized`.
3. **Kapasitas Primitif Baru yang Sudah Tersedia di Engine:**
   - `hair_lock(points, width, thickness, taper, segs, flutes, groove, twist, out_dir)` — helai rambut anime meruncing manifold (`core/geometry/src/core/model/primitives/hair_lock.rs`).
   - `garment_fit(body, region, ease, thickness, flare, hem, z_min, z_max, arm_reach, smooth)` — cangkang pakaian 2 sisi membungkus `human_base_mesh` (`core/geometry/src/core/model/primitives/garment_fit.rs`).
   - `human_base_mesh` sudah lolos 10/10 matrix `strict=true` (commit `d955baca`).
   - `head_hair_groom` + `head_brows` ray-projection + bust cap tajam sudah beres (commit `93556996`).
4. **Cara Lanjut Tuning Tahap 2 / DPO (Jika Hasil Masih Kurang):**
   - **Jangan ulang training 15 jam dari nol!**
   - Di Colab, muat **`MyDrive/Aetheria_forma_vl_7b_v2/lora_adapter/`**, tambahkan hanya data kasus yang masih lemah (misal hasil gagal + perbaikan dari `aetheria-engine.exe` + resep karakter baru dengan `loft`/`sweep`/`sculpt`), lalu latih ringan **1 epoch (`lr = 2e-5`)** atau **DPO** (~20–45 menit di L4) dan export ulang ke GGUF.

---

## 8. Prompt Handoff (Copy-Paste ke Agent AI di Komputer Baru)

Jika Anda membuka repo ini di komputer lain dan ingin agent AI langsung memahami seluruh konteks & menguji model hasil training 15 jam ini, kirim pesan berikut:

> Baca `TEST_AETHERIA_FORMA_VL.md` dan `docs/ARSITEKTUR-IMAGE-TO-CHARACTER.md`. Saya sudah selesai training `Aetheria-Forma-VL v2` (`Qwen2.5-VL-7B` QLoRA `r=64`, 11.328 sampel, 3 epoch di Colab Pro L4) dan sudah menaruh file `aetheria-forma-vl-7b-Q4_K_M.gguf` + `mmproj-aetheria-forma-vl-7b-F16.gguf` di `forma_vl_models/`. Tolong jalankan uji 4 level (Hard-Surface, Image+CoordinateJSON Character, Critic-Loop, Material IR & Rig-Pipe) langsung ke `aetheria-engine.exe`, evaluasi hasil render 4 sudutnya (`npr_v2` & `clay`), lalu laporkan skor dan saran perbaikan (apakah cukup integrasi ke `core/llm-runtime` atau perlu Tahap 2 / DPO).
