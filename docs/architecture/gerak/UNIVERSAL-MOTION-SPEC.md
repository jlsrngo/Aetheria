# Universal Motion Contract (`aetheria.universal-motion/v1`)

Dokumen ini mendefinisikan kontrak authoring resmi **Universal Motion JSON** di `core/aetheria-motion`, memisahkan **instruksi semantik** yang dihasilkan LLM dari implementasi evaluator domain dan backend rendering.

## 1. Struktur Dokumen Top-Level

- `schema`: Wajib `"aetheria.universal-motion/v1"` (`CURRENT_SCHEMA_VERSION = 1`).
- `schemaVersion`: Wajib `1` (dokumen `version: 0` / format legacy `RigFilmSpec` dimigrasi lewat `migrate_universal_motion_json`).
- `duration`: Durasi total dalam detik, finite `(0.0 ..= 3600.0]`.
- `fps`: Integer `[1 ..= 120]` (sampling waktu kontinu; hasil deterministik lintas FPS).
- `actors`: Entitas karakter dengan `domain: "rig"`, `preset`, `transform`, dan `metadata`.
- `objects`: Entitas prop 3D atau layer 2D (`domain`: `object` | `html2d` | `svg` | `text` | `shape` | `effects`), `anchors` semantik (`center`, `top`, `bottom`, `handle`, atau custom), `attach`, dan `effects`.
- `cameras`: Entitas kamera (`mode`, `target`, `transform`, `fov` di `[5 ..= 140]`).
- `customChannels`: Deklarasi kanal tulang kustom (`{ id, bone, axis, min, max, default, wrap }`) tanpa perlu mengubah struct Rust.
- `timeline`: Daftar aksi berjangka `[t0, t1]` (`0 <= t0 < t1 <= duration`), dengan `id` unik, `targetId`, `domain`, `action`, `ease`, `weight`, dan opsional `pathPoints` / `effects`.
- `channels`: Track keyframe per `(targetId, channel)` (`weight` di `[0..1]`, `blendMode`: `"override"` | `"additive"`, `keys` tak kosong).

## 2. Batasan & Validasi Ketat (`[PERIKSA]`)

1. **Nilai Numerik:** Semua koordinat, skala `(0..=100]`, kuaternion (`norm^2 in [1e-6 .. 1e4]`), offset, dan keyframe wajib finite (anti `NaN`/`Infinity`).
2. **Waktu & Durasi:** Item timeline, rentang attachment, dan rentang efek wajib memenuhi `0 <= t0 < t1 <= duration` (menolak waktu negatif maupun durasi nol).
3. **Referensi & Siklus:** `cameras[].target`, `attach.parentId`, `timeline[].targetId`, `action.target.id`, dan `channels[].targetId` wajib eksis; graf attachment diverifikasi bebas siklus pada tahap validasi.
4. **Channel Registry:** Nama kanal, rentang `[min..max]`, kecocokan domain, serta dependensi asiklik (`depends_on`) divalidasi terhadap `ChannelRegistry`.
5. **Easing Didukung:** `linear`, seluruh 9 keluarga Robert Penner (`in_` / `out_` / `in_out_` + `quad`, `cubic`, `quart`, `quint`, `sine`, `circ`, `back`, `bounce`, `elastic`), preset anime (`anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, `snappy_in_out`, `step`), atau Cubic Bézier eksplisit `[x1, y1, x2, y2]`.

## 3. Contoh Dokumen

- Dasar (single object + camera): [basic_object.json](../../../core/aetheria-motion/examples/basic_object.json)
- Lintas domain lengkap (Rig walk + custom bone channel + Grab/Release object + Camera track + Text/SVG/HTML2D/Shape/Effects): [complex_multidomain.json](../../../core/aetheria-motion/examples/complex_multidomain.json)
