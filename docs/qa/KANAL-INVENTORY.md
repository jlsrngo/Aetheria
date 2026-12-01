# KANAL-INVENTORY — Inventaris Kanal Numerik, Bukti Dugaan & Baseline K5 (Prompt 22 M0)

- **Tanggal:** 2026-12-01
- **HEAD terukur:** `838c276` (acuan asli prompt: `856c8ee`)

---

## 1. Selisih `856c8ee..838c276` & Status Prompt 21

Sejak `856c8ee`, Prompt 20 & Prompt 21 (M0–M3 + M3.5) sudah selesai di repo:
- `core/aetheria-rig/src/control_rig.rs`: **0 baris berubah** (tetap 554 baris).
- `core/aetheria-rig/src/motion_clip_def.rs` (277 baris) & `motion_qa.rs` (295 baris): **sudah ada** (`MotionClipDef` = `*.motion.json` memakai `keys: Vec<ControlRigKeyframe>`, batas `64 KiB`, `256` keys, `120.0s`; wired ke `TimelineBeat.motion_clip` di `schema.rs` & `scene.rs`). **Prompt 22 akan memperluas/memakai ulang ekosistem ini — tidak membuat versi kedua.**
- `core/aetheria-rig/src/catalog_meta.rs` + `assets/catalog_meta.json`: **sudah ada**, tetapi ditemukan **drift**: `assets/catalog_meta.json:90` mencantumkan `"jumpHeight": [0.0, 1.0]`, sedangkan `control_rig.rs:139,185` melakukan clamp ke `[0.0, 2.0]`.
- `core/aetheria-engine/src/tool/rig_studio.rs` & `.aetheria/reference/RIG_API.md`: `describe` & `design_preview` **sudah ada**; `RIG_API.md` saat ini **`6.575 byte`** (`<= 16 KiB`), menyisakan anggaran `~9,8 KiB` untuk bagian kanal numerik M3.
- `core/aetheria-rig/src/procedural.rs`: `joy_dance` sudah dipindahkan ke data `assets/clips/joy_dance.motion.json`.

---

## 2. Tabel 33 Kanal Numerik + 1 Bool (`core/aetheria-rig/src/control_rig.rs:18-191`)

| # | ID Kanal Usulan | Satuan | Min | Max | Default | Wrap | Group | Jangkar Nilai (dari komentar `control_rig.rs`) | Lokasi (`control_rig.rs`) |
|---|---|---|---|---|---|---|---|---|---|
| 1 | `turnYawDeg` | `deg` | `-180.0` | `180.0` | `0.0` | Ya | `root` | `0`: hadap arah beat; `90`: putar kanan; `180`/`-180`: membelakangi | `:106, 160` |
| 2 | `crouch` | `norm` | `0.0` | `1.0` | `0.0` | Tidak | `torso` | `0.0`: berdiri tegak; `0.5`: tekuk lutut siap; `1.0`: jongkok dalam | `:109, 173` |
| 3 | `leanForward` | `norm` | `-0.6` | `1.0` | `0.0` | Tidak | `torso` | `-0.6`: condong belakang; `0.0`: tegak; `0.5`: bungkuk ringan; `1.0`: bungkuk penuh | `:112, 174` |
| 4 | `leanSide` | `norm` | `-1.0` | `1.0` | `0.0` | Tidak | `torso` | `-1.0`: miring kanan; `0.0`: netral; `1.0`: miring kiri | `:115, 175` |
| 5 | `chestTwist` | `norm` | `-1.0` | `1.0` | `0.0` | Tidak | `torso` | `-1.0`: putar dada kanan (-42°); `0.0`: netral; `1.0`: putar dada kiri (+42°) | `:118, 176` |
| 6 | `hipSway` | `norm` | `-1.0` | `1.0` | `0.0` | Tidak | `root` | `-1.0`: geser pinggul kanan; `0.0`: tengah; `1.0`: geser pinggul kiri | `:121, 177` |
| 7 | `headYaw` | `deg` | `-65.0` | `65.0` | `0.0` | Tidak | `head` | `-65`: tengok kanan; `0`: lurus; `65`: tengok kiri | `:124, 178` |
| 8 | `headPitch` | `deg` | `-38.0` | `38.0` | `0.0` | Tidak | `head` | `-38`: mendongak; `0`: netral; `38`: menunduk | `:127, 179` |
| 9 | `headRoll` | `deg` | `-30.0` | `30.0` | `0.0` | Tidak | `head` | `-30`: miring kanan; `0`: tegak; `30`: miring kiri | `:130, 180` |
| 10 | `armL.raise` | `norm` | `-0.5` | `1.0` | `0.0` | Tidak | `armL` | `-0.5`: rileks ke bawah; `0.0`: gantung netral; `0.5`: setinggi bahu; `1.0`: ke atas kepala | `:20, 39` |
| 11 | `armL.forward` | `norm` | `-0.6` | `1.0` | `0.0` | Tidak | `armL` | `-0.6`: di belakang punggung; `0.0`: sisi badan; `1.0`: lurus ke depan | `:23, 40` |
| 12 | `armL.out` | `norm` | `-0.55` | `1.0` | `0.0` | Tidak | `armL` | `-0.55`: menyilang dada (anti-clip); `0.0`: netral; `1.0`: rentang T lebar *(komentar `:26` tulis `-0.5`, clamp `:41` `-0.55`)* | `:26, 41` |
| 13 | `armL.bend` | `norm` | `0.0` | `1.0` | `0.0` | Tidak | `armL` | `0.0`: siku lurus (6°); `0.5`: siku 69°; `1.0`: siku menekuk penuh (132°) | `:29, 42` |
| 14 | `armL.twist` | `norm` | `-1.0` | `1.0` | `0.0` | Tidak | `armL` | `-1.0`: putar dalam; `0.0`: netral; `1.0`: putar luar | `:32, 43` |
| 15 | `armR.raise` | `norm` | `-0.5` | `1.0` | `0.0` | Tidak | `armR` | `-0.5`: rileks; `0.0`: gantung netral; `0.5`: bahu; `1.0`: atas kepala | `:20, 39` |
| 16 | `armR.forward` | `norm` | `-0.6` | `1.0` | `0.0` | Tidak | `armR` | `-0.6`: belakang; `0.0`: sisi badan; `1.0`: lurus depan | `:23, 40` |
| 17 | `armR.out` | `norm` | `-0.55` | `1.0` | `0.0` | Tidak | `armR` | `-0.55`: menyilang dada; `0.0`: netral; `1.0`: rentang T lebar | `:26, 41` |
| 18 | `armR.bend` | `norm` | `0.0` | `1.0` | `0.0` | Tidak | `armR` | `0.0`: lurus (6°); `1.0`: menekuk penuh (132°) | `:29, 42` |
| 19 | `armR.twist` | `norm` | `-1.0` | `1.0` | `0.0` | Tidak | `armR` | `-1.0`: putar dalam; `0.0`: netral; `1.0`: putar luar | `:32, 43` |
| 20 | `legL.forward` | `norm` | `-0.8` | `1.0` | `0.0` | Tidak | `legL` | `-0.8`: langkah belakang; `0.0`: sejajar; `1.0`: langkah/tendang depan | `:67, 81` |
| 21 | `legL.out` | `norm` | `-0.35` | `1.0` | `0.0` | Tidak | `legL` | `-0.35`: silang ke dalam; `0.0`: netral; `1.0`: buka samping lebar | `:70, 82` |
| 22 | `legL.lift` | `norm` | `0.0` | `1.0` | `0.0` | Tidak | `legL` | `0.0`: menapak (`ground_locked`); `0.5`: angkat sedang; `1.0`: lutut/tendangan tinggi | `:73, 83` |
| 23 | `legL.turnDeg` | `deg` | `-40.0` | `55.0` | `0.0` | Tidak | `legL` | `-40`: putar ke dalam; `0`: lurus; `55`: turnout keluar | `:75, 84` |
| 24 | `legR.forward` | `norm` | `-0.8` | `1.0` | `0.0` | Tidak | `legR` | `-0.8`: langkah belakang; `0.0`: sejajar; `1.0`: depan | `:67, 81` |
| 25 | `legR.out` | `norm` | `-0.35` | `1.0` | `0.0` | Tidak | `legR` | `-0.35`: silang ke dalam; `0.0`: netral; `1.0`: buka samping | `:70, 82` |
| 26 | `legR.lift` | `norm` | `0.0` | `1.0` | `0.0` | Tidak | `legR` | `0.0`: menapak; `1.0`: angkat tinggi | `:73, 83` |
| 27 | `legR.turnDeg` | `deg` | `-40.0` | `55.0` | `0.0` | Tidak | `legR` | `-40`: masuk; `0`: lurus; `55`: keluar | `:75, 84` |
| 28 | `jumpHeight` | `m` | `0.0` | `2.0` | `0.0` | Tidak | `root` | `0.0`: di tanah; `0.5`: lompat sedang (0,5 m); `2.0`: lompat maksimal | `:139, 185` |
| 29 | `shoulderShrugL` | `norm` | `-1.0` | `1.0` | `0.0` | Tidak | `clavicle` | `-1.0`: turun rileks; `0.0`: netral; `1.0`: angkat bahu | `:143, 186` |
| 30 | `shoulderShrugR` | `norm` | `-1.0` | `1.0` | `0.0` | Tidak | `clavicle` | `-1.0`: turun rileks; `0.0`: netral; `1.0`: angkat bahu | `:146, 187` |
| 31 | `squash.x` | `scale` | `0.78` | `1.28` | `1.0` *(None=auto)* | Tidak | `squash` | `0.78`: ramping (stretch); `1.0`: netral; `1.28`: melebar (squash) | `:150, 165` |
| 32 | `squash.y` | `scale` | `0.78` | `1.28` | `1.0` *(None=auto)* | Tidak | `squash` | `0.78`: gepeng (impact); `1.0`: netral; `1.28`: memanjang (takeoff) | `:150, 166` |
| 33 | `squash.z` | `scale` | `0.78` | `1.28` | `1.0` *(None=auto)* | Tidak | `squash` | `0.78`: tipis; `1.0`: netral; `1.28`: tebal | `:150, 167` |
| Bool | `lookAtCamera` | `bool` | — | — | `false` | — | `events` | Kanal diskret: arahkan `Neck`/`Head` & `look_at` ke lensa kamera (`scene.rs:335-355`) | `:153` |

*(Kanal diskret lain di `ControlRigKeyframe` (`:237-244`): `handPose`, `handLPose`, `handRPose` melalui `events`.)*

---

## 3. Tabel Koefisien Pemetaan Tulang (Kelas B, `control_rig.rs:249-403`)

| Bagian | Rumus & Koefisien Tertulis | Baris |
|---|---|---|
| Root & Pelvis | `crouch_drop = crouch * 0.34 * leg_len`; `jump_y = jump_height * s`; `hip_sway_x = hip_sway * 0.11 * s`; `stance_half_w = hip_half_width * s * 1.15` | `:315-326, 387` |
| Squash Otomatis (`None`) | `jump_y > 0.02`: `vol_squash(1.0 + (jump_height*0.14).clamp(0,0.12))`; `crouch > 0.35`: `vol_squash(1.0 - (crouch-0.35)*0.12)` | `:327-335` |
| Spine & Head | `lean_f = lean_forward*0.58`, `lean_s = lean_side*0.36`, `twist = chest_twist*0.72`; Pelvis `(0.18t, 0.22f, 0)`, SpineLower `(0.42t, 0.42f, 0.45s)`, SpineUpper `(0.40t, 0.36f, 0.55s)`, Neck `(0.38hy, 0.38hp, 0.35hr)`, Head `(0.62hy, 0.62hp, 0.65hr)` | `:338-367` |
| Clavicle L/R | `pitch_x = -shrug.max(0)*0.08`, `roll_z = ±shrug*0.32` | `:370-375` |
| Arm L/R | `inward_clip = (-out - 0.10).max(0)`; `safe_fwd = (forward + inward_clip*0.72).clamp(-0.6,1)`; `pitch_x = -(safe_fwd*1.48 + raise.max(0)*0.32).clamp(-0.95, 2.55)`; `abduct = (0.14 + out*1.38 + raise*1.15).clamp(-0.38, 2.75)`; `yaw_y = sign*(twist*0.65 - inward_clip*0.55)`; elbow `-(6° + bend*126°)` | `:249-275, 378-383` |
| Foot IK L/R | `local_x = sign*(stance_half_w + out*0.36*s)`; `local_z = forward*0.44*s`; `air_tuck = (jump_height*0.16).min(0.14)*s`; `local_y = ankle_h + jump_y + air_tuck + lift*0.46*s`; `grounded = !is_airborne && lift <= 0.02`; `foot_pitch = lift*0.25` (atau `-0.22` di udara) | `:386-403` |

---

## 4. Pembuktian `[DUGAAN]` (a)–(d) pada HEAD `838c276`

| Dugaan | Status | Bukti Terukur (`[TERBUKTI]` / `[DIBACA]`) |
|---|---|---|
| **(a)** `ikFootDriftMaxM` tanpa beat walk | **TERBUKTI** | Uji langsung ke `/api/studio/rig/qa` memakai `controlRigKeys` dengan `legL.out: 0 -> 0.8` dan `lift: 0.0` (`plantedFootFrames: 60`, `base: "idle"`) mengembalikan **`ikFootDriftMaxM: 0`** meski kaki bergeser 0,29 m! Penyebab: `qa.rs:138-159` membatasi cek drift hanya jika `tl.base_action` adalah `walk`/`run`/`sneak` (`motion_qa.rs:78-101` sudah mengecek setiap frame `ground_locked` tanpa syarat beat). |
| **(b)** Jalur pose `control_rig_keys` -> `model_path` (VRM/glTF) | **TERBUKTI** | `scene.rs:192-216,562` meneruskan `SkeletonPose` dari `evaluate_control_rig_pose` ke `WorldSkeleton::solve` -> `gltf_actor.rs:96-287` (`apply_world_skeleton_retarget`) bila tak ada klip animasi tertanam yang cocok. **Catatan:** `gltf_actor.rs:140` men-clamp crouch pelvis `dy` ke `[-0.22, 0.14]` m, `184-220` menumpuk mikro-gerak `life_delta` (pada `idle`, menekuk lutut `-0.035`/`+0.065`), lalu melewati `GltfPoseSmoother` + post-smooth leg IK grounding + `pin_xz`. |
| **(c)** Waktu evaluasi 600 frame (build debug) | **TERBUKTI** | Uji langsung 600 frame (`20s @ 30fps`, 40 keyframe `controlRigKeys`) melalui `RigScene::new` + `/api/studio/rig/qa` selesai dalam **`29 ms` total** (`~0,048 ms/frame`), jauh di bawah anggaran. |
| **(d)** Pemakai lain `squash_stretch = None` | **TERBUKTI** | `squash_stretch: None` memicu `volume_preserving_squash` otomatis di `control_rig.rs:327-335`, mengalir ke `SkeletonPose.squash_stretch` -> `WorldSkeleton.squash_stretch` (`skeleton.rs:291,406`) dan dikonsumsi oleh **3 jalur render**: (1) `character_head.rs:29,45,48` (`lerp(0.55)`), (2) `character_limbs.rs:57,61` (torso scale), (3) `gltf_actor.rs:503-512` (root `.vrm`/`.glb` di-clamp `[0.76, 1.30]`). Tidak dipakai oleh `cutout_rig`, `sprite_clip`, atau `part_attach`. |

---

## 5. Spesifikasi 6 Gerak Uji & Baseline K5 (`controlRigKeys` lama via engine `/api/studio/rig/qa`)

| # | Gerak Uji (Spesifikasi Numerik) | Keyframes (lama) | Ukuran JSON (lama) | Status QA Engine | Keterbatasan / Masalah Representasi Lama |
|---|---|---|---|---|---|
| 1 | `m1_breath_4s`: `crouch` `0.03 ± 0.02` & `shoulderShrugL/R` `±0.06` @ `0.25 Hz`, `4.0 s` | `17` keys (`dt=0.25s`) | `1.256 B` | `pass` (`0` issues) | Harus mencacah sinusoidal ke 17 keyframe; mengubah `ease` tidak sinkron antar kanal. |
| 2 | `m2_hip_sway_1_5hz_4s`: `hipSway` `±0.65` @ `1.5 Hz`, `4.0 s` | `25` keys (`dt=0.166s`) | `700 B` | `pass` (`0` issues) | Sampling `0.25s` memberi error aproksimasi linear puncak tinggi pada `1.5 Hz` (`Nyquist = 2 Hz`); perlu `<= 0.166s`. |
| 3 | `m3_turn_90dps_stop_720_in_2s`: `0..2s` laju `90°/s`, `2..3s` diam di `180°`, `3..5s` putar `720°` (`360°/s`), `5.0 s` | `10` keys | `319 B` | `pass` (`0` issues) | **TIDAK BISA** diungkapkan langsung `[0 -> 720]` di `controlRigKeys` karena `sanitized()` membungkus `(-180, 180]` dan `lerp()` mengambil rute terpendek (`<= 180°`); butuh 7 keyframe perantara artifisial `-60, +60, +180`. |
| 4 | `m4_wave_with_hand_lag_4s`: `armR.raise` `0->0.9->0`, `armR.out` `0.3 + 0.35*sin(2.2Hz)*env`, `armR.twist` ikuti `armR.out` lag `0.10s` gain `0.5`, `handRPose="open"` di `0.5..3.5s` | `33` keys (`dt=0.125s`) | **`3.075 B`** | `pass` (`0` issues) | Melebihi target K5 `3 KiB` bila 2+ kanal berosilasi; jeda `0.10s` terpaksa dipanggang ke keyframe statis. |
| 5 | `m5_jump_crouch_antic_2_4s`: crouch `0.65` di `0.55s`, puncak lompat `0.72m` + lengan naik `0.85` di `1.15s`, landing `0.52` di `1.75s`, pulih di `2.4s` | `5` keys | `384 B` | `pass` (`0` issues) | Satu-satunya `ease` per segmen memaksa antisipasi & gerakan lengan punya kurva identik. |
| 6 | `m6_head_follow_chest_lag_3s`: `chestTwist` `0 -> 0.65 -> 0` dalam `2.0s`, `headYaw` ikuti `chestTwist` lag `0.12s` gain `20`, `3.0 s` | `25` keys (`dt=0.125s`) | `1.171 B` | `pass` (`0` issues) | Jeda `0.12s` antarkanal harus disampel rapat `0.125s` agar tak patah; 1 ubahan lag = tulis ulang semua keyframe. |

---

## 6. Status Akhir Implementasi (M0–M3, Tier 2 & K1–K10)

- **M1 (`control_channels.json` + `control_channels.rs` + `control_rig.rs`):** 33 kanal kontinu + 4 kanal diskret (`lookAtCamera`, `handPose`, `handLPose`, `handRPose`) dikunci dari registry JSON tunggal (`75e1ed3`). Drift `assets/catalog_meta.json` `jumpHeight` disamakan ke `[0.0, 2.0]` dan dijaga oleh tes kontrak `k4_catalog_meta_control_rig_ranges_match_registry`.
- **Tier 2 (`custom_bone_channels.rs`):** Kanal numerik bebas (`customChannels[]`, maks `16` per dokumen) dapat diikat lewat JSON ke salah satu dari 22 `BoneId` (`pitch`/`yaw`/`roll`, batas derajat `[-180, 180]`) tanpa mengubah Rust, mendukung penuh `keys`/`rate`/`follow`/`osc`, mode `overlay`, serta pelaporan angka `qaV2`.
- **M2 (`channel_motion.rs` + `channel_motion_parse.rs` + `scene.rs`):** Evaluator stateless `keys`/`rate`/`follow`/`osc`/`env` terpasang di `ActorSpec.{channelMotionPath, inlineChannelMotion}` (`b5fca2a`); `K5` 6 gerak uji terkompresi jauh di bawah `3 KiB` (termasuk gerak periodik `<= 0,333×` baseline).
- **M3 (`qa_channels.rs` + `rig_studio.rs` + `RIG_API.md`):** `evaluate_rig_channel_qa` (`qaV2` `aetheria.channel_qa.v1`) mengukur drift kaki pada **setiap** frame `ground_locked` tanpa syarat `base_action` (menutup Dugaan (a) tanpa mengubah aksi `qa` lama), `describe` membaca langsung registry, `RIG_API.md` tetap `< 16 KiB` (`904b571`).
- **M3-LLM / K7 (`scripts/bench-k7-channels.mjs` + `KANAL-K7-BENCH.md`):** `4/5` lulus gate ketat `qaV2` oleh `ComboMaut` lokal (`$0`), ukuran JSON `5.828 B` vs `13.547 B` baseline lama (`aee497d`).
