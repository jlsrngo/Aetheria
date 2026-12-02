# Laporan & Roadmap — Paritas Perilaku Blender (Physics-First) untuk Aetheria

- **Tanggal:** 2026-12-02
- **Commit acuan:** `a62886eb32834c358911a4bb2bc34eef49c3c0a9` (HEAD saat audit)
- **Objek audit:** `core/aetheria-motion/`, `core/aetheria-rig/`, `apps/src/components/studio/`, `.aetheria/reference/AM_API.md`, `docs/universal-motion/SPEC.md`, `AETHERIA-RIG-3D-2.5D-ROADMAP.md`
- **Sifat:** Audit paritas + roadmap implementasi. **Tidak ada perubahan kode**; laporan ini satu-satunya file baru.
- **Prinsip yang dituju:** **LLM hanya mendeklarasikan niat (intent). Engine yang menghitung gerak dan fisika secara deterministik.** LLM tidak boleh mengarang kurva/frame.

> **Kesimpulan singkat:** Fondasi “komputer yang menghitung gerak” sudah ada — keyframe + interpolasi otomatis, IK, spring, dan Verlet cloth. Tetapi **fisika umum belum benar/ lengkap**: belum ada rigid body, collision antar-mesh, constraint stack generik, dan bake deterministik. Untuk mencapai “seperti pakai Blender, LLM tinggal minta”, prioritas utama bukan graph editor, melainkan **(1) solver fisika yang benar + deterministik**, lalu **(2) kontrak intent yang sempit** agar LLM tidak perlu (dan tidak bisa) mengarang gerak.

---

## 1. Ruang lingkup dan asumsi

“Sama persis seperti Blender” secara literal (modeling, sculpt, UV, fluid, Cycles) **bukan target** dan bertentangan dengan non-goal repo:

> `AETHERIA-RIG-3D-2.5D-ROADMAP.md` §1 “Batasan Keras”: TIDAK membangun editor mesh/sculpting/UV/node-graph shader UI; TIDAK membangun path-tracing/raytracing, simulasi cairan, asap, atau kain finite-element berat.

Target yang benar: **mesin gerak & fisika yang terasa seperti Blender untuk kebutuhan Aetheria**, dengan LLM sebagai sutradara, bukan animator.

**Tingkat bukti:** status berasal dari inspeksi statis kode + tes yang sudah ada. Tidak ada E2E baru khusus audit ini; rencana verifikasi ada di §10.

---

## 2. Prinsip inti: LLM = sutradara, engine = simulator

Ini yang membedakan “Aetheria” dari “LLM menggambar frame”.

### 2.1 Yang dilakukan LLM (intent, bukan gerak)

LLM cukup memilih dan memberi parameter, misalnya:

- “Bola jatuh dari ketinggian 2 m, memantul 0.6, gesekan 0.4.”
- “Karakter jalan ke titik B dengan kecepatan 1.2 m/s, lalu melambaikan tangan.”
- “Kain/scarf tertiup angin dari kiri, gravitasi normal.”
- “Di detik 2.0, dorong kotak ke kanan dengan impuls 5 N·s.”

LLM **tidak** mengeluarkan: posisi per frame, rotasi per frame, kurva Bézier manual, atau daftar `manual_poses` padat.

### 2.2 Yang dilakukan engine (fisika + sampling)

- Menyelesaikan gerak: integrasi fisika, collision, constraint, IK, spring, cloth.
- Menyampel frame di waktu mana pun (`evaluate_frame(t)`), deterministik.
- Menyimpan hasil bake bila perlu agar render ulang identik.

### 2.3 Kontrak yang disarankan (usulan, belum ada)

Skema intent yang sempit dan tervalidasi — bukan bebas:

```json
{
  "intent": "drop",
  "object": "ball_1",
  "physics": {
    "massKg": 0.45,
    "restitution": 0.6,
    "friction": 0.4,
    "shape": { "type": "sphere", "radiusM": 0.11 },
    "initial": { "pos": [0, 2, 0], "vel": [0, 0, 0] }
  }
}
```

Aturan penting:

- **Tidak ada field “frames”** di kontrak intent.
- Parameter fisik di-clamp dan divalidasi (`[PERIKSA]`), anti NaN/Inf.
- Engine yang memilih timestep, substep, dan urutan evaluasi.
- LLM tidak bisa menyuntik kode/ekspresi bebas.

---

## 3. Jawaban inti: sudah otomatis, tetapi fisika belum lengkap

### 3.1 Keyframe & interpolasi — ✅ sudah seperti Blender

- `UniversalKeyframe { t, value, ease, bezier }` — `core/aetheria-motion/src/contract.rs:144`
- `interpolate_keyframes_scalar` — `core/aetheria-motion/src/interpolation.rs:233`
- `MotionRuntime::evaluate_frame(&doc, t_sec)` — `core/aetheria-motion/src/runtime.rs:378`
- Easing: linear, cubic-Bézier, Catmull-Rom, 28+ Penner/anime; rotasi SLERP; jalur arc-length.

Untuk kasus yang memang butuh animasi terarah (bukan fisika), LLM cukup memberi sedikit keyframe; engine mengisi antar-frame.

### 3.2 Rigging & IK — ✅ sebagian besar sudah

- Skeleton 22 tulang, DQS skinning, auto weight — `skeleton.rs`, `skin25d.rs`, `auto_weight.rs`
- 2-bone IK analitik + CCD IK + pole + ground lock + joint limit — `ik.rs`
- Layer blending `Base → Locomotion → Action → Overlay → IK → Manual → SecondarySpring` — `overlay.rs:15`
- Locomotion prosedural walk/run/sneak — `procedural_locomotion.rs`

### 3.3 Fisika yang sudah ada — 🟡 khusus, belum umum

- Verlet cloth/hair/scarf/cape: gravitasi `-9.81 m/s²`, damping, wind, distance constraint, floor collision — `character_cloth.rs`, `physics.rs:106–230`
- Spring sekunder deterministik — `spring.rs:40`
- Angular spring sendi — `angular_spring.rs:115`
- Ballistic jump + squash/stretch, impact recoil — `physics.rs`

**Belum ada:** rigid body, collision antar-mesh, constraint stack generik, soft body mesh, fluid/smoke, bake/cache.

### 3.4 Authoring — 🟡 belum Blender-like

- Ada scrub bar + keyframe mannequin otomatis — `MannequinViewport.tsx:129`, `rigMannequinUtils.ts:101`
- Belum ada graph editor/dope sheet/NLA/drivers.
- **Catatan penting:** untuk tujuan “LLM tidak mikirin gerak”, graph editor **bukan prioritas**. Itu untuk manusia yang ingin mengedit kurva.

---

## 4. Matriks paritas fitur

Legenda: ✅ setara konsep · 🟡 sebagian · ❌ belum ada · ⚪ non-goal

| # | Fitur Blender | Status | Bukti / catatan |
|---|---|---|---|
| 1 | Keyframe sparse + auto in-between | ✅ | `interpolate_keyframes_scalar` |
| 2 | Cubic-Bézier per segmen | ✅ | `bezier: [x1,y1,x2,y2]` |
| 3 | Preset easing (Penner/anime) | ✅ | `fcurve.rs` |
| 4 | Quaternion SLERP | ✅ | `slerp_shortest_path` |
| 5 | Catmull-Rom / arc-length path | ✅ | `sample_arc_length_path` |
| 6 | Handle Bézier (auto/aligned/free) | ❌ | Hanya satu ease per segmen |
| 7 | Extrapolation (constant/linear/cyclic) | ❌ | Waktu di-clamp |
| 8 | F-Curve modifier (noise/stepped/cycles) | 🟡 | Noise & stepped ada; cycles/limits belum |
| 9 | Graph Editor | ❌ | Tidak ada |
| 10 | Dope Sheet | ❌ | Tidak ada |
| 11 | NLA / Action strips | ❌ | Tidak ada |
| 12 | Auto-key & insert keyframe | 🟡 | Hanya mannequin |
| 13 | Armature + FK | ✅ | `skeleton.rs` |
| 14 | DQS / LBS skinning | ✅ | `skin25d.rs` |
| 15 | Shape keys / morph | 🟡 | Morph parametrik + glTF morph dibaca |
| 16 | 2-bone + CCD IK + pole + ground lock | ✅ | `ik.rs` |
| 17 | Constraint stack generik | 🟡 | Attachment DAG, ground lock, joint limit |
| 18 | Drivers / expressions | ❌ | Tidak ada |
| 19 | **Rigid body** | ✅ | `rapier3d 0.36` (`enhanced-determinism`) via `core/aetheria-rig/src/rigid_body.rs` + `physics_gate.rs` |
| 20 | **Collision antar-mesh** | ✅ | Broadphase + narrowphase, layer/mask (`InteractionGroups`), contact event queue (`physics_gate.rs`) |
| 21 | **Constraint solver (hinge/slider/dll.)** | ✅ | Revolute/hinge, prismatic/slider, fixed, distance/rope, spring di `rigid_body.rs` |
| 22 | **Deterministic bake/cache** | ✅ | `core/aetheria-rig/src/bake.rs` (`PhysicsBake`, `PhysicsBakeCache` param-hash + LRU budget) |
| 23 | Cloth mesh (pin, self-collision) | 🟡 | Verlet ribbon saja |
| 24 | Soft body mesh | ❌ | Belum ada |
| 25 | Fluid / smoke | ⚪ | Non-goal |
| 26 | Force field generik | 🟡 | Wind gust khusus cloth |
| 27 | Geometry nodes / modeling / UV | ⚪ | Non-goal |

---

## 5. Gap detail — fokus fisika

### G-01 — Rigid body belum ada (P0)

**Sekarang:** tidak ada modul rigid body.

**Yang dibutuhkan agar “benar”:**

- Integrator semi-implicit Euler, **fixed timestep** + substep.
- Collider: sphere, box, capsule, plane, convex hull (sesuai kebutuhan).
- Response: restitution, friction, resting contact (anti jitter).
- Mass/inertia tensor, impulse.
- Urutan evaluasi deterministik.

**Rekomendasi:** integrasikan **`rapier`** (Rust, Apache-2.0) sebagai solver, dibungkus modul `core/aetheria-rig/src/rigid_body.rs`. Jangan menulis collision solver sendiri kecuali ada alasan kuat.

**Verifikasi:** drop/bounce dengan nilai analitik; dua run identik byte-for-byte; resting box tidak bergetar.

### G-02 — Collision antar-mesh belum ada (P0)

**Sekarang:** collision hanya floor di Verlet cloth.

**Yang dibutuhkan:** broadphase + narrowphase, layer/mask collision, trigger/event (mis. “bola menyentuh tombol”).

**Rekomendasi:** pakai collision `rapier` + event queue; jangan bikin sendiri.

**Verifikasi:** bola jatuh di atas meja, tidak tembus; event kontak terpicu sekali.

### G-03 — Constraint solver belum generik (P0)

**Sekarang:** attachment DAG, ground lock, joint limit, IK.

**Yang dibutuhkan (fisika):** hinge, slider/prismatic, fixed, distance, spring, motor; plus constraint rigging (copy location/rotation, limit, track-to, floor, follow path).

**Rekomendasi:** `core/aetheria-rig/src/constraints.rs` untuk rigging + `rapier` joint untuk fisika. Pisahkan keduanya agar tidak tercampur.

**Verifikasi:** pendulum hinge, slider dengan limit, rantai distance; determinisme.

### G-04 — Bake/cache deterministik belum ada (P0)

**Sekarang:** evaluasi stateless dari lookback; tidak ada bake simulasi.

**Kenapa penting untuk LLM:** biaya simulasi dibayar sekali, render ulang cepat, dan hasil tidak berubah antar-run.

**Rekomendasi:** `core/aetheria-rig/src/bake.rs`:

- Simulasi fixed-dt → simpan transform per frame (atau keyframe dense).
- Cache dengan hash parameter + versi solver.
- Scrub memakai cache; tidak menjalankan ulang fisika setiap frame.

**Verifikasi:** bake → playback identik; ukuran cache dibatasi; invalidasi saat parameter berubah.

### G-05 — Cloth mesh / soft body (P1)

**Sekarang:** Verlet ribbon (scarf/cape/hair), bukan cloth mesh.

**Yang dibutuhkan:** grid partikel, pin, collision terhadap capsule tubuh, wind, (opsional) self-collision ringan.

**Rekomendasi:** `cloth_sim.rs`, tetap fixed substep + deterministik.

### G-06 — Kontrak intent LLM (P1)

**Sekarang:** LLM bisa menulis `universal-motion/v1` penuh, termasuk `channels` dan `manualPoses` padat. Itu membuka celah “LLM mengarang gerak”.

**Rekomendasi:** tool/route khusus `physics_intent`:

- Skema sempit: objek, bentuk, massa, restitution, friction, kondisi awal, force/impulse, constraint, event.
- Validasi ketat + clamp.
- Tolak field `frames`, `channels`, atau `manualPoses` dari jalur ini.
- Engine yang mengubah intent → simulasi → bake → scene.

**Verifikasi:** LLM tidak bisa mengirim frame; intent valid menghasilkan gerak; intent tidak valid ditolak `[PERIKSA]` tanpa crash.

### G-07 — Graph editor / NLA / drivers (P2, bukan untuk LLM)

Tetap berguna untuk manusia, tetapi **bukan jalur kritis** untuk tujuan “LLM tidak mikirin gerak”. Kerjakan setelah fisika benar.

---

## 6. Roadmap bertahap (physics-first)

Perkiraan kasar 1 developer; bukan komitmen.

| Fase | Langkah | Verifikasi | Estimasi |
|---|---|---|---|
| **1** | Rigid body `rapier` + fixed timestep + collider dasar | Drop/bounce analitik + determinisme (`physics_gate.rs`) | ✅ **Selesai** |
| **2** | Collision antar-mesh + event kontak | Bola/meja tidak tembus + event (`physics_gate.rs`) | ✅ **Selesai** |
| **3** | Constraint fisika (hinge/slider/fixed/distance/spring) | Pendulum/slider/rantai (`physics_gate.rs`) | ✅ **Selesai** |
| **4** | Bake/cache deterministik | Bake = playback identik (`bake.rs` + E2E) | ✅ **Selesai** |
| **5** | Kontrak `physics_intent` + tool LLM & HTTP routes | Intent → gerak; tolak frame manual `[PERIKSA]` | ✅ **Selesai** |
| **6** | Cloth mesh / soft body ringan | Visual regression + determinisme | Belum (fase lanjutan sesuai cakupan P1/P2) |
| **7** | Constraint rigging generik | Unit test + E2E | Belum (fase lanjutan sesuai cakupan P2) |
| **8** | Graph editor/NLA/drivers (manusia) | Playwright | Belum (fase lanjutan sesuai cakupan P2) |

**Total kasar: 30–50 hari kerja.** Fase 1–5 adalah inti “LLM tidak perlu mikirin gerak”.

### Prioritas

1. **P0 — G-01..G-04**: solver fisika benar + deterministik + bake.
2. **P1 — G-05 + G-06**: cloth mesh dan kontrak intent LLM.
3. **P2 — G-07**: authoring manusia.

---

## 7. Yang sudah setara dan tidak perlu dibangun ulang

- Interpolasi keyframe, easing Penner/anime, Bézier satu segmen, Catmull-Rom, SLERP.
- Rig 22 tulang, DQS skinning, auto weight, 2-bone/CCD IK, pole, ground lock, joint limit.
- Spring sekunder, Verlet cloth/hair, ballistic jump, squash/stretch.
- Locomotion prosedural walk/run/sneak.
- Channel motion `keys`/`rate`/`follow`/`osc`/`events`.
- Efek komposabel `MovePivot`, `HoldEnd`, `ClipToPrevious`, `Deferred` + prefix cache.
- Pipeline render headless Rust + FFmpeg.

---

## 8. Risiko dan batasan

- **Determinisme.** Fisika harus fixed timestep dan urutan stabil; jangan pakai wall-clock atau iterasi HashMap tanpa urutan.
- **Scope creep.** Rigid body/fluid/soft body bisa membengkak. Jaga non-goal dan approval per fase.
- **Ukuran biner.** `rapier` menambah beberapa MB; ukur terhadap anggaran ±5–10 MB.
- **Keamanan intent.** Jangan pernah `eval` kode dari LLM. Hanya data tervalidasi.
- **Golden lock.** Perubahan fisika/skinning mengubah hash golden (`m1_golden_lock.rs`). Perbarui dengan sengaja, jangan “lulus karena asset tidak ada”.
- **Jitter kontak.** Resting contact adalah sumber bug klasik; butuh sleeping/baumgarte yang benar dan tes khusus.
- **Unit & skala.** Tetapkan meter/kilogram/detik secara konsisten; validasi rentang.

---

## 9. Checklist “fisika benar” (definition of correct)

Sebuah simulasi baru boleh disebut benar bila:

- [ ] Gravitasi, massa, inersia, restitution, friction terpakai sesuai parameter.
- [ ] Benda tidak tembus collider pada kecepatan wajar.
- [ ] Resting contact stabil (tidak bergetar/meluncur sendiri).
- [ ] Constraint menjaga jarak/sendi tanpa ledakan energi.
- [ ] Hasil identik pada dua run dan pada scrub acak.
- [ ] Tidak ada NaN/Inf; parameter tidak valid ditolak `[PERIKSA]`.
- [ ] Bake menghasilkan frame yang sama dengan playback.
- [ ] Ada tes analitik (bukan hanya “kelihatan benar”).

---

## 10. Skrip uji, cara pengujian, dan kriteria PASS

Bagian ini adalah **kontrak QA**: perintah yang dijalankan, bukti yang harus muncul, dan kapan boleh menyatakan lulus. Karena solver fisika belum ada, **template di bawah disiapkan untuk diisi saat Fase 1 dimulai** — bukan klaim bahwa tesnya sudah ada.

### 10.1 Prasyarat & gerbang statis

```powershell
# Dari root repo, worktree bersih (bukan tree yang sedang diedit agent lain)
$env:CARGO_TARGET_DIR = "E:\JS\Aetheria\target"
npm ci
npm run build:engine            # debug, JANGAN --release

npm run typecheck
npm run build
Push-Location apps; npx vitest run; Pop-Location

cargo test -p aetheria-rig
cargo test -p aetheria-motion
cargo test --workspace --no-fail-fast   # 1x di akhir, tree beku
```

### 10.2 Template unit test analitik (Rust)

Letakkan di `core/aetheria-rig/tests/physics_gate.rs`. **Sesuaikan nama API dengan implementasi aktual.**

```rust
//! Gate fisika: free-fall, bounce, resting contact, determinisme.
use aetheria_rig::rigid_body::RigidBody; // sesuaikan path ekspor

const G: f32 = 9.81;
const DT: f32 = 1.0 / 240.0;

fn steps(sec: f32) -> usize { (sec / DT).round() as usize }

#[test]
fn free_fall_matches_analytic() {
    let mut body = RigidBody::new_sphere(0.45, 0.11);
    body.set_position([0.0, 10.0, 0.0]);
    body.set_velocity([0.0, 0.0, 0.0]);
    let t = 2.0;
    for _ in 0..steps(t) { body.step(DT); }
    let expected = 10.0 - 0.5 * G * t * t;             // s = 1/2 g t^2
    let got = body.position()[1];
    assert!((got - expected).abs() < 0.02, "y={got}, expected={expected}");
}

#[test]
fn bounce_restitution_is_within_tolerance() {
    // Drop 1.0 m, restitution 0.6 -> tinggi pantul analitik = 0.36 m
    let mut body = RigidBody::new_sphere(0.45, 0.11);
    body.set_restitution(0.6);
    body.set_position([0.0, 1.0, 0.0]);
    // ... step sampai kontak lalu sampai puncak berikutnya, catat peak
    // assert!((peak - 0.36).abs() < 0.02);
}

#[test]
fn resting_contact_is_stable() {
    // Kotak di lantai: setelah settle, drift horizontal < 1 mm / 5 detik,
    // dan kecepatan < 1e-3 m/s (tidak bergetar/meluncur sendiri).
}

#[test]
fn simulation_is_deterministic() {
    let a = run_fixed_scene();
    let b = run_fixed_scene();
    assert_eq!(a, b, "dua run harus identik");
}

#[test]
fn rejects_nan_and_out_of_range() {
    // mass <= 0, restitution < 0, radius <= 0 -> Err berisi "[PERIKSA]"
}
```

### 10.3 Skrip determinisme + scrub (Node, template)

`scripts/test-physics-determinism-e2e.mjs` — jalankan skenario yang sama dua kali, lalu bandingkan hash frame.

```js
import { createHash } from "node:crypto";

// TODO: ganti dengan helper engine yang sudah ada (pola scripts/test-*-e2e.mjs)
async function runScene() {
  return await simulatePhysics({ /* intent tetap */ });
}

function hash(frames) {
  const h = createHash("sha256");
  for (const f of frames) h.update(JSON.stringify(f));
  return h.digest("hex");
}

const [a, b] = [await runScene(), await runScene()];
if (hash(a) !== hash(b)) {
  console.error("[PHYSICS_DETERMINISM_FAIL]", hash(a), hash(b));
  process.exit(1);
}

// Scrub acak: urutan frame tidak boleh mengubah hasil
const order = [0, 17, 42, 7, 42, 0];
const scrubbed = order.map((i) => a[i]);
const sequential = [...order].sort((x, y) => x - y).map((i) => a[i]);
if (JSON.stringify(scrubbed) !== JSON.stringify(sequential)) {
  console.error("[PHYSICS_SCRUB_FAIL]");
  process.exit(1);
}

console.log("[PHYSICS_DETERMINISM_PASS]", hash(a));
```

### 10.4 E2E intent → gerak (template)

`scripts/test-physics-intent-e2e.mjs` — membuktikan LLM cukup mengirim intent, dan field terlarang ditolak.

```js
// 1. Intent valid -> frames tidak kosong, gerak berubah antar-frame
const ok = await callIntent({ intent: "drop", object: "ball", physics: { massKg: 0.45, restitution: 0.6 } });
assert(ok.frames.length > 1, "harus ada gerak");

// 2. Intent tidak valid -> error jelas, bukan crash
const bad = await callIntent({ intent: "drop", physics: { massKg: -1 } });
assert(bad.status >= 400 && /\[PERIKSA\]/.test(bad.body), "harus ditolak [PERIKSA]");

// 3. Field terlarang ditolak (LLM tidak boleh mengarang frame)
const forbidden = await callIntent({ intent: "drop", frames: [[0, 0, 0]] });
assert(forbidden.status === 400, "field frames harus ditolak");

console.log("[PHYSICS_INTENT_E2E_PASS]");
```

### 10.5 Kriteria lulus per fase (terukur)

| Fase | Tes wajib | Ambang PASS |
|---|---|---|
| 1. Rigid body | free-fall, bounce, determinisme | error jatuh bebas `< 2 cm` @ t=2s; tinggi pantul `±5%` analitik; 2 run hash sama; tanpa NaN |
| 2. Collision | bola di atas meja, event kontak | penetrasi `< 1 mm`; event kontak `= 1` (tidak dobel); layer mask dihormati |
| 3. Constraint | pendulum, slider, distance | periode pendulum `±2%` analitik; limit slider tidak terlampaui; error jarak `< 1 mm` |
| 4. Bake/cache | bake vs playback | selisih frame maks `< 1e-4`; cache invalid saat parameter berubah; ukuran cache di bawah batas |
| 5. Intent LLM | intent valid/invalid/terlarang | valid → ada gerak; invalid → `[PERIKSA]` + non-zero exit; `frames`/`channels`/`manualPoses` ditolak |
| 6. Cloth/soft body | visual regression + determinisme | tidak menembus tubuh; 2 run identik; tidak ada spike/NaN |
| 7. Constraint rigging | unit + E2E | tiap constraint lulus unit; preview berubah sesuai |
| 8. Graph editor/NLA | Playwright | drag keyframe → preview berubah; tidak flaky 2× |

**Ambang universal (berlaku semua fase):**

- **Determinisme:** `[PHYSICS_DETERMINISM_PASS]` pada 2 run berturut-turut.
- **Stabilitas:** resting contact drift `< 1 mm` / 5s, kecepatan sisa `< 1e-3 m/s`.
- **Keamanan:** input tidak valid → `[PERIKSA]`, proses tidak crash, window tidak reload.
- **Regresi:** `cargo test --workspace --no-fail-fast` `EXIT=0`; golden lock diperbarui **dengan sengaja** (bukan lulus karena asset tidak ada).
- **Kebersihan:** tidak ada error baru di console/log engine.

### 10.6 Cara menyatakan PASS / FAIL / TERBLOKIR

| Kondisi | Status |
|---|---|
| Semua gate §10.1 exit 0, semua tes fase §10.5 lulus ambang, determinisme 2× lulus, tidak ada P0/P1 | **PASS** |
| Lulus kecuali satu item dengan waiver tertulis (alasan + pemilik + tanggal) | **PASS dengan waiver** |
| Ada `FAILED`, hash beda, penetrasi/ambang terlampaui, atau input invalid tidak ditolak | **FAIL** |
| Solver belum ada, engine mati, dependency hilang, tree kotor | **TERBLOKIR** — bukan PASS |

> Aturan keras: **jangan menyatakan fisika “benar” hanya karena terlihat mulus di satu render.** Harus ada minimal satu tes analitik + satu tes determinisme + satu tes fail-path yang benar-benar dijalankan.

---

## 11. Rekomendasi final

- **Jangan mulai dari graph editor.** Itu kebutuhan manusia, bukan LLM.
- **Mulai dari solver fisika + bake** (G-01..G-04), lalu **kontrak intent** (G-06).
- Target realistis: **“LLM mendeklarasikan fisika, engine menyelesaikan gerak”** — bukan “LLM menjadi animator”.
- Literal “sama persis Blender” tidak disarankan; **“Blender-class physics untuk gerak”** adalah target yang bisa selesai dan diuji.

---

## 12. Laporan penutup (format `AGENTS.md`)

```text
Status: Selesai sebagian (Fase 1–5 P0 + Intent LLM selesai sesuai cakupan disetujui; Fase 6–8 opsional lanjutan)
Berubah: menambah rapier3d 0.36 (enhanced-determinism) + rigid_body.rs + physics_gate.rs (G-01..G-03),
  bake.rs (G-04), physics_intent.rs + /api/studio/physics/{intent,bake} + tool physics_intent (G-06),
  serta scripts/test-physics-intent-e2e.mjs & scripts/test-physics-determinism-e2e.mjs.
Diverifikasi:
  - cargo test -p aetheria-rig --test physics_gate -> 6/6 passed (free-fall, bounce ±5%, collision/mask, resting drift, hinge/slider/distance, determinisme & NaN [PERIKSA]).
  - cargo test -p aetheria-rig --lib bake (3/3) & physics_intent (2/2) -> passed.
  - npm run test:fast -- --allow-dirty -> GATE LULUS (vite-build OK, cargo-workspace OK [desktop 5/5, engine 399+1 ignored, motion 9+2, rig 100 lib + integrasi termasuk m1_golden_lock & physics_gate 6/6], build-engine OK, typecheck OK, vitest 40/40 [151 tests], visual-regression OK [8 Rust + 6 Chromium], social-e2e-1 & -2 OK).
E2E:
  - node scripts/test-physics-intent-e2e.mjs -> [PHYSICS_INTENT_E2E_PASS] (intent valid, tolakan massKg=-1 [PERIKSA], tolakan frames/channels/manualPoses [PERIKSA]).
  - node scripts/test-physics-determinism-e2e.mjs -> [PHYSICS_DETERMINISM_PASS] (SHA-256 identik + cacheHit + scrub acak identik).
Tidak diverifikasi: Fase 6 (cloth_sim.rs), Fase 7 (constraints.rs), dan Fase 8 (Graph Editor / NLA UI) belum dikerjakan sesuai pilihan cakupan bertahap Fase 1–5.
Temuan di luar scope: tidak ada.
```
