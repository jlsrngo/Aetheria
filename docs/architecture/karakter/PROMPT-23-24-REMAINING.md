# Sisa Pekerjaan Prompt 23 & Prompt 24 (Tracker Belum Selesai)

- **Tanggal:** 2026-12-03
- **Acuan HEAD implementasi:** `a05c5e9` (Prompt 23 M0–M3 di `a53e583`..`7ab71d7`; Prompt 24 M0–M3 offline di `a53e583` & `a05c5e9`)
- **Dokumen gerbang terkait:**
  - Prompt 23: [`MAKSUD-GERBANG.md`](../gerak/qa/MAKSUD-GERBANG.md) · [`MAKSUD-SUITE.md`](../gerak/qa/MAKSUD-SUITE.md)
  - Prompt 24: [`TEMPLATE-GERBANG.md`](TEMPLATE-GERBANG.md)

> **Ringkasan singkat:** Seluruh pekerjaan **kode mesin offline** dari Prompt 23 dan Prompt 24 sudah terimplementasi, teruji pada fixture sintetis/suite offline, dan ter-push. Item yang tersisa di dokumen ini adalah pekerjaan yang membutuhkan **aset gambar referensi dari owner**, **input/keputusan `STOP-0` dari owner**, **penilaian lembar buta oleh owner**, **izin panggilan LLM berbayar (`GO M4`)**, atau **persetujuan perbaikan bug/primitif di luar scope awal**.

---

## 1. Sisa Prompt 23 — Mesin Menanggung Beban (`MAKSUD-GERBANG`)

Status selesai: M0 baseline & evaluator, M1 (`H4` tapak kaki stateless, `H5` warmup pegas VRM, `H6` blend target semantik), M2 (`H2`/`H7` resep data-driven + `beat.intent` + `joy_dance`), M3 (`H8` pembaca toleran + RFC 6902 patch, `H9` 45 mutan 9 kelas, `H10` `digest` + `describe {topic}` + `RIG_API.md` + `bench-k7-channels.mjs` tanpa `slice`).

| # | Item Belum Selesai | Gerbang | Status & Penyebab | Tindakan yang Dibutuhkan |
|---|---|---|---|---|
| 1 | **≥ 10 brief `held-out` ditulis dengan kalimat owner sendiri** | `H3` (`STOP-0`) | 20 berkas `held-001..020.json` saat ini ditulis agen dan sengaja **belum dibuka** agar tidak terbakar sebelum review owner | Owner menulis/mengedit ≥ 10 brief di [`docs/architecture/gerak/qa/maksud_suite/`](../gerak/qa/maksud_suite/), lalu bekukan SHA-256 baru dan buka 1× di evaluasi akhir |
| 2 | **Kelengkapan `dev-*.handwritten.json` (16 brief tersisa)** | `H3` / M3 | Baru 4 sanity check tulisan tangan (`dev-001`, `006`, `008`, `009`) dari 20 brief dev | Opsional: lengkapi `dev-002..020.handwritten.json` bila ingin 20/20 sanity check penuh |
| 3 | **Lembar penilaian buta owner (≥ 20 sampel acak)** | §3 / `STOP-3` | Belum dibuat & dinilai owner ("sesuai yang saya minta? ya/tidak") | Bangkitkan lembar buta + berkas kunci terpisah dari 20 sampel acak, lalu serahkan ke owner untuk penilaian |
| 4 | **M4 Live LLM `pass@2` + interval Wilson 95%** | `H11` (M4) | **Belum dijalankan** (dilarang memanggil LLM berbayar tanpa izin tertulis) | Jalankan hanya setelah perintah tertulis `GO M4 <anggaran maks token>` + pilihan owner soal `N=40` vs perluasan `N` |

---

## 2. Sisa Prompt 24 — Karakter dari Lembar Referensi (`TEMPLATE-GERBANG`)

Status selesai: M0 audit primitif & bukti cacat compare lama, M1 (`sheet_ingest.rs`, `sheet_palette.rs`, `assets/palette_slot_rules.json`, `view_compare.rs`, wiring `rig_studio` aksi tunggal `sheet_ingest` + opt-in multi-view `compare_silhouette`, E2E `2×` + jalur gagal), serta harness generik M2/M3 (`build_blind_comparison_sheet`, `mesh_deform_qa.rs` untuk `T8`, uji integrasi sintetis GPU 5-yaw + 8 ekspresi + 5 pose + turntable 360° `2×` di `p24_character_pipeline.rs`).

| # | Item Belum Selesai | Milestone / Gerbang | Status & Penyebab | Tindakan yang Dibutuhkan |
|---|---|---|---|---|
| 1 | **Peletakan lembar karakter nyata & keputusan `STOP-0`** | M0 (`STOP-0`) | **Terblokir** — direktori/berkas `scratch/refs/<id>-sheet.png` belum tersedia di mesin | Owner meletakkan lembar di `scratch/refs/<id>-sheet.png` (gitignored) & konfirmasi 6 poin `STOP-0` (target stilisasi, tampak otoritatif + arah hadap samping, peta 8 ekspresi → 39 nama `face_atlas`, ambang akhir `T6`, lisensi lembar, izin primitif baru) |
| 2 | **Pengukuran lembar nyata & `<id>-GERBANG.md`** | M0 (`T2`, `T6`) | **Terblokir** — menunggu lembar nyata | Jalankan ulang pengukuran tinggi 5 tampak, garis tanah, palet OKLab, plafon konsistensi `IoU(depan, cermin(belakang))`, dan baseline basis anime default 5 yaw (`GPU_HEADLESS_OK` tersedia), lalu daftarkan ke `docs/architecture/karakter/<id>-GERBANG.md` |
| 3 | **Blueprint karakter nyata + loop ukur 5 yaw (`≤ 12` iterasi)** | M2 (`T4`, `T5`, `T6`, `T9`) | **Terblokir** — menunggu lembar nyata + `STOP-0` | Susun `characters/<id>/blueprint.json` sebagai data, jalankan loop `blueprint_build` → render 5 yaw → multi-view `compare_silhouette`, log tiap iterasi hingga lulus `T6`, lalu hasilkan lembar buta 5 tampak + berkas kunci terpisah |
| 4 | **Ekspresi, prop keranjang+gandum, 5 pose aksi nyata, & film E2E 360°** | M3 (`T8`, `T9`) | **Terblokir** — menunggu blueprint M2 nyata | Terapkan peta 8 ekspresi (`face_atlas`) + strip 8 render vs panel; pasang prop keranjang+gandum (`attachTo`/`attach_bone`); uji 5 pose aksi lewat `mesh_deform_qa` (`stretch ≤ 2.0×`, `0` NaN, `inverted ≤ 0.5%`, drift `±1 mm`, `qa` tidak fail); render film pendek 360° + 2 pose `2×` deterministik + lembar buta lengkap + daftar celah jujur |
| 5 | **M4 Live LLM menulis blueprint `≤ 2` putaran** | M4 (`T11`) | **Belum dijalankan** (berbayar) | Jalankan hanya setelah perintah tertulis `GO M4 <anggaran maks token>` |

---

## 3. Temuan Teknis & Opsi Primitif (Menunggu Keputusan Owner)

Ditemukan saat audit M0 dan pengujian `mesh_deform_qa.rs` (`T8`) — **tidak diubah diam-diam** sesuai aturan `AGENTS.md §1.2` & Prompt 24 §2:

1. **Bug pre-existing pada [`core/aetheria-rig/src/sculpt25d.rs:157-164`](../../../core/aetheria-rig/src/sculpt25d.rs#L157-L164) (`rest_chain_world_points`):**
   - Pada rantai kustom multi-segmen (`i >= 1`), loop menambahkan **baik** `b.local_offset` maupun `b.tip_offset`, padahal `local_offset` untuk `s >= 1` sudah bernilai `dir_n * seg_len`. Akibatnya mesh `tube_lathe` menjadi ~2× lebih panjang dari tulang rantai aslinya dan cincin ujung meregang hingga `48.9×` saat spring aktif.
   - *Rekomendasi:* perbaiki dalam PR/commit terpisah dengan verifikasi regresi `m5_creative_blueprint` + `mesh_deform_qa`.
2. **Celah ekspresivitas blueprint yang terukur di M0 ([`TEMPLATE-GERBANG.md` §1B](TEMPLATE-GERBANG.md#L16-L30)):**
   - `tube_lathe` hanya menerima `customChains` dan menolak tulang standar `humanoid22` (mis. `ThighL`/`ShinL`). Celana balon per kaki harus memakai `revolve`/`extrude` atau `customChains` terpasang ke tulang kaki.
   - `BlueprintPartSpec` ([`character_blueprint.rs:69-93`](../../../core/aetheria-rig/src/character_blueprint.rs#L69-L93)) belum memiliki field `offset`/`rotDeg` pada `attachBone` (offset di JSON diabaikan diam-diam). Penempatan prop berjarak (mis. keranjang pinggul) saat ini harus memakai `PropSpec.attachTo` atau `customChains`, kecuali owner menyetujui `GO Primitif` untuk menambah field offset generik pada `BlueprintPartSpec`.

---

## 4. Cara Melanjutkan

- **Lanjut Prompt 24 M2–M3 karakter nyata:** letakkan gambar di `scratch/refs/<id>-sheet.png` lalu kirim keputusan `STOP-0` + perintah `GO M2` / `GO M3`.
- **Perbaiki bug `sculpt25d.rs` atau tambah primitif `offset`:** kirim perintah `GO Fix sculpt25d` atau `GO Primitif`.
- **Lanjut Prompt 23 held-out / lembar buta:** kirim ≥ 10 brief held-out buatan owner atau minta pembuatan lembar buta 20 sampel.
- **Jalankan uji live LLM (M4):** kirim perintah eksplisit `GO M4 <anggaran maks token>` untuk Prompt 23 dan/atau Prompt 24.
