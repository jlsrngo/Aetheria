# Suite Konsep (`KONSEP-SUITE`) — Prompt 25 M0

Daftar **20 brief `dev`** + **20 slot `held-out`** (minimal **10** diisi kalimat owner sendiri saat `STOP-0` sebelum SHA-256 dibekukan final) melintasi **8 kategori**:

1. `jalan` (`dev-001`..`dev-003`) — termasuk kontra substr `"jalan raya"`
2. `lompat_fisika` (`dev-004`..`dev-006`) — termasuk kontra substr `"island"`
3. `dua_aktor` (`dev-007`..`dev-008`)
4. `dialog` (`dev-009`..`dev-010`) — termasuk kontra substr `"panik"`
5. `pakaian_rambut` (`dev-011`..`dev-012`)
6. `kamera` (`dev-013`..`dev-014`) — termasuk kontra substr `"panci"`
7. `grafik_gerak` (`dev-015`..`dev-016`)
8. `luar_katalog` (`dev-017`..`dev-020`) — naga terbang, menari balet, memotong sayuran, berenang (wajib jujur `unsupported` / resep eksplisit, tidak pernah diam-diam jadi `idle`/`walk`)

- Berkas: [`konsep_suite/dev.json`](konsep_suite/dev.json) · [`konsep_suite/held_out.json`](konsep_suite/held_out.json)
- `SHA-256_HELD_OUT_FROZEN`: `ece98512a42b81f2006242bf04e097c258b899b23fa5e387c3a2e24574040a1d`
- **Aturan anti-kebocoran:** `held_out.json` dibekukan sebelum M1 dan hanya dibuka **1×** di M5.
