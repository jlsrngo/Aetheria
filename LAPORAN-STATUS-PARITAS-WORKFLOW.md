# Laporan Status Paritas Blender — Workflow & Scene Assembly Pipeline

Tanggal mulai: 2026-12-13 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen spesifikasi: `DOKUMENTASI-WORKFLOW-SCENE-ASSEMBLY-PIPELINE-SETARA-BLENDER.md`
(kernel K-WF1–K-WF20). Indeks domain + aturan kerja: `LAPORAN-STATUS-PARITAS.md`.

Owner utama: `core/scene-core` (collections, view layers, linked datablocks,
library overrides, asset catalog, depsgraph DAG, previs/markers, animation
phases, lip-sync/bake, lookdev, crash-safe sequence pipeline, stamp, assembly,
CLI plan, interchange, persistence/undo, outliner model, production
orchestrator state machine) + `core/render-gpu`/`core/render-cpu` (light
linking/AOV consumers), `core/studio-host` (bridge), `core/llm-runtime`
(orchestrator tool), `apps/` (Outliner/Asset Browser/Render Queue UI).

Pola kerja (keputusan pemilik, sama seperti Compositing): satu kernel =
satu commit terverifikasi → push `origin/main`. Gate per push = test fokus
modul kernel; test crate penuh di akhir fase; `test:fast` 1× di akhir
kampanye. Deviasi dicatat jujur per kernel (parsial dinyatakan parsial).

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| K-WF1 collections + instancing + background set | File baru `core/scene-core/src/collection.rs`: `Collection{id,name,parent,children,objects,hide_viewport/select/render,instance_offset,instance_of,proxy_for_asset_id}` + `CollectionTree{collections,root_id,background_set_id,next_id}` dengan add/link/unlink, set flag hide, `set_instance`, `set_background_set`, `validate()` (integritas referensi + deteksi siklus parent/instance `[CHECK]`), `resolve_objects(mode)` (inheritansi hide per mode Viewport/Render/Select, ekspansi instancing zero-duplikasi dengan offset terakumulasi), `background_objects()` (root set mengabaikan hide_render sendiri, keturunan menghormati), `export_collection`/`import_collection` JSON subtree dengan id baru. Field `UnifiedScene.collections` (serde-default, kedua konstruktor diinisialisasi) | push ini |

| K-WF2 view layers + light linking | File baru `core/scene-core/src/viewlayer.rs`: `ViewLayer{name, layer_collections, material_override, cryptomatte, use_for_rendering}` dengan `LayerCollection{collection_id | entities, exclude, holdout, indirect_only, hide_viewport}`, migrasi `from_legacy_spec` dari `ViewLayerSpec` eksisting (holdout/indirect → layer collections, material override diteruskan), `CryptomatteFlags{object, material, asset, accurate}` (default object+material), `entity_primary_visible` (tree visibility ∧ bukan exclude/holdout/indirect; hide_viewport hanya mode Viewport), `LightLinkingSet{receivers, blockers}` dengan `light_affects` (blocker-Include menang, receiver kosong = semua terlit), helper scene `visible_entities`/`lit_entities`, field `UnifiedScene.light_linking`. Deviasi: indirect-only diperlakukan tak terlihat primer (pembedaan kontribusi indirect di jalur GPU menyusul seperti catatan ViewLayerSpec) | push ini |

| K-WF3 link/append/packed/master-local | Perluasan owner `linked_datablocks.rs`: `append_subtree` (transitif via field payload `"dependencies"`, deteksi siklus `[CHECK]` lewat tumpukan visiting, dedup per `(file,name)`, Append Reuse opsional), `insert_local` bersama (append lama kini menolak overwrite senyap), `relocate_source`/`remap_block` (pindah folder tanpa putus link), `link_relative` + `resolve_with_base` (path `//` relatif, semantik `USER_RELPATHS`), `make_local`/`make_local_all` (append + unlink), dan `PackedFile`: `pack_files`/`unpack_files` format `AETHPAK1` (LE count, path+size+FNV-1a64+data per berkas, verifikasi hash saat unpack) + `pack_linked_sources` (dedup file sumber store). Payload tetap JSON generik | push ini |

| K-WF4 library overrides hierarkis | File baru `core/scene-core/src/lib_override.rs`: `LibraryOverride{target_id, properties, auto_resync}` atas payload JSON linked datablocks dengan property-path dot-separated (hierarki collection→rig→pose→material sebagai path dalam), 8 op (`Noop/Replace/Add/Subtract/Multiply/InsertAfter/InsertBefore/Custom` — Custom dirutekan ke handler fungsi, tanpa handler = `[CHECK]`), 4 flag (`mandatory` path hilang `[CHECK]`, `locked` dilewati apply dan dipertahankan saat resync, `idpointer_match_reference`, `idpointer_item_use_id` insert berdasarkan field `"id"` elemen), aritmetika integer-preserving i64, `resync_override` (replay atas referensi baru, locked dari lokal dipertahankan, `auto_resync=false` = lokal utuh), `reset()`, dan `diff_override` (Replace per daun berbeda). Menggantikan peran `shallow_merge` untuk jalur override fitur | push ini |

| K-WF5 asset system + UUID catalogs | Perluasan owner `asset_library.rs`: `AssetCatalogTree` + parser `.cats` v1 (`UUID <uuid> | Path/Segments`, komentar `#`, parent dibangun dari prefix path, duplikat uuid/path `[CHECK]`), `assign_catalog_uuids` (prefix terpanjang), field entry baru (`catalog_uuid`, `author`, `license`, `preview_path`), `LibraryKind{All,LocalCurrentFile,Essentials,UserOnDisk,Remote}` pada `AssetLibrary.kind`, `AssetWeakReference` + `resolve_weak_reference` (id lalu UUID+nama), `AssetImportMode` + `effective_import_mode` (FollowPreferences→preference→Link), `rescan_fingerprints` (disk-hash service, daftar id berubah), dan `AssetShelf` (add tervalidasi + items ter-resolve melewati yang hilang). Deviasi: format `.cats` adalah varian Aetheria v1 terdokumentasi (bukan byte-format Blender), hashing FNV-1a (bukan SHA perpustakaan eksternal), thumbnail hanya jalur metadata | push ini |

| K-WF6 true depsgraph DAG + CoW | Perluasan owner `depsgraph.rs` (counter revisi lama tetap): `DepsGraph{nodes, relations}` dengan `DepsNode{id, component: Id/Time/Transform/Geometry/RigPose/Shading/Parameters/Sequencer/Compositor/Volume, entity_id}`, `evaluation_order` Kahn deterministik (rank komponen lalu id; siklus = `[CHECK]` bernama, bukan hang), `parallel_batches` per level topologi, `dependents_of` propagasi kotor hilir, builder `DepsGraph::build` untuk pipeline AllObjects/Collection (node grup collection menggating shading)/ViewLayer (filter include)/Compositor/Render (global sequencer→compositor), `filter_visible_entities` (sync visibilitas), dan `CowSnapshot<S>` copy-on-write (begin/read/peek_committed/commit writeback/rollback). `SceneDepsgraph` skalar lama tidak berubah | push ini |

| K-WF7 previs → hero swap | File baru `core/scene-core/src/previs.rs`: `mark_proxy_collection` (menulis `Collection.proxy_for_asset_id` dari K-WF1), `find_previs_proxies`, `plan_swap` (inspeksi tanpa mutasi), `execute_swap` — transform root proxy (`instance_offset`) pindah ke collection hero, objek proxy bermigrasi (dedup dalam hero), marker yang menyebut/memikat collection proxy (`name` mengandung id / `camera_id` sama) diarahkan ulang ke hero dan dihitung, penanda proxy dibersihkan; error `[CHECK]` untuk bukan-proxy/hero hilang. Kamera framing & timing dipertahankan karena marker+offset ikut berpindah | push ini |

| K-WF8 markers + kamera + switching | File baru `core/scene-core/src/timeline_markers.rs`: `TimelineMarkers` membungkus `motion::TimelineMarker` dengan 12 operasi (add dengan cek duplikat `(time,name)`, add-at-frame via fps, delete, delete-by-name, duplicate `" copy"`, move, rename, select-nearest setengah frame, bind-camera, link-to-scene via `MarkerEntry.scene_id`, listing terurut waktu, ekspor `to_motion_markers`) + `SceneCamera{id,name,focal_length_mm,sensor_width_mm,focus_distance_m,f_stop}` tervalidasi dengan `horizontal_fov_deg`, dan `active_camera_at` (`scene_camera_switch_update` deterministik: cut terakhir ≤ waktu, kamera tak dikenal `[CHECK]`) | push ini |

| K-WF9 fase animasi 3-tahap | File baru `core/scene-core/src/anim_phases.rs`: `AnimationPhase{Blocking,Splining,Polishing}` + gate transisi maju-saja `[CHECK]`, track skalar `ScalarKey{time_s,value,interp}` dengan `sample_track` (Constant tahan, Linear, Bezier=smoothstep hermite auto-clamped v1), konversi batch Constant↔Bezier, `phase_of_track` heuristik v1, keying sets bawaan (`Loc/Rot/Scale/LocRotScale/Available/WholeCharacter` dengan pemetaan kanal terdokumentasi) + aturan auto-keying, pose-slide ops atas `BoneKeyframe` (breakdowner terinterpolasi antar tetangga, push delta eksak, relax ke rata-rata tetangga, blend-to-neighbor, blend-to-rest, propagate), world-space copy/paste pose (Replace/Add), motion-path report + audit segmen rapat, dan `PoseBackupStack` LIFO. Evaluasi bone tetap milik rigging/motion | push ini |

| K-WF10 lip-sync otomatis + bake lock | File baru `core/scene-core/src/lipsync_bake.rs`: `parse_words_json` (array / `{words:[...]}` dengan validasi timing), `viseme_for_word` (phoneme eksplisit CMU-ish dipetakan ke `A|E|I|O|U|M|F`, fallback heuristik v1: onset bilabial→M, labiodental→F, vokal pertama→viseme, tanpa vokal→rest), `visemes_from_words` (entri per kata intensitas 1, `rest` untuk gap ≥0.25s, closure M 0.04s sebelum kata bilabial, antisipasi koartikulasi di tengah gap dengan intensitas parameter), blink deterministik seeded splitmix64 (interval 2.2–4.8s) + interval 0.12s, saccades mikro seeded, dan `BakeLock` (hash FNV-1a per frame, bundle `AETHBAKE1` terverifikasi hash saat unpack, `verify_frame` bukti determinisme lompat-frame, `missing_frames` daftar resume). Deviasi: viseme heuristik draf-pertama (bukan Rhubarb/phoneme penuh), bake menyimpan payload apa adanya dari provider (mesin sim tetap owner motion) | push ini |

| K-WF11 lookdev + AOV matrix | File baru `core/scene-core/src/lookdev.rs`: rig 3-point standar (`standard_three_point`: Key 1.0 hangat, Fill 0.4, Rim 0.8), spesifikasi bola kalibrasi chrome (metallic 1/roughness .05) + diffuse (0/.9), `per_shot_linking` (receiver Key+Rim dibatasi collection shot, Fill tak tertaut), `world_override_for_layer`, dan matriks AOV: `required_aovs_for_kinds`/`from_dag` (beauty selalu; defocus→depth, vector→vector, bokeh, cryptomatte, lens/movie distortion→distortion, displace→displacement), `check_aovs`, serta gate `validate_aov_gate` `[CHECK]` menyebut pass yang hilang sebelum submit | push ini |

| K-WF12 crash-safe sequence job | File baru `core/scene-core/src/sequence_job.rs` + ekstraksi `video_export::write_image_file` publik: `RenderJobManifest{job_id, frame_start..=end@step, camera, engine, format, frames: status}` (Pending/Placeholder/Rendering/Done/Failed, `remaining_frames` = resume list), `run_sequence_job` generik atas provider closure: `no_overwrite` melewati berkas valid (ukuran > 0 + cek header PNG/EXR/DPX), `placeholders` menyentuh file kunci kosong (`R_TOUCH`, tak pernah truncate) lalu menulis `.tmp` (`.tmp` disisip sebelum ekstensi agar writer sniffing tetap benar) dan rename atomik, kegagalan provider menandai Failed + membersihkan placeholder kosong sendiri + lanjut, manifest `render_job.json` ditulis atomik ulang setelah SETIAP frame (crash-safe, `load_manifest` untuk resume) | push ini |

| K-WF13 burn-in/metadata stamp | File baru `core/scene-core/src/stamp.rs`: 17 flag `StampFlag` (urutan kanonis Blender) dengan meta-flag `All` + `HideLabels`, `StampSettings`/`StampContext`, `build_stamp_lines` (15 baris nilai berlabel atau telanjang saat HideLabels; NOTE hanya bila tak kosong; nilai kosong dilewati), CRC32 PNG standar, `embed_png_text` (sisip chunk `tEXt` sebelum IEND dengan validasi struktur chunk `[CHECK]`) dan `stamp_png_file` in-place. Deviasi: jalur metadata chunk (sesuai "dan/atau" pada spesifikasi) — overlay piksel burn-in belum digambar | push ini |

| K-WF14 assembly pipeline | File baru `core/scene-core/src/assembly.rs` (+ `compositor::dag::load_image_file` kini `pub(crate)` untuk loader EXR bersama): `list_sequence_frames` (parse nomor frame dari nama berkas, urut, kosong `[CHECK]`), `load_sequence_frame` (PNG via crate `image` → RGBA32F, EXR via DAG loader), `build_vse_stack` (run berkelompokkan strip Image per rentang berurutan, ternormalisasi mulai 0), dan `assemble_master_video` — baca sequence dari disk → DAG opsional per frame (`evaluate_final_image` CPU) → pipe rawvideo ke FFmpeg dengan `MasteringSettings` (ekstensi wajib cocok container, audio AAC/Opus seperti exporter 3D) **tanpa cap 120 detik** (jumlah frame dari sequence). Tanpa re-render 3D | push ini |

| K-WF15 headless CLI render batch | File baru `core/scene-core/src/cli_render.rs`: parser penuh semantik flag Blender (`-b/-S/-s/-e/-j/-f/-a/-o/-E/-F/-x/-t`, `--no-overwrite`, `--placeholders`, `--disable-liboverride-auto-resync`, bentuk `--flag=value`, flag tak dikenal `[CHECK]`), validasi kombinasi (jump > 0, range tak terbalik, `-f`⊥`-a`, engine WGPU/EEVEE/CYCLES), `frame_list` stepped, `output_path_for` ekspansi `######` + ekstensi format, JSONL plan/frame/finished + kode keluar 0/1/2, dan `execute_plan_with_provider` generik. Binary `aetheria-engine` (`core/studio-host/src/main.rs`): mode `-b/--background` mengumpulkan flag render, memvalidasi plan (gagal = exit 2) dan mencetak baris JSONL plan sebelum server headless berjalan — rendering frame berjalan lewat API render HTTP/proses yang sama. Deviasi: tidak ada pemuat berkas-scene langsung di binary (registry scene dibangun via API Studio); provider idle di library untuk embedder | push ini |

| K-WF16 interchange I/O + round-trip | File baru `core/scene-core/src/interchange.rs`: OTIO subset (`export_strip_stack_to_otio` Timeline.1/Track.1/Clip.2 dengan source_range detik + metadata aetheria stripId/kind/channel; `import_otio_to_strip_stack` toleran wrapper Stack dan frame-exact), skeleton glTF 2.0 level-scene (`export_scene_gltf_json` node hierarki dari parent entity + translation pusat bounds; `parse_scene_gltf_json` validasi versi), dan `SceneInterchange` bundle round-trip (collections K-WF1 + entity parents + StripStack dalam satu JSON). Deviasi terdokumentasi: USD/Hydra + FBX ditunda (tak ada dependensi runtime di workspace; Alembic/PLY/SPZ/OBJ/STL tetap owner geometry, glTF mesh tetap `bridges/glb_reader` + export geometry), GP IO via payload JSON generik K-WF3, CollectionImport/Export sudah K-WF1 | push ini |

| K-WF17 persistence + migrator + autosave + undo | File baru `core/scene-core/src/persistence.rs`: `CURRENT_SCHEMA_VERSION = 3` + `migrate_document` deterministik (versi hilang = v1; v1→v2 menambah `entityParents`, v2→v3 menambah `stripStack` default; versi masa depan `[CHECK]`), autosave berotasi (`<ws>/autosave/<slug>.json` + `.bakN`, atomik tmp+rename, slug tervalidasi anti-traversal) dengan `load_autosave` crash-recovery (current → backup terbaru, ter-migrasi saat muat), path relatif `//` (`to_relative_path`/`from_relative_path`, escape `[CHECK]`), dan `UndoStack<T>` generik (push mengosongkan redo, eviksi kapasitas, undo/redo simetris) | push ini |

| K-WF18 outliner model 7-mode | File baru `core/scene-core/src/outliner.rs` (+ field `UnifiedScene.view_layers_full` untuk layer K-WF2 penuh, accessor `LinkedBlockStore.blocks()`): `build_outliner(mode, scene, library, linked, overrides, strip_stack, referenced)` menghasilkan pohon `OutlinerNode{id,label,kind,badges,children}` untuk mode ViewLayer (layer collections K-WF2/legacy spec dengan badge exclude/holdout/indirect/hide-viewport + grup Lights receiver dari light linking), Scenes (hutan parent entity), DataApi (asset per tipe), Libraries (library + sumber linked dengan badge relative/override), OrphanedData (+ `purge_unused` Purge Unused), LibraryOverrides (target→properti dengan badge op/locked/mandatory), VideoSequencer (lane channel menurun + badge strip). `flatten_visible` memproyeksikan baris ter-collapse untuk UI K-WF20 | push ini |

| K-WF19 orchestrator LLM 9-tahap | File baru `core/llm-runtime/src/tool/production_pipeline.rs` (terdaftar di katalog + dispatcher `production_orchestrator`): state machine `ProductionPipeline` atas `ProductionStage::{PrevisBlocking, Construction, Rigging, AnimationBlocking, LayoutHeroSwap, AnimationPolish, LookdevLighting, SequenceRender, AssemblyExport}` dengan status Pending/InProgress/GatePassed/Locked, transisi berurutan ketat (di luar urutan `[CHECK]`), dan `[CHECK]` stage-gates fail-closed atas `StageGateContext` eksplisit (previs → UV+material → rig-lint+zero-orphan → anim blocking → hero swap → polishing+words+bake → AOV → sequence 100% → assembly), serialisasi penuh untuk resumable turns (`resumable` di balikan tool), aksi `status|complete_stage|reset` | push ini |

| K-WF20 UI Studio | Mengikuti pola panel yang ada (`*Math.ts` murni + test vitest + presenter `memo`): `outlinerPanelMath.ts` (7 mode, flatten/collapse cermin Rust, filter pencarian dengan ancestor, matriks light-linking per collection×light cermin aturan `light_affects`), `renderQueueMath.ts` (progres manifest K-WF12, frame resume berikutnya, baris terurut), `previsSwapMath.ts` (gate kesiapan swap + teks langkah transfer), presenter `OutlinerPanel.tsx` (tab mode, filter, pohon collapse, tabel matriks linking) dan `PrevisSwapPanel.tsx` (pilih proxy/hero, pratinjau langkah, eksekusi via callback, laporan hasil). Panel queue media lama (`RenderQueuePanel`) tidak diubah; monitor sequence memakai math baru. **K-WF20 dinyatakan selesai — seluruh kernel Workflow K-WF1–K-WF20 selesai** | push ini |

Verifikasi K-WF20: `npx vitest run` (outlinerPanelMath + renderQueueMath +
previsSwapMath di `apps/`) → 8 passed; `tsc --noEmit` tanpa error di
file baru.

Verifikasi K-WF19: `cargo test -p llm-runtime --lib production_pipeline` → 3 passed
(semua gate gagal-tutup tanpa bukti, jalan lengkap 9 tahap dengan
evidence bertahap, locked ditolak, parse `s3`/nama, tool
status→complete→resume dari state terserialisasi).

Verifikasi K-WF18: `cargo test -p scene-core --lib outliner` → 2 passed
(pohon Scenes/ViewLayer dengan badge holdout+receiver, orphan purge
hanya tak-terreferensi, pohon override locked, lane sequencer
[CH3,CH1], flatten+collapse).

Verifikasi K-WF17: `cargo test -p scene-core --lib persistence` → 3 passed
(rantai migrasi v1→v3 + penolakan v99, rotasi autosave 3 simpan +
recovery saat current hilang + migrasi saat muat, path `//`
round-trip, undo eviksi kapasitas 2).

Verifikasi K-WF16: `cargo test -p scene-core --lib interchange` → 2 passed
(OTIO round-trip frame-exact 0..24/12..36 + channel, glTF roots/children/
translation + versi 1.0 `[CHECK]`, bundle scene round-trip utuh).

Verifikasi K-WF15: `cargo test -p scene-core --lib cli_render` → 3 passed
(parse lengkap 20 frame step 5 + ekspansi path `frame_000007.png16`,
8 kelas error validasi, executor JSONL + exit codes);
`cargo check -p studio-host --bin aetheria-engine` bersih.

Verifikasi K-WF14: `cargo test -p scene-core --lib assembly` → 3 passed
(listing 5 frame + 2 run VSE 0..2/4..5; assembly end-to-end nyata:
3 PNG16 → master.mp4 libx264 >1000 byte, mismatch ekstensi `[CHECK]`).

Verifikasi K-WF13: `cargo test -p scene-core --lib stamp` → 2 passed
(vektor CRC32 `123456789`, 15 baris All eksak urut, HideLabels,
embed tEXt pada PNG16 nyata terbaca balik oleh crate `image`).

Verifikasi K-WF12: `cargo test -p scene-core --lib sequence_job` → 3 passed
(manifest range/step/resume, job penuh: frame1 valid di-skip tanpa
provider, frame2 gagal→placeholder bersih→pass kedua selesai,
frame3 ter-render; header-check PNG/EXR/DPX + touch tak-truncate).

Verifikasi K-WF11: `cargo test -p scene-core --lib lookdev` → 3 passed
(rig/sphere nilai eksak, linking per-shot 2 receiver, mapping AOV +
gate beauty).

Verifikasi K-WF10: `cargo test -p scene-core --lib lipsync_bake` → 3 passed
(pemetaan viseme + track hello/moon/fish dengan rest 0.4,
koartikulasi 0.7@0.5, closure 0.96; blink deterministik per-seed;
bake round-trip byte + korup hash `[CHECK]` + resume [1,3]).

Verifikasi K-WF9: `cargo test -p scene-core --lib anim_phases` → 3 passed
(sampling constant/linear/bezier titik-tengah eksak + konversi fase,
breakdown/push/relax/blend/propagate nilai eksak, clipboard
replace/add, motion path total 7.0 + segmen rapat, backup stack).

Verifikasi K-WF8: `cargo test -p scene-core --lib timeline_markers` → 2 passed
(12 operasi marker + switching camA@1s/camB@2s deterministik, FOV
35mm≈54.43°, kamera hantu `[CHECK]`).

Verifikasi K-WF7: `cargo test -p scene-core --lib previs` → 2 passed
(swap penuh: offset [1,2,3] + 2 objek + 2 marker berpindah, proxy
kosong/tak bertanda, swap kedua `[CHECK]`; jalur error).

Verifikasi K-WF6: `cargo test -p scene-core --lib depsgraph` → 4 passed
(2 lama + urutan Kahn/batch `[[a,d],[b],[c]]`/propagasi, siklus
`[CHECK]`, builder Render/ViewLayer/Collection dengan posisi
node eksak, filter visibilitas, isolasi CoW rollback/commit).

Verifikasi K-WF5: `cargo test -p scene-core --lib asset_library` → 3 passed
(2 lama + parse `.cats` 3 node dengan parent chain, assign UUID prefix
terpanjang, weak-ref fallback UUID+nama pasca-rename id, import-mode
resolution, shelf skip-missing, rescan mendeteksi perubahan konten).

Verifikasi K-WF4: `cargo test -p scene-core --lib lib_override` → 3 passed
(kedelapan op analitis `((10+5)-3)*2=24`, insert array, custom handler
101, mandatory/locked/idpointer, resync locked-preserved + diff
round-trip).

Verifikasi K-WF3: `cargo test -p scene-core --lib linked_datablocks` → 4 passed
(2 lama + subtree 3 blok unik dengan dedup Base, reuse, konflik/no-reuse
`[CHECK]`, siklus LoopA↔LoopB `[CHECK]`, relocate 2 blok + remap,
make-local/all; path `//` join basis, bundle round-trip + korup
hash `[CHECK]`, pack_linked_sources dedup).

Verifikasi K-WF2: `cargo test -p scene-core --lib viewlayer` → 3 passed
(exclude collection + holdout entitas, hide_viewport hanya Viewport,
migrasi legacy spec, receiver/blocker/exclude light linking).

Verifikasi K-WF1: `cargo test -p scene-core --lib collection` → 4 passed
(inheritansi hide per mode, instancing offset+[10,0,0] + background set,
siklus parent/instance + duplikat link `[CHECK]`, export/import round-trip
+ serde round-trip).

## Belum dikerjakan (antrean sesuai dokumen spesifikasi)

1. **Workflow selesai (K-WF1–K-WF20).** Gate akhir kampanye:
   `cargo check --workspace --tests` **lulus** pada tree bersih
   (setelah commit `fa53d4cd` + commit geometry agent lain
   `dc4e5e65`/`dd690806`, 9m22s). `npm run test:fast` dijalankan
   sesuai pola (termasuk satu kali `--allow-dirty`) tetapi **gagal
   selesai di kompilasi `geometry`** karena agent geometry lain
   sedang aktif mengubah tree yang sama secara bersamaan
   (refactor GeoNodes/bevel/deform; error hanya di
   `core/geometry`, tidak ada error di crate hasil kernel ini) —
   gate penuh harus diulang sekali di tree yang benar-benar beku
   setelah pekerjaan geometry selesai. Semua test fokus per-kernel
   kernel ini hijau pada commit masing-masing.
   asset catalog, depsgraph DAG, previs swap, markers/kamera, fase animasi,
   lip-sync/bake, lookdev AOV, crash-safe sequence, stamp, assembly,
   CLI headless, interchange, persistence/undo, outliner, orchestrator LLM,
   UI Studio).
