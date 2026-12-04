# Fase 3 — Universal Construction IR & Routing 100% Melalui Forma

## 1. Universal Construction IR

Seluruh workflow aset AI (karakter, kendaraan, bangunan, furnitur, objek mekanikal, env) berbagi **satu Construction IR JSON** terstruktur yang independen kategori aset — LLM menghasilkan JSON IR terstruktur, bukan source code bebas atau array mesh raksasa.

Kebutuhan khusus karakter (bone binding, simetri tubuh, batas proporsi, cloth layer) direpresentasikan melalui **component metadata, constraints, dan domain semantics**, bukan format geometri terpisah.

### Field Wajib Construction IR

- Asset identity.
- Components & Component hierarchy.
- Geometry operations (dapat dieksekusi langsung melalui Forma).
- Dimensions & Transforms.
- Spatial relationships & Attachments.
- Materials.
- Constraints & Dependencies.
- Validation requirements.
- Repair instructions.

---

## 2. Forma Sebagai Single Geometry Engine

Seluruh konstruksi geometri berikut wajib dirutekan ke kernel **Forma**:

- Primitives, organic body components, hair geometry, clothing, accessories.
- Hard-surface objects, mechanical parts, buildings, vehicles, environmental assets.
- Component assembly, booleans, extrusion, lofting, sweeping, beveling, subdivision, & supported deformation.

### Protokol Jika Ada Operasi Geometri Yang Kurang

1. Periksa source code Forma (`crates/forma-core`, `crates/forma-lang`).
2. Cek apakah kemampuan sudah tersedia di modul/submodul Forma lain.
3. Integrasikan atau implementasikan operasi reusable di layer kernel/adapter Forma (`forma-core` / `forma_bridge.rs`).
4. Tambahkan unit & integration tests.
5. Ekspos melalui Universal Construction IR.

> Dilarang membuat geometry engine kedua khusus karakter.
