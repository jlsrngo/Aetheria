//! OpenUSD ZIP bundle (.usdz) exporter.
use super::usda::export_usda;
use crate::io::prelude::*;

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

/// Package entries into a Pixar/Apple USDZ-compliant uncompressed ZIP (`STORE`, method 0) where
/// every entry's payload byte offset is strictly aligned to a 64-byte boundary using the `0x1986`
/// extra-field alignment header.
fn pack_usdz_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let total_payload: usize = entries.iter().map(|(_, d)| d.len()).sum();
    let mut out = Vec::with_capacity(total_payload + entries.len() * 256 + 64);

    struct CdEntry<'a> {
        name: &'a str,
        crc: u32,
        size: u32,
        local_offset: u32,
    }
    let mut cd_entries: Vec<CdEntry<'_>> = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let local_offset = out.len();
        let name_bytes = name.as_bytes();
        let base = local_offset + 30 + name_bytes.len();
        let rem = base % 64;
        let extra_len = if rem == 0 {
            0usize
        } else if 64 - rem >= 4 {
            64 - rem
        } else {
            64 - rem + 64
        };
        let crc = crc32_ieee(data);
        let size = data.len() as u32;

        // Local File Header (30 bytes + name + extra)
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes()); // signature
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // compression method: STORE (0)
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes()); // compressed size
        out.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&(extra_len as u16).to_le_bytes());
        out.extend_from_slice(name_bytes);
        if extra_len >= 4 {
            out.extend_from_slice(&0x1986u16.to_le_bytes()); // USDZ 64-byte alignment extra tag
            out.extend_from_slice(&((extra_len - 4) as u16).to_le_bytes());
            out.resize(out.len() + (extra_len - 4), 0);
        }
        debug_assert_eq!(out.len() % 64, 0, "USDZ payload must be 64-byte aligned");
        out.extend_from_slice(data);

        cd_entries.push(CdEntry {
            name,
            crc,
            size,
            local_offset: local_offset as u32,
        });
    }

    let cd_start = out.len();
    for e in &cd_entries {
        let nb = e.name.as_bytes();
        out.extend_from_slice(&0x0201_4B50u32.to_le_bytes()); // Central Directory Header
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // STORE
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&e.crc.to_le_bytes());
        out.extend_from_slice(&e.size.to_le_bytes());
        out.extend_from_slice(&e.size.to_le_bytes());
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk start
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&e.local_offset.to_le_bytes());
        out.extend_from_slice(nb);
    }
    let cd_size = out.len() - cd_start;

    // End of Central Directory Record (22 bytes)
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk num
    out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    out.extend_from_slice(&(cd_entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(cd_entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(cd_size as u32).to_le_bytes());
    out.extend_from_slice(&(cd_start as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out
}

/// Export a pure-Rust zero-dependency `.usdz` bundle (64-byte-aligned uncompressed ZIP)
/// containing `asset.usda` (`UsdPreviewSurface` + `PhysicsMassAPI` + `PhysicsCollisionAPI` hulls)
/// and embedded baked Normal / ORM / AO / Albedo PNG textures for Apple Quick Look, RealityKit,
/// VisionOS, and NVIDIA Omniverse / Isaac Sim.
pub fn export_usdz(asset: &AssetState, meters_per_unit: f64) -> Vec<u8> {
    let mut usda = export_usda(asset, meters_per_unit);
    let mut tex_entries: Vec<(&str, &[u8])> = Vec::new();

    if let (Some(ref br), true) = (&asset.bake_report, asset.mesh.has_uvs()) {
        tex_entries.push(("textures/normal.png", br.normal_png.as_slice()));
        let has_orm = br.orm_png.is_some();
        if let Some(ref orm) = br.orm_png {
            tex_entries.push(("textures/orm.png", orm.as_slice()));
        } else {
            tex_entries.push(("textures/ao.png", br.ao_png.as_slice()));
        }
        let has_alb = br.albedo_png.is_some();
        if let Some(ref alb) = br.albedo_png {
            tex_entries.push(("textures/albedo.png", alb.as_slice()));
        }

        let primary_mat = asset
            .mesh
            .materials
            .first()
            .or_else(|| asset.high_mesh.as_deref().and_then(|h| h.materials.first()))
            .cloned()
            .unwrap_or_default();

        let mut mat_block = String::new();
        mat_block.push_str("\n    def Scope \"BakedMaterials\"\n    {\n");
        mat_block.push_str("        def Material \"BakedPBR\"\n        {\n");
        mat_block.push_str("            token outputs:surface.connect = </Asset/BakedMaterials/BakedPBR/PBRShader.outputs:surface>\n");
        mat_block.push_str("            def Shader \"PrimvarReader\"\n            {\n");
        mat_block.push_str("                uniform token info:id = \"UsdPrimvarReader_float2\"\n");
        mat_block.push_str("                token inputs:varname = \"st\"\n");
        mat_block.push_str("                float2 outputs:result\n");
        mat_block.push_str("            }\n");
        mat_block.push_str("            def Shader \"NormalTex\"\n            {\n");
        mat_block.push_str("                uniform token info:id = \"UsdUVTexture\"\n");
        mat_block.push_str("                asset inputs:file = @textures/normal.png@\n");
        mat_block.push_str("                float2 inputs:st.connect = </Asset/BakedMaterials/BakedPBR/PrimvarReader.outputs:result>\n");
        mat_block.push_str("                float4 inputs:scale = (2, 2, 2, 2)\n");
        mat_block.push_str("                float4 inputs:bias = (-1, -1, -1, -1)\n");
        mat_block.push_str("                token inputs:sourceColorSpace = \"raw\"\n");
        mat_block.push_str("                float3 outputs:rgb\n");
        mat_block.push_str("            }\n");
        if has_orm {
            mat_block.push_str("            def Shader \"OrmTex\"\n            {\n");
            mat_block.push_str("                uniform token info:id = \"UsdUVTexture\"\n");
            mat_block.push_str("                asset inputs:file = @textures/orm.png@\n");
            mat_block.push_str("                float2 inputs:st.connect = </Asset/BakedMaterials/BakedPBR/PrimvarReader.outputs:result>\n");
            mat_block.push_str("                token inputs:sourceColorSpace = \"raw\"\n");
            mat_block.push_str("                float outputs:r\n");
            mat_block.push_str("                float outputs:g\n");
            mat_block.push_str("                float outputs:b\n");
            mat_block.push_str("            }\n");
        } else {
            mat_block.push_str("            def Shader \"AoTex\"\n            {\n");
            mat_block.push_str("                uniform token info:id = \"UsdUVTexture\"\n");
            mat_block.push_str("                asset inputs:file = @textures/ao.png@\n");
            mat_block.push_str("                float2 inputs:st.connect = </Asset/BakedMaterials/BakedPBR/PrimvarReader.outputs:result>\n");
            mat_block.push_str("                token inputs:sourceColorSpace = \"raw\"\n");
            mat_block.push_str("                float outputs:r\n");
            mat_block.push_str("            }\n");
        }
        if has_alb {
            mat_block.push_str("            def Shader \"AlbedoTex\"\n            {\n");
            mat_block.push_str("                uniform token info:id = \"UsdUVTexture\"\n");
            mat_block.push_str("                asset inputs:file = @textures/albedo.png@\n");
            mat_block.push_str("                float2 inputs:st.connect = </Asset/BakedMaterials/BakedPBR/PrimvarReader.outputs:result>\n");
            mat_block.push_str("                token inputs:sourceColorSpace = \"sRGB\"\n");
            mat_block.push_str("                float3 outputs:rgb\n");
            mat_block.push_str("            }\n");
        }
        mat_block.push_str("            def Shader \"PBRShader\"\n            {\n");
        mat_block.push_str("                uniform token info:id = \"UsdPreviewSurface\"\n");
        if has_alb {
            mat_block.push_str("                color3f inputs:diffuseColor.connect = </Asset/BakedMaterials/BakedPBR/AlbedoTex.outputs:rgb>\n");
        } else {
            let _ = writeln!(
                mat_block,
                "                color3f inputs:diffuseColor = ({:.4}, {:.4}, {:.4})",
                primary_mat.base_color[0], primary_mat.base_color[1], primary_mat.base_color[2]
            );
        }
        mat_block.push_str("                normal3f inputs:normal.connect = </Asset/BakedMaterials/BakedPBR/NormalTex.outputs:rgb>\n");
        if has_orm {
            mat_block.push_str("                float inputs:occlusion.connect = </Asset/BakedMaterials/BakedPBR/OrmTex.outputs:r>\n");
            mat_block.push_str("                float inputs:roughness.connect = </Asset/BakedMaterials/BakedPBR/OrmTex.outputs:g>\n");
            mat_block.push_str("                float inputs:metallic.connect = </Asset/BakedMaterials/BakedPBR/OrmTex.outputs:b>\n");
        } else {
            mat_block.push_str("                float inputs:occlusion.connect = </Asset/BakedMaterials/BakedPBR/AoTex.outputs:r>\n");
            let _ = writeln!(
                mat_block,
                "                float inputs:roughness = {:.4}",
                primary_mat.roughness
            );
            let _ = writeln!(
                mat_block,
                "                float inputs:metallic = {:.4}",
                primary_mat.metallic
            );
        }
        mat_block.push_str("                token outputs:surface\n");
        mat_block.push_str("            }\n");
        mat_block.push_str("        }\n");
        mat_block.push_str("    }\n");
        mat_block.push_str("    rel material:binding = </Asset/BakedMaterials/BakedPBR>\n");

        if let Some(pos) = usda.rfind('}') {
            usda.insert_str(pos, &mat_block);
        }
    }

    let usda_bytes = usda.as_bytes();
    let mut entries: Vec<(&str, &[u8])> = Vec::with_capacity(1 + tex_entries.len());
    entries.push(("asset.usda", usda_bytes));
    entries.extend(tex_entries);
    pack_usdz_zip(&entries)
}
