# Sistem Desain UI & Standar Paket Skill Motion

> Rujukan terperinci dari [`AGENTS.md`](../../AGENTS.md).

## 1. Sistem Desain UI (`apps/src/`)

Rujukan visual: aplikasi Aetheria Agent ([`apps/design.md`](../../apps/design.md)). Semua komponen UI **wajib** memakai variabel CSS dari `apps/src/index.css`, bukan nilai literal.

1. **Sudut:** panel/kontainer `--radius-panel` (12px); kartu/bubble/baris file `--radius-card` (10px); tombol/input/ikon `--radius-control` (8px); nav/chip/badge `--radius-pill` (999px). Sudut 0° hanya untuk elemen yang menempel penuh ke tepi jendela.
2. **Warna:** `--bg-app`, `--bg-panel`, `--bg-card`, `--border-color`, `--text-primary`, `--text-secondary`. **Dilarang hex literal baru** — nilainya berbeda per tema.
   * **Emerald/hijau diblokir 100%** di seluruh UI aplikasi: dilarang memakai kelas `emerald-*` / `green-*`, token bernama `emerald`, maupun hex hijau (`#10B981`, `#34D399`, `#059669`, `#22c55e`, dst.), termasuk sebagai aksen status "aktif".
   * Aksen fungsional yang diizinkan: putih/netral untuk aktif/selesai, amber untuk proses berjalan/peringatan, rose untuk rekam/render/error.
3. **Border & bayangan:** pemisah modul 1px `--border-color`, bukan garis putih kontras. Shadow hanya untuk elemen mengambang (nav pill, dropdown, modal).
4. **Tipografi:** Inter untuk label, judul, isi, dan tombol. Monospace hanya untuk angka dan kode (ukuran file, frame, FPS, timestamp). Label kecil boleh all-caps + `tracking-wide`, tidak wajib.
5. **Layout & ketahanan:** layout 4 panel — Activity rail (selalu terlihat) | Explorer | Stage + Timeline | Chat. Navigasi bawah berupa pill mengambang, bukan footer full-width. Kegagalan preview hanya boleh me-remount area player; dilarang mereload seluruh window.

## 2. Standar Paket Skill Motion (`.aetheria/skills/mg-*`)

Paket skill eksternal dikelola di repo terpisah dan ditarik ke `.aetheria/skills/mg-*` (di-ignore git) melalui `npm run skills:pull`, lalu diverifikasi lewat `npm run skills:test` — pastikan `skills:pull` telah dijalankan saat menguji skill agar guard `motionHarnessSpec.test.ts` & `story_camera_lint.rs` tidak mengembalikan set kosong.

Setiap skill di `.aetheria/skills/mg-*` wajib mematuhi struktur paket standar berikut (diverifikasi oleh `motionHarnessSpec.test.ts` & `story_camera_lint.rs`):

```
.aetheria/skills/mg-<slug>/
  SKILL.md                     # Panduan utama <= 150 baris (Bahasa Inggris, tanpa boilerplate terlarang)
  tokens.json                  # Palet hex, tipografi, timing/motion tokens
  assets/                      # Aset visual render nyata (bukan placeholder)
    character-gallery.png      # (atau visual-gallery.png untuk skill non-karakter)
    qc-sheet-example.jpg       # Contoh lembar Self-QC 3 frame/shot (start, mid, end)
  references/
    camera.md                  # Panduan kamera, safe zone, pemicu kata ("word"), & Self-QC
  examples/
    kit.json                   # Manifes kit deklaratif (wajib untuk generic story kits)
    story.example.json         # Contoh kanonik 1080x1920 (9:16) dengan cameraStyle/camera aktif
    story.html                 # Harness pratinjau/render lokal 1080x1920
    script/                    # Runtime JS yang di-seed otomatis ke proyek (story-runtime.js + kit)
```

Aturan wajib isi & visual skill:
1. **100% Bahasa Inggris** untuk nama file, identifier kode, enum skema, label/badge aset visual, dokumentasi `SKILL.md`/`references/*.md`, dan copy `story.example.json` (kecuali ID tes internal yang menjaga kompatibilitas E2E).
2. **Portrait 9:16 (`1080x1920`) sebagai kanvas bawaan** pada setiap `story.example.json` & `story.html` (16:9 `1920x1080` tetap didukung sebagai opsi deklaratif).
3. **Kamera aktif & craft tinggi (anti kaku/murahan):** setiap contoh skill wajib mengaktifkan `StoryCamera` (`cameraStyle` + `seed` atau `camera.initial` + `camera.moves[]`) dan menghindari layout datar murahan (gunakan layer kedalaman, pencahayaan/gradien terarah, serta komposisi safe-zone TikTok `X:49..960, Y:60..1440`).
