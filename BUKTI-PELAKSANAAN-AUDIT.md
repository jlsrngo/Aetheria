# Bukti Pelaksanaan Perbaikan Audit — HEAD `7d53063`/`828d8a9`

Dokumen bukti pengerjaan temuan dari:
`AUDIT-MENYELURUH-HEAD-7d53063-vs-BLENDER-065ab41f.md`,
`AUDIT-DAN-ROADMAP-GEOMETRY-100.md`, dan
`ADDENDUM-AUDIT-GEOMETRY-UV-HEAD-7d530639.md`.

Aturan kerja per item: implementasi → test item tersebut (`cargo test -p <crate>`) →
commit hanya file item itu → push `origin main` → lanjut item berikutnya.
Perubahan working-tree milik sesi/agent lain (motion/scene-core saat sesi ini berjalan)
**tidak** ikut ter-commit (pathspec eksplisit per batch).

---

## B1 — ImportVdb: format kustom dinyatakan jujur (bukan OpenVDB)

- **Temuan:** `parse_vdb_bytes`/`encode_vdb_sparse` memakai format biner buatan sendiri
  (magic `" VDB\0\0\0\0"` + versi 224 palsu) tetapi komentar mengklaim
  "OpenVDB-compatible"; file `.vdb` OpenVDB asli selalu ditolak.
- **Perubahan:**
  - `core/geometry/src/nodes/io_formats.rs` — komentar encode/decode diperbaiki
    (bukan OpenVDB, tidak ada layout header/tree/Blosc OpenVDB); pesan error decode
    kini eksplisit: *"real OpenVDB .vdb files are not supported by this parser"*.
  - `core/geometry/src/nodes/graph.rs` (`ImportVdb`) — doc varian diperbaiki,
    nama varian dipertahankan demi kompatibilitas graf tersimpan (serde).
  - `core/geometry/src/nodes/tests/geonodes_parity.rs` — asersi baru: byte dengan
    header versi OpenVDB asli (u32 224) ditolak dengan pesan mengandung
    "OpenVDB" + "not supported".
- **Batas jujur:** reader OpenVDB asli (header + GridDescriptor + internal/leaf
  tree + dekompresi Blosc/Zlib) adalah pekerjaan besar tersendiri dan **belum**
  dikerjakan; statusnya dicatat di sini sebagai sisa terbuka, bukan diklaim selesai.
- **Verifikasi:** `cargo test -p geometry --lib geonode_sparse_volume_vdb_spz_and_xpbd_parity`
  → **1 passed** (compile penuh lib test 6m24s karena cache dingin pasca-perubahan
  header modul; hasil akhir `ok`).
