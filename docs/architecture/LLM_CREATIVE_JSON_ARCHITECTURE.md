# Desain Arsitektur: LLM sebagai Arsitek/Sutradara (Zero-Math JSON untuk Menggambar, Auto-Rig & Animasi)

> **Status:** Proposal Arsitektur — Fase Diskusi (belum mengimplementasikan kode produksi)  
> **Baseline repo:** `7f85bed` (`Blok 1` 2.5D Cut-Out + DQS sudah terverifikasi & di-push)  
> **Dokumen terkait:** [CUTOUT_25D_AUTO_PIPELINE.md](CUTOUT_25D_AUTO_PIPELINE.md) · [`rig_studio.rs`](../../core/aetheria-engine/src/tool/rig_studio.rs) · [`schema.rs`](../../core/aetheria-rig/src/schema.rs) · [`skin25d.rs`](../../core/aetheria-rig/src/skin25d.rs)  
> **Tujuan:** Memungkinkan LLM di AetheriaNexus **menggambar karakter/aset (vektor 2D maupun bentuk 2.5D/3D), membuat struktur tulang kustom, melakukan *auto-skinning*, dan menganimasikan adegan layaknya Blender** — namun LLM hanya berperan sebagai **arsitek / produser / sutradara** yang mengirim **JSON semantik tanpa rumus matematika rumit**, sementara mesin Rust menangani seluruh geometri, UV, auto-weight, IK, dan fisika di balik layar.

---

## 1. Mengapa Pola Saat Ini Masih Terbatas & Prinsip "Zero-Math JSON"

Saat ini `aetheria-rig` sudah memiliki fondasi eksekusi yang kuat (`WorldSkeleton` 22 tulang, IK 2-tulang + CCD, *Dual Quaternion Skinning* di `skin25d.rs`, `angular_spring.rs`, F-Curve, motion library BVH, dan pipeline cut-out PNG `cutout_slice.rs` + `cutout_rig.rs`). Namun, ada 4 celah besar ketika LLM diminta berkreasi bebas dari nol atau dari gambar referensi:

1. **Belum ada kanvas gambar deklaratif untuk LLM:** `character.rs` hanya merakit kapsul/bola humanoid bawaan, sedangkan `PropSpec.kind` hanya memilih preset statis. LLM belum bisa "menggambar" karakter non-humanoid, monster, senjata kustom, rambut ikonik, atau properti panggung dengan kontur sendiri.
2. **Tulang terkunci ke 22 `BoneId` humanoid (`skeleton.rs`):** LLM belum bisa menambah tulang ekor 5 segmen, sayap, telinga panjang, jubah elastis, atau rig non-humanoid (kucing/naga/slime/robot lengan mekanik).
3. **Belum ada *Auto-Rig & Auto-Weight* terpadu untuk bentuk buatan LLM:** Blender memiliki `heat_bone_weighting` / `envelope` dan Grease Pencil `ArmatureModifier`; AniCraft memiliki *Shape Armature* (`1 / d^4`) dan *Asset Warp* (Moving Least Squares). Di `aetheria-rig`, `skin_bones` masih harus dipasang secara manual ke nama tulang humanoid tetap.
4. **Loop umpan balik siluet belum otomatis:** `rig_studio` baru punya `preview` (render gambar) dan `qa` (metrik gerak kaki), belum ada perbandingan siluet otomatis terhadap gambar referensi yang di-paste user seperti `compare_picture` di SolidCraft.

### Aturan Emas Pembagian Tugas (LLM vs Rust Engine)

| Peran | Yang Dikerjakan (Contoh) | Yang **DILARANG** Dibebankan ke Pihak Ini |
|---|---|---|
| **LLM (Arsitek / Produser / Sutradara)** | Memilih proporsi (`"chibi"`, `"quadruped"`), menamai bagian tubuh & gaya (`"coat": rounded silhouette, warna, ketebalan tinta`), menyambung rantai tulang relatif (`attach: "Pelvis", length: 0.6, spring: "soft"`), menempatkan pin warp (`"pull cape_tip [0.25, 0.1]"`), mengarahkan beat akting & kamera. | **Tidak menghitung** matriks 4×4, quaternion rotasi, koordinat ratusan vertex mesh, UV unwrapping, tangent Bézier detail, Laplacian sparse matrix, atau bobot vertex satu per satu. |
| **Rust Engine (`aetheria-rig` + `aetheria-engine`)** | Mengubah polyline kasar menjadi kurva kubik mulus (*Schneider fit*), memvalidasi & *extrude/lathe/tube* profil 2D menjadi mesh 3D watertight, `auto_unwrap` UV, membangun graf tulang & FK rest pose, menghitung *auto-weights* (Heat / Quartic / MLS), menyelesaikan CCD IK & Angular Spring, serta mengecek deviasi siluet. | **Tidak menebak** maksud kreatif atau estetika adegan (cerita, ekspresi, *framing*, palet). |

---

## 2. Audit 4 Referensi Sumber Kode & Apa yang Kita Adaptasi

Seluruh referensi berikut diperiksa langsung pada kode sumbernya dan kompatibel secara lisensi dengan AetheriaNexus (`GPL-3.0-or-later`):

| Sumber & Lisensi | Modul / ADR yang Diaudit | Mekanisme Kunci yang Ditemukan | Keputusan Adaptasi ke AetheriaNexus |
|---|---|---|---|
| **AniCraft** (`storytold/anicraft`)<br>`MIT OR Apache-2.0` *(brand `docs/brand/` dikecualikan)* | `docs/mcp.md`, `crates/geom/src/fit.rs`, `trace.rs`, `brush.rs`, `planar.rs`, `ADR 0031/0033`, `ADR 0043/0071/0079/0090/0098` | • **5 MCP tools ramping** (`commands`, `run`, `run_script`, `document`, `render`) — katalog 415 command dicari sesuai kebutuhan.<br>• **`draw.freehand` (`fit.rs`)**: polyline poin kasar otomatis diubah jadi kurva kubik mulus + sudut tajam terjaga.<br>• **`draw.brush` (`brush.rs` + `trace.rs`, ADR 0033)**: sapuan kuas diselesaikan via *distance field* + *marching squares* tanpa artefak potong-diri.<br>• **`ADR 0071` & `0098` (`skin.rs`, `armature.rs`)**: *Mixed Armature* (1 rig menggabungkan potongan kaku + bentuk vektor lentur), *auto-weight* `1 / max(d, 0.5 px)^4` (top 4 tulang, drop `<1%`, normalisasi = 1).<br>• **`ADR 0079` (`warp.rs`)**: *Asset Warp* berbasis *Rigid Moving Least Squares (MLS)* tertutup untuk **vektor maupun bitmap PNG** lewat pin `{id, rest, at}`. | **ADAPTASI PENUH (Prioritas Tertinggi untuk 2D/2.5D):**<br>1. Curve fitter + sweeping stroke generator di modul baru `vector2d.rs`.<br>2. **Rigid MLS Asset Warp** (`warp25d.rs`) agar gambar cut-out atau lembaran kain/rambut bisa dilenturkan cukup dengan pin tanpa mesh rigging rumit.<br>3. Pola **Mixed Armature + Quartic `1/d^4` auto-weight** untuk bagian vektor yang digambar LLM. *(Catatan: `ik.rs`, `angular_spring.rs`, `spring.rs`, `motion_path.rs` di `aetheria-rig` sudah mengadaptasi ADR 0016/0043/0084 AniCraft).* |
| **SolidCraft** (`tangency-labs/solidcraft`)<br>`MIT OR Apache-2.0` *(brand `LICENSE-BRAND` dikecualikan)* | `crates/mcp/src/tools.rs`, `crates/dynamics/src/model.rs`, `crates/script/README.md`, `skills/solidcraft-modeling/SKILL.md`, `skills/solidcraft-mechanisms/SKILL.md`, `docs/scripts.md` | • **`CORE_TOOLS` 8 tool inti + `skill_reference`** (progressive discovery agar definisi tool tidak membengkakkan context window LLM).<br>• **Sketch -> Parametric Solid**: bentuk 3D dibangun dari sketsa 2D + `extrude`/`revolve`/`fillet`/`mirror`/`pattern` berbasis parameter/ekspresi, bukan vertex mentah.<br>• **`batch` atomik (`rollback: true`, `dry_run: true`) + `expect`** untuk verifikasi kuantitatif.<br>• **`compare_picture`**: membandingkan siluet render model vs gambar referensi (menghasilkan skor overlap `0..1`, deviasi tepi dalam mm, dan gambar overlay merah-biru!).<br>• **Multibody `dynamics` + `joint.reach`**: rantai tertutup & *keyframe hanya pada penggerak utama*. | **ADAPTASI KONSEP & ARSITEKTUR:**<br>1. Pola **Sketch-2D -> Extrude/Revolve/Lathe/Tube-3D** di modul baru `sculpt25d.rs` (ringan, tanpa mem-port kernel CAD B-Rep SMLib yang raksasa).<br>2. **Tool `compare_silhouette`** (adaptasi `compare_picture`) agar LLM bisa mencocokkan bentuk rakitannya dengan gambar user secara objektif.<br>3. **`dry_run` + atomic validation** dan pola `CORE_TOOLS` pada antarmuka agent Studio. |
| **TextureCraft** (`storytold/texturecraft`)<br>`MIT OR Apache-2.0` *(brand dikecualikan)* | `crates/geom/src/primitives.rs`, `unwrap.rs`, `crates/engine/src/commands.rs`, `tool_cmds.rs`, `path_tool.rs`, `crates/automation/src/server.rs` | • **`CommandSpec` tunggal**: UI, CLI, script JSON, dan MCP mengeksekusi katalog perintah yang persis sama.<br>• **`auto_unwrap` (`unwrap.rs`)**: mengelompokkan segitiga berdasar batas sudut normal 60° (`CHART_COS = 0.5`), memproyeksikan ke sumbu utama, dan mengemas UV bebas tumpang tindih secara otomatis.<br>• **`tool.stroke` / `PathState`**: splin vektor non-destruktif disapukan ke tekstur dengan `0..100` parameter ramah manusia/agen. | **ADAPTASI TERARAH:**<br>1. **`auto_unwrap` sederhana** untuk setiap mesh 3D yang dibuat LLM via `sculpt25d.rs` agar otomatis siap diberi tekstur/shading cel.<br>2. Parameter kuas & gaya yang disederhanakan ke skala `0..1` / `0..100` ramah LLM. |
| **Blender** (`blender/blender`)<br>`GPL-2.0-or-later` | `source/blender/editors/armature/armature_skinning.cc`, `meshlaplacian.cc`, `source/blender/modifiers/intern/MOD_grease_pencil_armature.cc` | • **`heat_bone_weighting` (`meshlaplacian.cc`)**: difusi panas kotangen Laplacian di atas graf segitiga mesh + cek visibilitas sinar BVH (`heat_ray_source_visible`) + penalti arah normal permukaan (`dist / (0.5 * (cosine + 1.001))`) -> tulang lengan tidak membocorkan bobot ke panggul yang dekat di ruang Euclidean!<br>• **`envelope_bone_weighting` (`armature_skinning.cc`)**: *fallback* berbasis jarak kapsul untuk objek terpisah/non-manifold.<br>• **`MOD_grease_pencil_armature.cc`**: bobot vertex (`dverts`) menempel pada titik kontrol **sekaligus handle kiri/kanan** kurva Bézier 2D. | **ADAPTASI ALGORITMA:**<br>1. **2.5D/3D Silhouette-Aware Heat Auto-Weighting**: adaptasi *line-of-sight visibility* + Laplacian smoothing pada mesh karakter hasil `sculpt25d` atau grid `skin25d` (`1` solve di load time, `0` biaya saat render frame).<br>2. **Penanganan handle Bézier** mengikuti teknik `MOD_grease_pencil_armature.cc` & AniCraft ADR 0071 agar kurva tetap halus saat tulang menekuk.<br>*(DQS di `skin25d.rs` dan Grease Pencil layering di `cutout_rig.rs` sudah terpasang di Blok 1).* |

---

## 3. Contoh Konkret: Mengubah JSON Rumit Menjadi JSON "Arsitek"

Bayangkan user meminta: *"Buatkan karakter rubah chibi memakai syal panjang yang bisa melambai dan melompat di atas batu lumut."*

### ❌ Yang HARUS DIHINDARI (LLM dipaksa jadi kalkulator matematika)
LLM harus menghitung koordinat XYZ tiap vertex mesh telinga/ekor, mem-populate array UV, menulis matriks tulang 4×4, dan menuliskan bobot `[boneIndex, weight]` untuk ratusan vertex -> **boros ribuan token, rawan *NaN*/mesh robek/tepi tajam/berat tulang meleset**.

### ✅ Yang Kita Rancang di AetheriaNexus (`blueprint` Deklaratif Zero-Math)

LLM cukup menulis **JSON rancangan arsitektural** (~40–70 baris) dengan hubungan semantik; **Rust yang menghitung semua kurva, mesh, UV, tulang, dan bobot**:

```json
{
  "schema": "aetheria.character-blueprint/v1",
  "id": "fox_chibi",
  "skeleton": {
    "base": "chibi_humanoid",
    "chains": [
      {
        "name": "tail",
        "attach": "Pelvis",
        "dir": [0, 0.2, -1],
        "segments": 4,
        "length": 0.55,
        "spring": "fluffy",
        "limitsDeg": [-35, 35]
      },
      {
        "name": "scarf",
        "attach": "Neck",
        "dir": [-0.3, -0.2, -1],
        "segments": 3,
        "length": 0.45,
        "spring": "cloth"
      },
      {
        "name": "ear_L",
        "attach": "Head",
        "offset": [-0.11, 0.16, 0],
        "dir": [-0.35, 1, 0],
        "segments": 2,
        "length": 0.22,
        "spring": "bouncy",
        "mirrorX": "ear_R"
      }
    ]
  },
  "parts": [
    {
      "id": "fox_tail",
      "kind": "tube_lathe",
      "bindChain": "tail",
      "autoWeight": "heat",
      "profileWidth": [0.06, 0.13, 0.11, 0.03],
      "color": "#E07A3F",
      "tipColor": "#FFF4E6",
      "outline": "ink_dark"
    },
    {
      "id": "scarf_tail",
      "kind": "ribbon_2d",
      "bindChain": "scarf",
      "autoWeight": "vector_quartic",
      "strokePoints": [[0, 0], [0.18, -0.1], [0.35, -0.28], [0.45, -0.42]],
      "width": 0.08,
      "smooth": true,
      "color": "#C93B3B"
    },
    {
      "id": "ear_left_vec",
      "kind": "vector_2d",
      "bindChain": "ear_L",
      "autoWeight": "vector_quartic",
      "mirrorTo": "ear_R",
      "shape": "teardrop",
      "size": [0.12, 0.24],
      "fill": "#E07A3F",
      "innerFill": "#FAD4B8"
    }
  ],
  "warpOverrides": [
    {
      "target": "scarf_tail",
      "mode": "mls_grid",
      "pins": [
        { "id": "pin_tip", "anchor": "end", "windFlutter": "gentle" }
      ]
    }
  ]
}
```

**Apa yang dikerjakan Rust secara otomatis saat membaca JSON di atas?**
1. **Ekspansi Simetri (`mirrorX` / `mirrorTo`):** Otomatis membuat tulang `ear_R` dan bagian `ear_right_vec` beserta cermin sumbu X, tanpa LLM menulis ulang dua kali.
2. **Konstruksi Rantai Tulang (`chains`):** Menyusun `tail_1..tail_4` dengan panjang bertahap dari `Pelvis`, mengonfigurasi parameter *spring* (`"fluffy"`, `"cloth"`, `"bouncy"`) ke `angular_spring.rs`, dan mendaftarkannya ke *CCD IK* + *Pose Evaluator*.
3. **Generasi Geometri + UV (`sculpt25d.rs` & `vector2d.rs`):**
   - `tube_lathe` membangkitkan mesh 3D berpenampang halus mengikuti `profileWidth` sepanjang tulang `tail_1..4` + `auto_unwrap` UV (`texturecraft`) + warna gradien oranye->krem.
   - `ribbon_2d` / `vector_2d` mengubah `strokePoints` menjadi kurva kubik mulus via *Schneider fit* (`anicraft-geom`) + triangulasi 2.5D dengan kontur tinta bersih.
4. **Auto-Weighting Tanpa Campur Tangan LLM:**
   - `"vector_quartic"` memakai bobot jarak tulang `1 / max(d, eps)^4` (maks 4 tulang, drop `<1%`, normalisasi = 1).
   - `"heat"` memakai difusi panas topologis/visibilitas sinar di graf mesh (`meshlaplacian.cc`) lalu dirender dengan **DQS** di `skin25d.rs` agar tidak kempes saat melengkung!
   - `"mls_grid"` (opsional untuk lembaran cut-out/jubah/rambut PNG) mengikat pin *Rigid Moving Least Squares* (`ADR 0079`) agar angin atau tarikan tangan melenturkan gambar langsung secara *closed-form*.

---

## 4. Rancangan Modular di AetheriaNexus (`aetheria-rig` + `aetheria-engine`)

Sesuai aturan modularitas `AGENTS.md §5.1` (1 modul = 1 tanggung jawab, tanpa file raksasa baru):

### 4.1 Modul Domain Baru di `core/aetheria-rig/src/`

| Modul Baru (Target) | Tanggung Jawab Tunggal | Referensi Adaptasi | Perkiraan Kompleksitas |
|---|---|---|---|
| `custom_skeleton.rs` | Ekstensi graf tulang di atas 22 `BoneId` humanoid: `CustomBoneDef`, `ChainSpec` (`dir`, `segments`, `length`, `spring`, `limitsDeg`, `mirrorX`), resolver FK + integrasi ke `WorldSkeleton` & CCD IK. | `anicraft-doc::armature`, `solidcraft::dynamics` | ~280–350 baris |
| `vector2d.rs` | Bentuk vektor 2D ramah LLM (`capsule`, `ellipse`, `teardrop`, `star`, `freehand` polyline -> kurva kubik mulus via *Schneider curve fitting*), triangulasi isi + garis tepi tinta (`outline_width`) menjadi `Mesh` 2.5D. | `anicraft-geom::fit`, `brush`, `MOD_grease_pencil_armature.cc` | ~300–380 baris |
| `sculpt25d.rs` | Pembangun mesh 3D dari sketsa 2D: `extrude` (+ bevel opsional), `revolve`/`lathe`, `tube_along_chain`, `mirror_x`, plus pembuat UV bersih otomatis (*chart flood-fill* `60°`). | `solidcraft::sketch -> solid`, `texturecraft::geom::{primitives, unwrap}` | ~320–400 baris |
| `auto_weight.rs` | Dua solver bobot otomatis yang menghasilkan `[bone_idx, weight; 4]` untuk `skin25d.rs` (DQS):<br>1. `weight_vector_quartic` (`1 / max(d, eps)^4`, top-4, drop `<1%`).<br>2. `weight_mesh_heat` (Laplacian *cotangent/graph* + cek garis pandang segmen agar anggota badan berdampingan tidak saling menarik). | `anicraft ADR 0071/0090`, `blender meshlaplacian.cc` | ~260–340 baris |
| `warp25d.rs` | *Asset Warp* tertutup memakai **Rigid Moving Least Squares (MLS)** di atas grid fleksibel (`2..48` sel, max `128` pin) untuk gambar **cut-out PNG** maupun vektor — digerakkan cukup dengan daftar pin `{id, rest, at}` atau gaya angin prosedural. | `anicraft ADR 0079` (`crates/doc/src/warp.rs`) | ~220–280 baris |
| `silhouette_qa.rs` | Pembanding siluet gambar referensi user vs render kamera saat ini: menghasilkan skor overlap IoU (`0..1`), deviasi arah atas/bawah/kiri/kanan, dan gambar diagnostik overlay merah-biru untuk Vision LLM. | `solidcraft` `compare_picture` (`crates/mcp/src/tools.rs`) | ~200–260 baris |

### 4.2 Antarmuka Agen yang Tetap Ramping (`rig_studio.rs`)

Mengikuti pelajaran paling penting dari `anicraft` (hanya 5 tool MCP) dan `solidcraft` (hanya 8 `CORE_TOOLS` agar prompt LLM tidak penuh definisi JSON raksasa):

- **Jangan menambah 15 tool MCP baru ke `tool/profiles.rs`!** Tetap gunakan 1 pintu tool `rig_studio` yang sudah ada (atau sub-aksi terstruktur), sehingga beban *system prompt* dan definisi tool tetap hemat token.
- Tambahan `action` yang diusulkan pada `rig_studio`:
  - `blueprint_validate` (`dry_run`): mengecek JSON `character-blueprint` / skrip adegan dan mengembalikan daftar error yang spesifik + ringkasan jumlah tulang, part, batas kotak (*bbox*) tanpa menulis ke disk.
  - `blueprint_build`: mengompilasi JSON menjadi aset karakter di workspace (`characters/<slug>/blueprint.json` + preview `blueprint_parts.png` / wireframe tulang agar LLM bisa melihat struktur tulangnya!).
  - `compare_silhouette`: mencocokkan bentuk rakitan dengan gambar referensi user (jika berasal dari gambar).
- Tetap terhubung ke **`preview`**, **`qa`**, dan **`render`** yang sudah ada, lengkap dengan isolasi path guard (`resolve_isolated_path` / `contains_path`).

---

## 5. Peta Jalan Implementasi Bertahap (Siap Dikerjakan per Blok setelah Disepakati)

Semua fase di bawah berdiri di atas **Blok 1 (`7f85bed`)** yang sudah berjalan dan tidak memecah kontrak `rig-film.json` / `cutout-rig.json` yang sudah ada:

1. **Fase A — `warp25d.rs` (Rigid MLS Pin Warp untuk Cut-Out PNG):**
   - Dampak paling terasa secepat mungkin pada pipeline cut-out Blok 1 yang sudah jadi! Potongan rambut, syal, rok, atau jubah PNG langsung bisa melambai/melengkung natural lewat animasi pin MLS tanpa perlu memotong ulang gambar.
2. **Fase B — `custom_skeleton.rs` + `auto_weight.rs` (Graf Tulang Kustom & Auto-Skinning):**
   - Membuka kemampuan karakter berekor, bersayap, bertelinga panjang, jubah berantai, maupun rig non-humanoid (kucing/slime/mecha), otomatis dengan bobot `1/d^4` dan *silhouette heat* -> langsung masuk ke DQS `skin25d.rs`.
3. **Fase C — `vector2d.rs` + `sculpt25d.rs` (`tube_lathe`, `extrude`, `auto_unwrap`):**
   - Memberikan kemampuan "menggambar" karakter/properti orisinal murni dari JSON arsitektural (tanpa perlu memanggil API `generate_image` eksternal sama sekali untuk bentuk prosedural/vektor!).
4. **Fase D — `silhouette_qa.rs` + Integrasi `rig_studio` (`blueprint_build` / `compare_silhouette` / `dry_run`):**
   - Menyempurnakan *self-correction loop* otomatis: LLM menggambar dari gambar referensi -> `compare_silhouette` mengukur kemiripan bentuk -> LLM menyempurnakan proporsi/pin -> `render` MP4.

---

## 6. Poin Keputusan untuk Diskusi

1. **Urutan prioritas:** Apakah setuju mulai dari **Fase A (`warp25d.rs` Rigid MLS untuk melenturkan rambut/jubah/ekor cut-out)** lalu **Fase B (`custom_skeleton.rs` + `auto_weight.rs`)**, atau ingin langsung lompat ke **Fase C (`vector2d.rs` & `sculpt25d.rs`)** supaya LLM bisa langsung menggambar objek baru dari JSON?
2. **Format gambar LLM untuk `vector2d`:** Apakah LLM lebih baik mengirim **titik poligon/garis sederhana** yang otomatis dihaluskan Rust (`strokePoints` + `"smooth": true`, gaya AniCraft `fit.rs`), atau ingin juga mendukung **SVG path `d` ringkas** (atau keduanya)?
3. **Kesesuaian desain skema:** Apakah struktur JSON arsitek (`skeleton.base` + `chains` + `parts` + `warpOverrides`) pada §3 sudah terasa cukup sederhana untuk dipakai LLM sekaligus fleksibel seperti node/modifier Blender?
