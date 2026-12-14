# Laporan Status Paritas Blender — Indeks Domain & Aturan Kerja

Tanggal: 2026-12-11 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`

Dokumen induk (per section, di root repo): `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md`
(Bagian I: geometri rumit; Bagian II: audit Section 2–8) dan 8 dokumen per-section
(grease pencil, rigging, animation, shading, physics, rendering, compositing, workflow)
yang ditambahkan pada commit `58ba6dc`.

Status per domain dipisah per file agar audit mudah — file ini hanya indeks,
antrean lintas domain, dan aturan kerja global.

| Domain | Laporan status | Dokumen spesifikasi | Isi ringkas |
|---|---|---|---|
| Geometry (Section 1) | [`LAPORAN-STATUS-PARITAS-GEOMETRY.md`](LAPORAN-STATUS-PARITAS-GEOMETRY.md) + [`AUDIT-DAN-ROADMAP-GEOMETRY-100.md`](AUDIT-DAN-ROADMAP-GEOMETRY-100.md) | `DOKUMENTASI-GEOMETRI-RUMIT-SETARA-BLENDER.md` (Bagian I) | Audit vs Blender `065ab41f`: **81.2%** rumus kernel (24 area), **~85%** §1–§9 + II.1 / **47.1%** sensus 278 GeoNodes headless (**123+16p/278**), **76.7%** kekuatan tes/oracle — **tahap lanjut** |
| Rigging (Section 3) | [`LAPORAN-STATUS-PARITAS-RIGGING.md`](LAPORAN-STATUS-PARITAS-RIGGING.md) | `DOKUMENTASI-RIGGING-SKINNING-SETARA-BLENDER.md` | **SELESAI** — K-RIG1–K-RIG24 tuntas, gate akhir dokumen lulus |
| Animation (Section 4) | [`LAPORAN-STATUS-PARITAS-ANIMATION.md`](LAPORAN-STATUS-PARITAS-ANIMATION.md) | `DOKUMENTASI-ANIMATION-MOTION-SETARA-BLENDER.md` | **SELESAI (Engine)** — K-MOT1–K-MOT14, `compile_action_sequence_to_action_and_nla`, F-Curve `modifier_fcurves` & `gp_parameter_overrides` (`dc3ff858`/`b5b6527b`) |
| Shading/UV (Section 5) | [`LAPORAN-STATUS-PARITAS-SHADING.md`](LAPORAN-STATUS-PARITAS-SHADING.md) | `DOKUMENTASI-SHADING-TEXTURING-UV-SETARA-BLENDER.md` | **SELESAI (Engine/Bake)** — K-MAT1–K-MAT20, 21 soket Principled, `Brick`/`Checker`/`Wave`/`Gabor` (`MAT-03`), sRGB+AgX, `SurfaceLobeSummary` -> `JolteonCpu`, WGSL `RigRenderer` (`cb908104`/`ccc673f4`) |
| Physics (Section 6) | [`LAPORAN-STATUS-PARITAS-PHYSICS.md`](LAPORAN-STATUS-PARITAS-PHYSICS.md) — K-SIM1–K-SIM23 selesai + passive mesh cloth collision & `volume_grids` -> `JolteonCpu` (`dc3ff858`) | `DOKUMENTASI-PHYSICS-SIMULATION-GEONODES-SETARA-BLENDER.md` | II.5 |
| Rendering (Section 7) | [`LAPORAN-STATUS-PARITAS-RENDERING.md`](LAPORAN-STATUS-PARITAS-RENDERING.md) | `DOKUMENTASI-RENDERING-CYCLES-EEVEE-SETARA-BLENDER.md` | **SELESAI (Core)** — K-REN1–24, `GuidingField`, Fast-GI AO, emissive NEE+MIS, 24ch OpenEXR+AOV DAG, `material_override`, GPU WGSL/sRGB (`534cb7f9`/`cb908104`/`b5b6527b`/`ccc673f4`) |
| Compositing (Section 8) | [`LAPORAN-STATUS-PARITAS-COMPOSITING.md`](LAPORAN-STATUS-PARITAS-COMPOSITING.md) — K-CMP1 SELESAI (1.1 CPU DAG + 1.2a struktur + 1.2b File Output + 1.3 GPU compute + 1.4 wiring Fase A), K-CMP2 SELESAI (2.1 konteks pass + input dasar, 2.2 node berkas/info; deviasi StringToImage/MovieClip/Mask-node terdokumentasi), K-CMP3 SELESAI (3.1 fondasi filter + 3.2 Glare + 3.3 depth/motion + 3.4 AA/denoise/inpaint/kuwahara; deviasi GPU + OIDN/SMAA-exact terdokumentasi), K-CMP4 SELESAI (4.1 grade inti + 4.2 kurva warna + 4.3 alpha/OCIO pin-exact), K-CMP5 SELESAI (5.1 masker + 5.2 keying suite + 5.3 Cryptomatte/IDMask; deviasi encoding hash terdokumentasi), K-CMP6 SELESAI (6.1 geometri inti + 6.2 warp lanjut + 6.3 tracking; deviasi model klip/track otomatis terdokumentasi), K-CMP7 SELESAI (7.1 BlendMix + 7.2 Math/VectorMath + 7.3 range/ramp + 7.4 tekstur prosedural; deviasi Gabor/Magic terdokumentasi), K-CMP8 selesai (roto masks Bezier+feather+shapekeys), K-CMP9 selesai (unifikasi Compositor-VSE: effect strip + modifier + StripInfo), K-CMP10 SELESAI (10.1 jenis/blend + 10.2 blend eval + 10.3 per-kind + SRT; rendering teks ditunda terdokumentasi), K-CMP11 SELESAI (11.1 modifier video + 11.2 audio DSP: EQ/compressor/echo/pitch), K-CMP12 SELESAI (12.1 operasi NLE inti + 12.2 transform strip), K-CMP13 SELESAI (13.1 retiming keys/freeze/ramp + 13.2 WSOLA pitch correction), K-CMP14 SELESAI (14.1 proxy+timecode + 14.2 cache 5-tier/prefetch), K-CMP15 SELESAI (scopes), K-CMP16 SELESAI (16.1 mixdown/AV-sync + 16.2 WAV/loudness), K-CMP17 SELESAI (17.1 mastering settings + 17.2 image sequence), K-CMP18 SELESAI (kontrak LLM compositor_director + render_video params), K-CMP19 SELESAI (UI Compositor Panel + math), K-CMP20 SELESAI (UI VSE Timeline/Scopes) — **Compositing K-CMP1–K-CMP20 SELESAI** | `DOKUMENTASI-COMPOSITING-VIDEO-EDITING-SETARA-BLENDER.md` | II.7 |
| Workflow | [`LAPORAN-STATUS-PARITAS-WORKFLOW.md`](LAPORAN-STATUS-PARITAS-WORKFLOW.md) — K-WF1 SELESAI (collections), K-WF2 SELESAI (view layers + light linking), K-WF3 SELESAI (link/append subtree, relocate, make-local, packed files), K-WF4 SELESAI (library overrides hierarkis + resync), K-WF5 SELESAI (UUID catalogs, weak refs, shelf), K-WF6 SELESAI (true depsgraph DAG + CoW), K-WF7 SELESAI (previs→hero swap), K-WF8 SELESAI (markers + camera switching), K-WF9 SELESAI (anim phases + pose slide), K-WF10 SELESAI (lip-sync generator + bake lock), K-WF11 SELESAI (lookdev rig + AOV gate), K-WF12 SELESAI (crash-safe sequence job), K-WF13 SELESAI (burn-in stamp metadata), K-WF14 SELESAI (sequence→compositor→VSE→master), K-WF15 SELESAI (headless CLI plan + binary -b), K-WF16 SELESAI (OTIO/glTF interchange + round-trip), K-WF17 SELESAI (persistence/migrator/autosave/undo), K-WF18 SELESAI (outliner 7-mode model), K-WF19 SELESAI (production orchestrator 9-tahap + gates), K-WF20 SELESAI (UI Outliner/Previs/Queue) — **Workflow K-WF1–K-WF20 SELESAI** | `DOKUMENTASI-WORKFLOW-SCENE-ASSEMBLY-PIPELINE-SETARA-BLENDER.md` | II.7 lanjutan |

Konvensi penamaan laporan domain: `LAPORAN-STATUS-PARITAS-<DOMAIN>.md`
(domain kapital, mis. `GEOMETRY`, `RIGGING`, `ANIMATION`). Grease Pencil
(Section 2) kini memiliki laporan sendiri:
`LAPORAN-STATUS-PARITAS-GREASE-PENCIL.md` (kampanye K-GP dimulai
2026-12-13; sebelumnya dicatat menumpang di laporan GEOMETRY).

## Antrean lanjut (lintas domain)

1. **Bagian II.3–II.7 + Workflow** — dikerjakan per dokumen section secara
   berurutan (II.1, II.2 selesai; detail antrean per domain di laporan
   domain masing-masing, khusus rigging di `LAPORAN-STATUS-PARITAS-RIGGING.md`).
2. **Gate akhir kampanye:** `cargo check --workspace --tests` (exit 0) + seluruh suite `--lib` crate (`geometry` 458+1 ignored, `rigging` 100, `motion` 112, `material` 25, `render-cpu` 46, `render-gpu` 64, `scene-core` 220) + `core/audio` Python test (6) lulus pada tree bersih pasca-Batch C (`dc3ff858`).

## Aturan cara pengerjaan (berlaku untuk lanjutan)

1. **Satu area = satu commit terverifikasi.** Ambil rumus perilaku dari file sumber Blender
   pada pin yang sama (raw fetch), implementasikan idiomatis di Rust di owner crate-nya
   (fix-at-the-owner); jangan port substrat Blender (BMesh/PBVH/GMP) dan jangan buat
   solver/engine paralel di luar owner.
2. **Oracle test diskriminatif wajib.** Fixture yang membuktikan hasil berbeda dari
   implementasi lama (bukan hanya "tidak error"): nilai analitis, simetri,
   identitas rigid, atau tanda biaya kernel. Tanpa oracle, status tetap "parsial".
3. **Pertahankan API & skema.** Signature publik tidak berubah kecuali tambahan baru;
   field serde baru wajib `#[serde(default)]` agar JSON lama tetap ter-deserialisasi;
   error validasi memakai prefiks `[CHECK]`.
4. **Jangan lemahkan test/baseline** untuk membuat gate hijau; perbaiki di owner-nya.
   Test lama yang mengunci perilaku hasil-alignment diubah maksudnya secara eksplisit.
5. **Rangkaian verifikasi per area:** test fokus (`cargo test -p <crate> --lib -- <filter>`)
   → test crate penuh → `cargo check --workspace --tests` bila menyentuh API lintas crate.
   `test:fast` hanya 1× di akhir rangkaian pada tree beku. Dilarang `--release` untuk dev/E2E,
   dilarang dua perintah Cargo bersamaan, jangan edit `Cargo.toml` tanpa alasan spesifik.
6. **Edit file besar** memakai script bedah per-rentang (PowerShell di `%TEMP%\opencode\`)
   atau edit terarah; hati-hati: (a) jangan jalankan `rustfmt` pada module root
   (`ops.rs`) — memformat 14 submodule sekaligus; (b) output `Write-Output` di dalam
   fungsi PowerShell ikut tertangkap ke array hasil dan merusak file — hindari.
7. **Dokumentasikan deviasi** di doc-comment kode pada commit yang sama (bukan diam-diam).
8. **Laporan status per domain** diperbarui pada commit area yang sama (file
   `LAPORAN-STATUS-PARITAS-<DOMAIN>.md` milik domain tersebut), bukan ditumpuk
   di file indeks ini.

## Aturan push

1. Push **hanya** bila verifikasi area lulus penuh; commit per area dengan pesan
   `feat(<scope>): ... (kernel K#)` (1–2 topik, lihat `AGENTS.md` §2).
2. Stage **file spesifik saja** (`git add <paths>`), jangan `git add -A` — cegah file
   asing ikut ter-commit.
3. Sebelum push selalu `git log --oneline -3` + `git status --short`: repo ini bisa
   menerima commit eksternal di tengah jalan (contoh `58ba6dc`); push normal (fast-forward)
   selama tidak divergen — jangan force-push.
4. Urutan: `git add` → `git commit` → `git push origin main` → verifikasi
   `git log --oneline -2` menampilkan commit baru di puncak.
5. Pengecualian sekali ini (atas instruksi pemilik, 2026-12-11): K2 + laporan ini
   di-push dalam satu commit.
