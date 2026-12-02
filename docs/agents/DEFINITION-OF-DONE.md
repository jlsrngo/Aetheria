# Definisi Selesai (Definition of Done)

> Rujukan terperinci dari [`AGENTS.md`](../../AGENTS.md). CI workflow aktif tersedia di [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) (pengecualian `.gitignore`: `!.github/workflows/`), namun gate lokal di bawah tetap wajib dijalankan sebelum menyatakan selesai. Sebuah tugas baru boleh disebut selesai bila **1, 2, 3, dan 4 semuanya terpenuhi**.

## 1. Gate Statis & Unit — Wajib, Semua Harus Lulus

```bash
npm run typecheck             # tsc -b apps/tsconfig.json (strict)
npm run build                 # tsc --noEmit + vite build
(cd apps && npx vitest run)   # suite frontend (40 file / 149 tes termasuk lint skill & paritas AM_API di apps/src/lib/motionHarnessSpec.test.ts)
npm run skills:pull           # (opsional sebelum skills:test agar .aetheria/skills/mg-* tidak kosong & guard aktif)
npm run skills:test           # verifikasi paket skill motion mg-* ketika skill eksternal ditarik
```

`npm run verify` **bukan** bukti yang cukup: ia tidak menjalankan Vitest, dan `test:smoke` di dalamnya butuh engine yang sedang hidup.

## 2. Gate Bersyarat

| Bila perubahan menyentuh | Wajib | Jika tidak bisa dijalankan |
|---|---|---|
| `core/` atau `src-tauri/` | Jalankan `cargo check --workspace --tests` dulu, lalu `cargo test --workspace` *(untuk tugas multi-topik: per topik cukup `cargo test -p <crate>` + `npm run build:engine` + E2E topik tanpa compile crate tak tersentuh seperti `src-tauri`, lalu jalankan `cargo test --workspace` / `npm run test:fast` penuh 1× di topik terakhir)* | Tulis "Rust tidak terverifikasi: <alasan>". Dilarang menyatakan selesai untuk Rust yang tidak pernah dikompilasi. |
| dependensi (`package.json`, `Cargo.toml`) | lockfile (`package-lock.json` / `Cargo.lock`) ikut berubah; lisensi dependensi kompatibel dengan GPL-3.0-or-later | — |

Catatan lingkungan: target resmi adalah Windows. Di Linux, `cargo test` gagal bila paket dev GTK3 dan WebKitGTK tidak terpasang (dibutuhkan `wry`/`tao`).

## 3. Testing E2E — Wajib untuk SETIAP Tugas

**E2E** berarti menjalankan alur yang dipakai pengguna melewati lapisan nyata (UI → engine HTTP → hasil), **tanpa mock pada lapisan yang kamu ubah**. Typecheck, build, dan Vitest tidak menggantikan E2E.

| Area yang diubah | E2E yang wajib | Alat |
|---|---|---|
| `core/` (session, provider, knowledge, studio/render) | Skenario API terhadap engine yang hidup | Pola `scripts/test-knowledge-e2e.ts` / `scripts/test-universal-motion-e2e.mjs`; `npm run test:knowledge` / `npm run test:smoke` bila relevan |
| `apps/src/` | Skenario browser terhadap `npm run dev:web` + engine hidup | Playwright (`@playwright/test` sudah terpasang) |
| `src-tauri/` / shell desktop | Jalankan aplikasi (`npm run tauri:dev`) dan lakukan skenario nyata | Manual di Windows |
| Lintas lapisan | Semua level yang tersentuh | — |
| Tidak mengubah perilaku runtime (dokumen, komentar) | Tulis `E2E: tidak berlaku — <alasan>` | — |

### Ceklis E2E

* **Sebelum coding:**
  - [ ] Tulis skenario E2E 1–3 langkah (aksi pengguna → hasil yang terlihat/terukur) di rencana `langkah -> verifikasi`.
  - [ ] Siapkan data uji di direktori sementara (`os.tmpdir()`), bukan folder `workspace/` bawaan dan bukan data pengguna.
* **Menjalankan:**
  - [ ] Engine hidup dan sehat: `GET /api/health` mengembalikan `healthy: true`.
  - [ ] Engine/Vite dijalankan **ulang setelah** kodemu berubah (melalui build dev incremental `npm run build:engine`); skenario berjalan pada build yang berisi perubahanmu, bukan proses lama.
  - [ ] Jalur sukses lulus.
  - [ ] Minimal satu jalur gagal berperilaku semestinya (input tidak valid, engine mati, atau error provider): pesan error jelas, tidak crash, jendela tidak reload.
  - [ ] Bug fix: skenario **gagal** di kode lama, **lulus** di kode baru.
  - [ ] Tidak ada error baru di console browser maupun log engine selama skenario.
* **Setelah:**
  - [ ] Skenario disimpan sebagai tes yang bisa diulang (skrip di `scripts/` untuk API, spec Playwright untuk UI), bukan hanya klik manual.
  - [ ] Tes itu dijalankan dua kali berturut-turut dari keadaan bersih dan lulus keduanya (mencegah tes flaky).
  - [ ] Data uji dibersihkan (direktori sementara, session).
  - [ ] Laporan memuat perintah, hasil, dan commit yang diuji.

### Catatan Engine & Lingkungan

* Autentikasi memakai Basic auth; kredensial ada di `~/.aetheria/dev-server-password` (format `user:password`).
* **Port dev di repo:** `scripts/dev-app.cjs` memakai `:4096`, sedangkan proxy Vite, default `test:smoke`, dan `scripts/test-knowledge-e2e.ts` memakai `:4196` (mengikuti port `AETHERIA_HEALTH` bila diset). Set `AETHERIA_HEALTH` dan `AETHERIA_API` bila engine tidak di `:4196`.
* `test:knowledge` dan `test:smoke` memanggil model sungguhan (`AETHERIA_TEST_PROVIDER`, `AETHERIA_TEST_MODEL`). Tanpa kredensial provider, statusnya **Terblokir**, bukan lulus.
* **Suite Playwright (`playwright.config.ts` & `e2e/`):** konfigurasi Playwright, helper live stack (`e2e/live-stack.mjs`), spec `e2e/*.spec.ts`, dan Chromium sudah terpasang. Jalankan tes UI dengan `npx playwright test e2e/<spec>.spec.ts`.
* E2E butuh engine nyata, yang target resminya Windows. Agent yang tidak bisa menghidupkan engine **tidak boleh** menulis "Selesai"; pakai "Selesai sebagian" atau "Terblokir".

## 4. Kebersihan Diff

- [ ] Setiap baris diff terlacak ke permintaan.
- [ ] Tidak ada `any`, `@ts-ignore`, atau `@ts-expect-error` baru.
- [ ] Tidak ada tes yang di-skip, dihapus, atau dilonggarkan demi lulus.
- [ ] Tidak menambah `--release` pada skrip dev/E2E.
- [ ] Tidak ada secret, `.env`, kredensial, `dist/`, atau `target/` yang ikut ter-commit.
- [ ] Tidak menjalankan `cargo fmt --all`: ±167 file belum sesuai rustfmt, sehingga hasilnya diff raksasa. Ikuti gaya file di sekitar.
- [ ] Gate gagal karena kode lama? Buktikan dengan menjalankannya pada commit sebelum perubahanmu, laporkan, dan jangan memperbaikinya diam-diam di luar scope.
- [ ] Perubahan UI sudah dilihat langsung di setiap tema yang didefinisikan `apps/src/index.css`, termasuk state kosong/error. Bila UI tidak bisa dibuka, tulis "UI tidak dilihat langsung".
