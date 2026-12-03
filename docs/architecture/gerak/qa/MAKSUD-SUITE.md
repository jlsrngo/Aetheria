# Suite Pernyataan Maksud (`MAKSUD-SUITE`) — Prompt 23 M0

Daftar **20 brief `dev`** + **20 slot `held-out`** (minimal **10** diisi kalimat owner sendiri saat `STOP-0` sebelum hash SHA-256 dibekukan) melintasi **8+ kategori gerak**.

> **Status Pra-Registrasi:** Ditetapkan di M0 sebelum menulis resep M2. Evaluator ([`core/aetheria-rig/examples/maksud_eval.rs`](../../../../core/aetheria-rig/examples/maksud_eval.rs)) membaca deret pose akhir lewat `WorldSkeleton::solve`, independen dari kompilasi resep.

## 1. Kategori & Distribusi `dev` (20 Brief)

| Kategori | ID | Ringkasan Brief | Pernyataan Wajib (Minimal 2) | Kontra-Contoh (`*.counter.json`) |
|---|---|---|---|---|
| 1. Gestur lengan | `dev-001` | Melambai tangan kanan ramah ~2 detik ke kamera lalu turun | `wristAbove(right, shoulder, 0.05, 0.9s)`, `oscillates(HandR, x, 1.2..3.0Hz, >=0.04m)`, `returnsToRest(<=8deg)` | Berdiri diam (`idle`) sepanjang 3s |
| 1. Gestur lengan | `dev-002` | Melambai besar tangan kiri selama 2.5 detik | `wristAbove(left, head, 0.0, 1.2s)`, `oscillates(HandL, x, 1.2..3.0Hz, >=0.06m)` | Melambai tangan kanan (`HandR`), bukan kiri |
| 1. Gestur lengan | `dev-003` | Mengangkat kedua tangan tinggi bersorak 1.5 detik lalu turun | `wristAbove(left, head, 0.05, 0.8s)`, `wristAbove(right, head, 0.05, 0.8s)`, `returnsToRest(<=10deg)` | Mengangkat hanya satu tangan |
| 2. Anggukan / geleng kepala | `dev-004` | Mengangguk setuju 2 kali pelan | `oscillates(Head, y, 0.8..2.5Hz, >=0.015m)`, `feetPlanted(<=3mm)`, `returnsToRest(<=6deg)` | Menggeleng (`yaw` sumbu X) bukan mengangguk |
| 2. Anggukan / geleng kepala | `dev-005` | Menggelengkan kepala tidak setuju ~1.5 detik | `oscillates(Head, x, 1.0..3.5Hz, >=0.02m)`, `feetPlanted(<=3mm)`, `returnsToRest(<=6deg)` | Kepala diam tak bergerak |
| 3. Tatap target | `dev-006` | Menoleh menatap kotak di samping kanan selama 1.5 detik | `faces(box, <=15deg)`, `activeWindow(1.0..2.7s)`, `returnsToRest(<=10deg)` | Menatap lurus depan (sudut ke kotak > 30°) |
| 3. Tatap target | `dev-007` | Menoleh menatap karakter kedua selama percakapan 2 detik | `faces(partner, <=18deg)`, `feetPlanted(<=3mm)` | Berpaling ke arah berlawanan |
| 4. Jangkau prop | `dev-008` | Menjangkau kotak dengan tangan kanan lalu menarik tangan kembali | `reaches(box, right, <=0.12m)`, `returnsToRest(<=10deg)` | Menjangkau memakai tangan kiri |
| 4. Jangkau prop | `dev-009` | Meraih kotak dengan kedua tangan terpisah selebar prop | `reaches(box, left, <=0.22m)`, `reaches(box, right, <=0.22m)` *(kedua tangan tidak di titik identik)* | Mengirim kedua tangan ke titik identik (`dist < 0.03m`) atau diam |
| 4. Jangkau prop | `dev-010` | Menatap kotak dulu lalu menjangkaunya pelan | `faces(box, <=18deg)`, `reaches(box, right, <=0.12m)` | Jangkauan meleset > 0.35m |
| 5. Belok / putar | `dev-011` | Berputar di tempat 180° menghadap belakang dalam 1.5 detik | `yawChange(170..190deg)`, `feetPlanted(<=3mm)` | Berputar hanya 45° atau kaki terseret > 10mm |
| 5. Belok / putar | `dev-012` | Berjalan maju 1.5 detik lalu belok kanan 90° | `travels(>=0.8m)`, `yawChange(80..100deg)` | Diam di tempat tanpa translasi akar |
| 5. Belok / putar | `dev-013` | Berputar 360° penuh mulus tanpa kecepatan berlebih | `yawChange(345..375deg)`, `peakAngVel(<=12.56 rad/s)` | Lompatan sudut > 720°/s atau hanya 180° |
| 6. Lompat & jongkok | `dev-014` | Melompat ceria ke atas sekali dan mendarat tenang | `oscillates(Pelvis, y, 0.4..2.0Hz, >=0.12m)`, `returnsToRest(<=10deg)` | Tetap menempel di tanah (`dy < 0.03m`) |
| 6. Lompat & jongkok | `dev-015` | Merunduk rendah bersiap ~1 detik lalu berdiri lagi | `oscillates(Pelvis, y, 0.3..1.5Hz, >=0.10m)`, `feetPlanted(<=3mm)`, `returnsToRest(<=8deg)` | Berdiri tegak tanpa penurunan pelvis |
| 7. Emosi seluruh badan | `dev-016` | Melompat kecil penuh semangat sambil melambaikan tangan | `oscillates(Pelvis, y, 1.0..3.5Hz, >=0.025m)`, `wristAbove(left, shoulder, 0.0, 0.6s)` | Berdiri kaku (`idle`) |
| 7. Emosi seluruh badan | `dev-017` | Mengangkat bahu ragu-ragu sambil menunduk pelan | `activeWindow(0.4..2.2s)`, `returnsToRest(<=8deg)`, `feetPlanted(<=3mm)` | Gerakan ekstrem di luar batas waktu |
| 7. Emosi seluruh badan | `dev-018` | Menarik badan terkejut ke belakang dengan kedua tangan terangkat | `wristAbove(right, chest, 0.0, 0.4s)`, `wristAbove(left, chest, 0.0, 0.4s)`, `peakAngVel(<=12.56 rad/s)` | Tangan tetap di bawah pinggul |
| 8. Urutan 2 gerak | `dev-019` | Menoleh ke kotak terlebih dahulu, baru meraih dengan tangan kanan | `order(faces(box), reaches(box, right))`, `reaches(box, right, <=0.12m)` | Meraih sebelum menoleh (`reaches` lebih dulu) |
| 8. Urutan 2 gerak | `dev-020` | Berjalan maju ~1.5 detik lalu melambaikan tangan kanan ~2 detik | `order(travels(0.6m), wristAbove(right, head))`, `travels(>=0.6m)`, `wristAbove(right, head, 0.0, 0.8s)` | Melambai di tempat sebelum berjalan |

## 2. Set `held-out` (20 Slot — Menunggu Owner di `STOP-0`)

> **Protokol anti-kebocoran:** Set `held-out` belum dibekukan sebelum owner menuliskan **minimal 10 brief dengan kalimatnya sendiri** pada `STOP-0`. Setelah final, SHA-256 gabungan berkas `held-out-*.json` dicatat di bagian ini dan set `held-out` hanya dibuka **sekali** pada `STOP-3`.

- `held-001`..`held-010`: *(Disiapkan slot kosong `DIISI_OWNER_DI_STOP_0` dalam `maksud_suite/held-001..010.json` agar bebas dari kalimat agen)*
- `held-011`..`held-020`: Draft netral lintas 8 kategori untuk ditinjau/diganti owner pada `STOP-0`.
- `SHA-256_HELD_OUT`: `BELUM_DIBEKUKAN_MENUNGGU_STOP_0`
