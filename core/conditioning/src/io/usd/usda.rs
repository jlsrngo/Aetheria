//! OpenUSD ASCII (.usda) exporter.
use super::mesh::extract_part_mesh_and_quads;
use crate::io::prelude::*;

/// Export pure-Rust OpenUSD `.usda` with visual `UsdGeomMesh` + `primvars:st` UVs
/// and `UsdPhysics.CollisionAPI` (`convexHull`) prims for Unreal Engine 5 & Godot 4.
pub fn export_usda(asset: &AssetState, meters_per_unit: f64) -> String {
    let scale = 1.0 / meters_per_unit.max(1e-4);
    let m = &asset.mesh;
    let mut s = String::with_capacity(m.verts.len() * 48 + m.tris.len() * 32 + 2048);
    let _ = writeln!(
        s,
        "#usda 1.0\n(\n    defaultPrim = \"Asset\"\n    metersPerUnit = {meters_per_unit}\n    upAxis = \"Z\"\n)\n"
    );
    if m.used_part_count() > 1 {
        s.push_str("def Xform \"Asset\"\n{\n");
    } else {
        s.push_str("def Xform \"Asset\" (\n    prepend apiSchemas = [\"PhysicsRigidBodyAPI\", \"PhysicsMassAPI\"]\n)\n{\n");
    }

    // Emit preserved UsdPreviewSurface materials when present (single-material binding or multi-material GeomSubsets)
    let mut usd_mat_map: BTreeMap<u16, String> = BTreeMap::new();
    if m.has_materials() {
        let mut used_ids: Vec<u16> = Vec::new();
        for &mi in &m.tri_mat {
            if !usd_mat_map.contains_key(&mi) {
                let raw_name = m
                    .materials
                    .get(mi as usize)
                    .map(|x| x.name.as_str())
                    .unwrap_or("mat");
                let safe: String = raw_name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '_' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let safe = if safe.is_empty() || safe.as_bytes()[0].is_ascii_digit() {
                    format!("Mat_{mi}_{safe}")
                } else {
                    format!("{safe}_{mi}")
                };
                usd_mat_map.insert(mi, safe);
                used_ids.push(mi);
            }
        }
        if !used_ids.is_empty() {
            s.push_str("    def Scope \"Materials\"\n    {\n");
            for mi in used_ids {
                let pm = m.materials.get(mi as usize).cloned().unwrap_or_default();
                let mprim = &usd_mat_map[&mi];
                let _ = write!(
                    s,
                    "        def Material \"{mprim}\"\n        {{\n\
                             token outputs:surface.connect = </Asset/Materials/{mprim}/PBRShader.outputs:surface>\n\
                             def Shader \"PBRShader\"\n            {{\n\
                                 uniform token info:id = \"UsdPreviewSurface\"\n\
                                 color3f inputs:diffuseColor = ({:.4}, {:.4}, {:.4})\n\
                                 float inputs:metallic = {:.4}\n\
                                 float inputs:roughness = {:.4}\n\
                                 token outputs:surface\n            }}\n        }}\n",
                    pm.base_color[0], pm.base_color[1], pm.base_color[2], pm.metallic, pm.roughness
                );
            }
            s.push_str("    }\n\n");
        }
    }

    let sanitize_usd = |raw: &str, idx: usize| -> String {
        let safe: String = raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if safe.is_empty() || safe.as_bytes()[0].is_ascii_digit() {
            format!("Part_{idx}_{safe}")
        } else {
            safe
        }
    };

    let write_usd_mesh = |out: &mut String,
                          indent: &str,
                          prim_name: &str,
                          mesh_ref: &Mesh,
                          quad_opt: Option<&QuadReport>| {
        let _ = writeln!(out, "{indent}def Mesh \"{prim_name}\"\n{indent}{{");
        let sub_used_mats: Vec<u16> = if mesh_ref.has_materials() {
            let mut u = Vec::new();
            for &mi in &mesh_ref.tri_mat {
                if !u.contains(&mi) && usd_mat_map.contains_key(&mi) {
                    u.push(mi);
                }
            }
            u
        } else {
            Vec::new()
        };
        if sub_used_mats.len() == 1 {
            let mprim = &usd_mat_map[&sub_used_mats[0]];
            let _ = writeln!(
                out,
                "{indent}    rel material:binding = </Asset/Materials/{mprim}>"
            );
        }

        let has_uvs = mesh_ref.has_uvs();
        let has_mats = mesh_ref.has_materials();
        let mut by_mat: BTreeMap<u16, Vec<String>> = BTreeMap::new();

        if let Some(qr) = quad_opt.filter(|q| q.source_tris == mesh_ref.tris.len()) {
            let mut counts: Vec<&str> = Vec::with_capacity(qr.total_faces());
            let mut idxs: Vec<String> =
                Vec::with_capacity(qr.quads.len() * 4 + qr.residual_tris.len() * 3);
            let mut uvs: Vec<String> = if has_uvs {
                Vec::with_capacity(qr.quads.len() * 4 + qr.residual_tris.len() * 3)
            } else {
                Vec::new()
            };
            let mut face_idx = 0usize;
            let mut extra_tris: Vec<usize> = Vec::new();

            for q in &qr.quads {
                if has_uvs && !quad_uvs_continuous(mesh_ref, q) {
                    extra_tris.push(q.src_tris[0]);
                    extra_tris.push(q.src_tris[1]);
                } else {
                    counts.push("4");
                    for &vi in &q.verts {
                        idxs.push(vi.to_string());
                    }
                    if has_uvs {
                        for &(ti, ci) in &q.uv_corners {
                            let u = mesh_ref.uvs[ti][ci as usize];
                            uvs.push(format!("({:.4}, {:.4})", u.x, u.y));
                        }
                    }
                    if sub_used_mats.len() > 1 {
                        if let Some(mi) = q.mat {
                            if usd_mat_map.contains_key(&mi) {
                                by_mat.entry(mi).or_default().push(face_idx.to_string());
                            }
                        }
                    }
                    face_idx += 1;
                }
            }
            for ti in extra_tris
                .into_iter()
                .chain(qr.residual_tris.iter().copied())
            {
                let t = mesh_ref.tris[ti];
                counts.push("3");
                idxs.push(t[0].to_string());
                idxs.push(t[1].to_string());
                idxs.push(t[2].to_string());
                if has_uvs {
                    for u in &mesh_ref.uvs[ti] {
                        uvs.push(format!("({:.4}, {:.4})", u.x, u.y));
                    }
                }
                if sub_used_mats.len() > 1 && has_mats {
                    let mi = mesh_ref.tri_mat[ti];
                    if usd_mat_map.contains_key(&mi) {
                        by_mat.entry(mi).or_default().push(face_idx.to_string());
                    }
                }
                face_idx += 1;
            }

            let _ = writeln!(
                out,
                "{indent}    int[] faceVertexCounts = [{}]",
                counts.join(", ")
            );
            let _ = writeln!(
                out,
                "{indent}    int[] faceVertexIndices = [{}]",
                idxs.join(", ")
            );
            let pts: Vec<String> = mesh_ref
                .verts
                .iter()
                .map(|v| {
                    format!(
                        "({:.4}, {:.4}, {:.4})",
                        v.x * scale,
                        v.y * scale,
                        v.z * scale
                    )
                })
                .collect();
            let _ = writeln!(out, "{indent}    point3f[] points = [{}]", pts.join(", "));
            if has_uvs {
                let _ = writeln!(out, "{indent}    texCoord2f[] primvars:st = [{}] (\n{indent}        interpolation = \"faceVarying\"\n{indent}    )", uvs.join(", "));
            }
        } else {
            let counts = vec!["3"; mesh_ref.tris.len()].join(", ");
            let _ = writeln!(out, "{indent}    int[] faceVertexCounts = [{counts}]");
            let idxs: Vec<String> = mesh_ref
                .tris
                .iter()
                .flat_map(|t| [t[0].to_string(), t[1].to_string(), t[2].to_string()])
                .collect();
            let _ = writeln!(
                out,
                "{indent}    int[] faceVertexIndices = [{}]",
                idxs.join(", ")
            );
            let pts: Vec<String> = mesh_ref
                .verts
                .iter()
                .map(|v| {
                    format!(
                        "({:.4}, {:.4}, {:.4})",
                        v.x * scale,
                        v.y * scale,
                        v.z * scale
                    )
                })
                .collect();
            let _ = writeln!(out, "{indent}    point3f[] points = [{}]", pts.join(", "));
            if has_uvs {
                let uvs: Vec<String> = mesh_ref
                    .uvs
                    .iter()
                    .flat_map(|u3| u3.iter())
                    .map(|u| format!("({:.4}, {:.4})", u.x, u.y))
                    .collect();
                let _ = writeln!(out, "{indent}    texCoord2f[] primvars:st = [{}] (\n{indent}        interpolation = \"faceVarying\"\n{indent}    )", uvs.join(", "));
            }
            if sub_used_mats.len() > 1 {
                for (ti, &mi) in mesh_ref.tri_mat.iter().enumerate() {
                    if usd_mat_map.contains_key(&mi) {
                        by_mat.entry(mi).or_default().push(ti.to_string());
                    }
                }
            }
        }
        if sub_used_mats.len() > 1 {
            for (mi, faces) in by_mat {
                let mprim = &usd_mat_map[&mi];
                let _ = write!(
                    out,
                    "{indent}    def GeomSubset \"subset_{mprim}\"\n{indent}    {{\n\
                     {indent}        uniform token elementType = \"face\"\n\
                     {indent}        uniform token familyName = \"materialBind\"\n\
                     {indent}        int[] indices = [{}]\n\
                     {indent}        rel material:binding = </Asset/Materials/{mprim}>\n{indent}    }}\n",
                    faces.join(", ")
                );
            }
        }
        let _ = writeln!(out, "{indent}}}");
    };

    let part_ids = m.used_part_ids();
    let per_part_hulls = asset
        .hull_report
        .as_ref()
        .map_or(false, |hr| hr.hulls.iter().any(|h| h.part_name.is_some()));

    let phys_arc = asset
        .physics_report
        .clone()
        .unwrap_or_else(|| Arc::new(compute_physics_report(m, None, None)));
    let write_usd_mass = |out: &mut String, indent: &str, bi: &BodyInertia| {
        let _ = writeln!(out, "{indent}float physics:mass = {:.6}", bi.mass);
        let _ = writeln!(
            out,
            "{indent}point3f physics:centerOfMass = ({:.6}, {:.6}, {:.6})",
            bi.com.x * scale,
            bi.com.y * scale,
            bi.com.z * scale
        );
        let i_scale = scale * scale;
        let _ = writeln!(
            out,
            "{indent}float3 physics:diagonalInertia = ({:.6}, {:.6}, {:.6})",
            bi.principal_inertia[0] * i_scale,
            bi.principal_inertia[1] * i_scale,
            bi.principal_inertia[2] * i_scale
        );
        let _ = writeln!(
            out,
            "{indent}quatf physics:principalAxes = ({:.6}, {:.6}, {:.6}, {:.6})",
            bi.principal_quat[0], bi.principal_quat[1], bi.principal_quat[2], bi.principal_quat[3]
        );
    };

    if part_ids.len() > 1 {
        let valid_qr = asset
            .quad_report
            .as_deref()
            .filter(|q| q.source_tris == m.tris.len());
        for (idx, &pid) in part_ids.iter().enumerate() {
            let (sub, sub_qr) = if let Some(qr) = valid_qr {
                extract_part_mesh_and_quads(m, qr, pid)
            } else {
                (m.extract_part_mesh(pid), None)
            };
            let pprim = sanitize_usd(&sub.name, idx);
            if let Some(p_bi) = phys_arc.parts.iter().find(|p| p.name == sub.name) {
                let _ = writeln!(
                    s,
                    "    def Xform \"{pprim}\" (\n        prepend apiSchemas = [\"PhysicsRigidBodyAPI\", \"PhysicsMassAPI\"]\n    )\n    {{"
                );
                write_usd_mass(&mut s, "        ", p_bi);
            } else {
                let _ = writeln!(s, "    def Xform \"{pprim}\"\n    {{");
            }
            write_usd_mesh(&mut s, "        ", "Visual", &sub, sub_qr.as_ref());
            if per_part_hulls {
                if let Some(ref hr) = asset.hull_report {
                    let phulls: Vec<_> = hr
                        .hulls
                        .iter()
                        .filter(|h| h.part_name.as_deref() == Some(sub.name.as_str()))
                        .collect();
                    if !phulls.is_empty() {
                        s.push_str("\n        def Xform \"Collision\"\n        {\n");
                        for h in phulls {
                            let hprim = sanitize_usd(&h.name, idx);
                            let _ = writeln!(
                                s,
                                "            def Mesh \"{hprim}\" (\n                prepend apiSchemas = [\"PhysicsCollisionAPI\", \"PhysicsMeshCollisionAPI\"]\n            )\n            {{"
                            );
                            s.push_str("                uniform token physics:approximation = \"convexHull\"\n");
                            s.push_str("                token purpose = \"guide\"\n");
                            let hcnt = vec!["3"; h.tris.len()].join(", ");
                            let hidx: Vec<String> = h
                                .tris
                                .iter()
                                .flat_map(|t| {
                                    [t[0].to_string(), t[1].to_string(), t[2].to_string()]
                                })
                                .collect();
                            let hpts: Vec<String> = h
                                .verts
                                .iter()
                                .map(|v| {
                                    format!(
                                        "({:.4}, {:.4}, {:.4})",
                                        v.x * scale,
                                        v.y * scale,
                                        v.z * scale
                                    )
                                })
                                .collect();
                            let _ =
                                writeln!(s, "                int[] faceVertexCounts = [{hcnt}]");
                            let _ = writeln!(
                                s,
                                "                int[] faceVertexIndices = [{}]",
                                hidx.join(", ")
                            );
                            let _ = writeln!(
                                s,
                                "                point3f[] points = [{}]",
                                hpts.join(", ")
                            );
                            s.push_str("            }\n");
                        }
                        s.push_str("        }\n");
                    }
                }
            }
            s.push_str("    }\n");
        }
    } else {
        write_usd_mesh(&mut s, "    ", "Visual", m, asset.quad_report.as_deref());
        write_usd_mass(&mut s, "    ", &phys_arc.total);
    }

    if !asset.lods.is_empty() {
        s.push_str("\n    def Xform \"LODs\"\n    {\n");
        for (lod_name, lm) in asset.lods.iter() {
            let _ = writeln!(s, "        def Mesh \"{lod_name}\"\n        {{");
            let lcnt = vec!["3"; lm.tris.len()].join(", ");
            let lidx: Vec<String> = lm
                .tris
                .iter()
                .flat_map(|t| [t[0].to_string(), t[1].to_string(), t[2].to_string()])
                .collect();
            let lpts: Vec<String> = lm
                .verts
                .iter()
                .map(|v| {
                    format!(
                        "({:.4}, {:.4}, {:.4})",
                        v.x * scale,
                        v.y * scale,
                        v.z * scale
                    )
                })
                .collect();
            let _ = writeln!(s, "            int[] faceVertexCounts = [{lcnt}]");
            let _ = writeln!(
                s,
                "            int[] faceVertexIndices = [{}]",
                lidx.join(", ")
            );
            let _ = writeln!(s, "            point3f[] points = [{}]", lpts.join(", "));
            s.push_str("        }\n");
        }
        s.push_str("    }\n");
    }

    if !(part_ids.len() > 1 && per_part_hulls) {
        if let Some(ref hr) = asset.hull_report {
            if !hr.hulls.is_empty() {
                s.push_str("\n    def Xform \"Collision\"\n    {\n");
                for h in &hr.hulls {
                    let _ = writeln!(
                        s,
                        "        def Mesh \"{}\" (\n            prepend apiSchemas = [\"PhysicsCollisionAPI\", \"PhysicsMeshCollisionAPI\"]\n        )\n        {{",
                        h.name
                    );
                    s.push_str(
                        "            uniform token physics:approximation = \"convexHull\"\n",
                    );
                    s.push_str("            token purpose = \"guide\"\n");
                    let hcnt = vec!["3"; h.tris.len()].join(", ");
                    let hidx: Vec<String> = h
                        .tris
                        .iter()
                        .flat_map(|t| [t[0].to_string(), t[1].to_string(), t[2].to_string()])
                        .collect();
                    let hpts: Vec<String> = h
                        .verts
                        .iter()
                        .map(|v| {
                            format!(
                                "({:.4}, {:.4}, {:.4})",
                                v.x * scale,
                                v.y * scale,
                                v.z * scale
                            )
                        })
                        .collect();
                    let _ = writeln!(s, "            int[] faceVertexCounts = [{hcnt}]");
                    let _ = writeln!(
                        s,
                        "            int[] faceVertexIndices = [{}]",
                        hidx.join(", ")
                    );
                    let _ = writeln!(s, "            point3f[] points = [{}]", hpts.join(", "));
                    s.push_str("        }\n");
                }
                s.push_str("    }\n");
            }
        }
    }
    s.push_str("}\n");
    s
}
