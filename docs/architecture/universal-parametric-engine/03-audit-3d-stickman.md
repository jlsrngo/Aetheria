[← Index](README.md) · [← Bagian 2](02-visi-dan-prinsip-utama.md) · [Bagian 4 →](04-audit-repository-aetheria.md)

---

## 3. AUDIT 3D-STICKMAN

Referensi:
https://github.com/jlsrngo/Aetheria-skills/tree/main/3D-stickman

Periksa seluruh isi skill:

* `SKILL.md`

* Semua dokumentasi referensi.

* Semua script.

* JSON/project schema.

* Contoh input dan output jika tersedia.

Path yang sebelumnya teridentifikasi dan harus diverifikasi ulang:

```text
3D-stickman/
├── SKILL.md
├── references/
│   ├── dunia-dan-benda.md
│   ├── format-adegan.md
│   └── karakter-dan-aksi.md
└── scripts/
    ├── engine3d.py
    ├── dunia.py
    ├── benda.py
    └── tokoh.py
```

Identifikasi secara spesifik:

1. Primitive geometry yang sudah tersedia.

2. Cara membangun environment.

3. Cara membangun bangunan dan objek.

4. Cara membangun karakter.

5. Sistem kamera dan komposisi.

6. Sistem rendering.

7. Sistem pose dan animasi.

8. Format scene JSON.

9. Bagian yang masih bergantung pada preset.

10. Bagian yang terikat pada Python, Pillow, atau FFmpeg.

Jangan menganggap skill ini sudah universal. Identifikasi mana yang bisa digunakan kembali dan mana yang perlu didesain ulang.

### 3.1 Target migrasi

3D-stickman harus menjadi workflow/skill yang menggunakan engine bersama milik Aetheria.

```text
3D-STICKMAN SKILL
       |
       | Semantic scene/design instructions
       v
AETHERIA SCENE DESCRIPTION
       |
       v
UNIVERSAL PROCEDURAL CREATION ENGINE
       |
       +-- Geometry
       +-- Materials
       +-- Lighting
       +-- Camera
       +-- Animation
       +-- Physics
       |
       v
AETHERIA BROWSER RENDERER / EDITOR
```

Jangan merusak workflow lama sebelum kapabilitas penggantinya tersedia dan sudah diuji.


---

[← Index](README.md) · [← Bagian 2](02-visi-dan-prinsip-utama.md) · [Bagian 4 →](04-audit-repository-aetheria.md)
