# FASE 2 — Pre-Produksi & Orkestrasi AI Chat (+ Dua Pool Model)

> **Rujukan Visi:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md` §2, §3A (Pre-Production), & §4 (AI Production Orchestration)](AETHERIA-FINAL-PROJECT-VISION.md#4-ai-production-orchestration)
> **Ketergantungan:** Fase 1 (kontrak data `FilmProject`/`StoryScreenplay`/`Scene`/`Shot`); terhubung dengan `chickxel-extension/FASE-1` (konteks), `FASE-2` (skill/tool), & `FASE-3` (planner/DAG).
> **Status awal:** ~35% — AI Chat, manajemen model pool (`provider/cloud_manager.rs`), role profiles (`tool/profiles.rs`), dan `storyboard_planner.rs` sudah aktif, namun belum terhubung ke alur *Idea → Story → Screenplay → Scene Breakdown → Shot Breakdown → Storyboard* serta belum memisahkan orkestrasi kreatif (*direct-response pool*) vs eksekusi terstruktur (*tool-calling pool*) pada level produksi film.

---

## 1. Tujuan & Definisi Selesai

Menjadikan **AI Chat yang sudah ada** sebagai pusat kendali kreatif produksi film tanpa menulis ulang sistem chat maupun UI workstation, dengan pembagian tanggung jawab eksplisit antara:
- **Direct-Response Model Pool:** eksplorasi ide, pengembangan cerita, penulisan skenario/dialog, arahan penyutradaraan, dan diskusi kreatif cepat bersama user.
- **Tool-Calling Model Pool:** menerjemahkan rencana kreatif yang disetujui menjadi operasi tool deterministik ke schema Fase 1 (`story/screenplay.json`, `assets/bible.json`, `scenes/*.json`, `shots/*.json`, serta delegasi ke sub-agen rig/audio/motion).

**Definisi selesai:** User dapat mendeskripsikan ide film di AI Chat, meninjau & merevisi dokumen pra-produksi (*Story, Screenplay, Characters, Locations, Scene & Shot Breakdown, Camera & Audio plan*), lalu menginstruksikan agen untuk membentuk struktur proyek nyata di `<workspace>/projects/<slug>/` dengan state yang tersinkron ke konteks proyek aktif.

---

## 2. Ruang Lingkup

### In scope
- **Project Context Injection (`§4`):** Menyuntikkan ringkasan terstruktur proyek film aktif (struktur scene/shot, daftar karakter & aset, screenplay summary, timeline state, error/warning aktif) ke `session/agent_turn/context.rs` / `dynamic_context.rs` bersama kontrak `chickxel-extension/FASE-1`.
- **Dual Model Pool Routing Policy:** Mengaudit & memperjelas peran antara `direct-response` vs `tool-calling` pool di `provider/` + `session/agent_turn/` agar ideation/narasi tidak memboroskan loop tool, sedangkan mutasi dokumen film/aset selalu lewat `tool-calling` tervalidasi.
- **Pre-Production Tools & Profiles (`§3A`):**
  - Tool terstruktur (atau perluasan `storyboard_planner.rs` / `film_scaffold.rs` / `rig_blueprint_cmds.rs`) untuk membuat & memperbarui:
    - Story & treatment (`genre`, tone, visual style, palette, pacing).
    - Screenplay & dialogue lines per scene/character (termasuk tag emosi suara yang kompatibel dengan `film_audio`).
    - Character & location specs awal (`assets/bible.json`).
    - Scene & shot breakdown (`cameraFraming`, `cameraMovement`, target durasi, kebutuhan audio/BGM/SFX).
    - Storyboard frames / draft preview ringkas per shot.
- **Re-use Planning (`§4`):** Sebelum membuat karakter/aset/scene baru, planner wajib memeriksa aset yang sudah terdaftar di `assets/bible.json` agar tidak menduplikasi.

### Out of scope
- Mengganti arsitektur dasar chat frontend (`WorkstationRightChat.tsx`) atau protokol SSE session.
- Eksekusi animasi detail & rendering final (Fase 4 & 6).

---

## 3. Peta File Aetheria yang Disentuh

| Layer | File Kunci | Perubahan Terarah |
|---|---|---|
| Provider & Model Pools | `core/aetheria-engine/src/provider/{cloud_manager,catalog,config}.rs`, `session/model.rs` | Role/pool selector policy & fallback eksplisit antar-pool |
| Agent Turn & Context | `core/aetheria-engine/src/session/agent_turn/{context,dynamic_context,runner,subagent}.rs` | Injeksi ringkasan `FilmProject` + status dokumen pra-produksi + fase aktif |
| Tooling & Profiles | `core/aetheria-engine/src/tool/{storyboard,storyboard_planner,film_scaffold,profiles,catalog}.rs` | Tambah/perluas tool pra-produksi (`film_preproduction` / `shot_planner`) + profil peran (`Director` / `Writer` / `SceneAuthor`) |
| Skills Pra-Produksi | `.aetheria/skills/` (skill baru khusus film pre-production jika perlu) | Panduan prompt sinematografi, kontinuitas skrip, dan kontrak `§2 LLM = WHAT, Aetheria = HOW` |
| Frontend Chat / Inspector | `apps/src/components/workstation/chat/` (hanya display ringan bila ada artifact/plan baru) | Tampilkan ringkasan dokumen pre-produksi/shot card bila diperlukan, memakai token desain `UI-AND-SKILLS.md` |

---

## 4. Desain Alur Produksi AI (`§4` Vision)

```text
User Idea di AI Chat
   │
   ├─► [Direct-Response Pool] Klarifikasi premis, genre, gaya visual, draft cerita & dialog
   │
   └─► [User setuju / minta buat]
          │
          ▼
   [Tool-Calling Pool + Project Context Engine]
          ├─► Baca `assets/bible.json` & proyek aktif (cegah duplikasi aset/karakter)
          ├─► Tulis `story/screenplay.json` + update `assets/bible.json`
          ├─► Generate `scenes/<id>/scene.json` + `shots/<id>.json` + camera/audio cues
          └─► Siapkan task plan eksekusi aset → animasi → audio → timeline (Fase 3–6)
```

---

## 5. Deliverable & Acceptance Criteria

### Deliverable
1. Dokumentasi & implementasi policy dua pool model di `provider/` + `session/agent_turn/`.
2. Tool pra-produksi film tervalidasi terhadap schema Fase 1 & terdaftar di `tool/catalog.rs` + `tool/profiles.rs`.
3. Context builder proyek film di `session/agent_turn/` yang menyertakan struktur proyek, screenplay, karakter, aset, dan error aktif.
4. Tes integrasi alur `ide prompt -> screenplay + scene/shot JSON valid di workspace terisolasi`.

### Acceptance Criteria
1. Prompt ide film baru lewat harness menghasilkan `project.json`, `story/screenplay.json`, `assets/bible.json`, serta minimal 2 scene & 4 shot yang lolos validator Fase 1.
2. Revisi lokal (mis. "ubah lokasi Scene 2 menjadi malam hari dan tambah dialog karakter B") hanya memperbarui dokumen terkait **tanpa** menghapus scene/shot lain atau menduplikasi karakter yang sudah ada.
3. Permintaan diskusi/brainstorming murni memakai jalur direct-response tanpa memanggil tool mutasi disk yang tidak perlu.

---

## 6. Failure Cases & Pengujian

### Failure Cases
1. Model tool-calling menghasilkan `shot` dengan `characterId` yang belum didefinisikan di `bible.json` -> ditolak tool validator dengan pesan perbaikan terstruktur agar agent memperbaiki dalam turn berikutnya.
2. Konteks proyek film terlalu panjang untuk context window -> dirangkum deterministik per-scene + ringkasan aktif (`compaction.rs` tetap aman tanpa memotong ID kontrak).
3. Salah satu pool gagal / quota habis -> rotasi key / fallback terlaporkan jelas ke user (`session_error.rs`), tidak diam-diam gagal parsial.

### Rencana Pengujian
- Unit test Rust untuk tool pre-produksi, context serialization budget, dan pool selection logic.
- Tes skenario turn AI harness (dengan fixture respons deterministik/recorded atau live dev stack terpisah) memverifikasi output file JSON proyek & zero asset duplication.

---

## 7. Checklist Eksekusi

- [ ] Dokumentasikan perilaku aktual dual pool model dari hasil Fase 0.
- [ ] Tambah/sambungkan film project context builder ke `agent_turn/context.rs`.
- [ ] Implementasi tool pra-produksi (`screenplay`, `scene_breakdown`, `shot_breakdown`) yang menulis langsung ke kontrak Fase 1.
- [ ] Perbarui allowlist peran di `tool/profiles.rs` + test snapshot profil terkait.
- [ ] Uji jalur end-to-end pre-produksi + revisi parsial non-destruktif.
