//! MuJoCo MJCF exporter.
use super::strings::{sanitize_ident, xml_escape};
use crate::io::prelude::*;

/// Export self-contained pure-Rust MuJoCo 3.x MJCF `.xml` with inline `<mesh>` visual/collision
/// geometry, preserved PBR `<material>`s, exact polyhedral `<inertial fullinertia="..."/>`,
/// and multi-part `<body>` hierarchy when the asset carries named sub-parts.
pub fn export_mujoco_mjcf(asset: &AssetState) -> String {
    let m = &asset.mesh;
    let phys = asset
        .physics_report
        .clone()
        .unwrap_or_else(|| Arc::new(compute_physics_report(m, None, None)));
    let model_name = xml_escape(&sanitize_ident(&m.name, "asset"));
    let mut s = String::with_capacity(m.verts.len() * 24 + 4096);

    let _ = writeln!(
        s,
        "<!-- Exported by hullyeah (pure-Rust headless robotics/sim conditioner) -->"
    );
    let _ = writeln!(s, "<mujoco model=\"{model_name}\">");
    s.push_str("  <compiler angle=\"radian\" autolimits=\"true\"/>\n");
    s.push_str("  <default>\n");
    s.push_str("    <default class=\"visual\">\n");
    s.push_str("      <geom type=\"mesh\" contype=\"0\" conaffinity=\"0\" group=\"2\"/>\n");
    s.push_str("    </default>\n");
    s.push_str("    <default class=\"collision\">\n");
    s.push_str("      <geom type=\"mesh\" contype=\"1\" conaffinity=\"1\" group=\"3\" rgba=\"0.20 0.82 0.55 0.30\"/>\n");
    s.push_str("    </default>\n");
    s.push_str("  </default>\n");

    // <asset>: materials + inline visual & convex collision meshes (zero external file deps!)
    s.push_str("  <asset>\n");
    let mut mat_names_xml: Vec<String> = Vec::new();
    if !m.materials.is_empty() {
        for (mi, pm) in m.materials.iter().enumerate() {
            let mn = xml_escape(&sanitize_ident(&pm.name, &format!("mat_{mi}")));
            let r = linear_to_srgb(pm.base_color[0] as f64);
            let g = linear_to_srgb(pm.base_color[1] as f64);
            let b = linear_to_srgb(pm.base_color[2] as f64);
            let a = pm.base_color[3] as f64;
            let spec = (0.15 + 0.75 * pm.metallic as f64).clamp(0.0, 1.0);
            let shin = (1.0 - pm.roughness as f64).clamp(0.05, 1.0);
            let _ = writeln!(
                s,
                "    <material name=\"{mn}\" rgba=\"{r:.4} {g:.4} {b:.4} {a:.4}\" specular=\"{spec:.3}\" shininess=\"{shin:.3}\"/>"
            );
            mat_names_xml.push(mn);
        }
    } else {
        s.push_str("    <material name=\"asset_pbr\" rgba=\"0.7400 0.7800 0.8400 1.0000\" specular=\"0.250\" shininess=\"0.400\"/>\n");
        mat_names_xml.push("asset_pbr".to_string());
    }

    let fmt_verts = |verts: &[Vec3]| -> String {
        verts
            .iter()
            .map(|v| format!("{:.5} {:.5} {:.5}", v.x, v.y, v.z))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let fmt_faces = |tris: &[[usize; 3]]| -> String {
        tris.iter()
            .map(|t| format!("{} {} {}", t[0], t[1], t[2]))
            .collect::<Vec<_>>()
            .join(" ")
    };

    let part_ids = m.used_part_ids();
    let mut sub_parts: Vec<(String, Mesh)> = Vec::new();
    if part_ids.len() > 1 {
        for &pid in &part_ids {
            let sub = m.extract_part_mesh(pid);
            let vname = xml_escape(&sanitize_ident(&sub.name, &format!("part_{pid}")));
            let _ = writeln!(
                s,
                "    <mesh name=\"{vname}_vis\" vertex=\"{}\" face=\"{}\"/>",
                fmt_verts(&sub.verts),
                fmt_faces(&sub.tris)
            );
            sub_parts.push((vname, sub));
        }
    } else {
        let _ = writeln!(
            s,
            "    <mesh name=\"{model_name}_vis\" vertex=\"{}\" face=\"{}\"/>",
            fmt_verts(&m.verts),
            fmt_faces(&m.tris)
        );
    }

    if let Some(ref hr) = asset.hull_report {
        for h in &hr.hulls {
            let hname = xml_escape(&sanitize_ident(&h.name, "hull"));
            let _ = writeln!(
                s,
                "    <mesh name=\"{hname}\" vertex=\"{}\"/>",
                fmt_verts(&h.verts)
            );
        }
    }
    s.push_str("  </asset>\n");

    let write_inertial = |out: &mut String, indent: &str, bi: &BodyInertia| {
        let _ = writeln!(
            out,
            "{indent}<inertial pos=\"{:.6} {:.6} {:.6}\" mass=\"{:.6}\" fullinertia=\"{:.8e} {:.8e} {:.8e} {:.8e} {:.8e} {:.8e}\"/>",
            bi.com.x,
            bi.com.y,
            bi.com.z,
            bi.mass,
            bi.inertia[0],
            bi.inertia[1],
            bi.inertia[2],
            bi.inertia[3],
            bi.inertia[4],
            bi.inertia[5]
        );
    };

    s.push_str("  <worldbody>\n");
    if sub_parts.len() > 1 {
        let _ = writeln!(s, "    <body name=\"{model_name}\">");
        s.push_str("      <freejoint/>\n");
        let per_part_hulls = asset
            .hull_report
            .as_ref()
            .map_or(false, |hr| hr.hulls.iter().any(|h| h.part_name.is_some()));
        for (vname, sub) in &sub_parts {
            let _ = writeln!(s, "      <body name=\"{vname}\">");
            if let Some(p_bi) = phys.parts.iter().find(|p| p.name == sub.name) {
                write_inertial(&mut s, "        ", p_bi);
            }
            let mat_ref = sub
                .tri_mat
                .first()
                .and_then(|&mi| mat_names_xml.get(mi as usize))
                .or_else(|| mat_names_xml.first())
                .map(|x| x.as_str())
                .unwrap_or("asset_pbr");
            let _ = writeln!(
                s,
                "        <geom class=\"visual\" mesh=\"{vname}_vis\" material=\"{mat_ref}\"/>"
            );
            if per_part_hulls {
                if let Some(ref hr) = asset.hull_report {
                    for h in hr
                        .hulls
                        .iter()
                        .filter(|h| h.part_name.as_deref() == Some(sub.name.as_str()))
                    {
                        let hname = xml_escape(&sanitize_ident(&h.name, "hull"));
                        let _ = writeln!(s, "        <geom class=\"collision\" mesh=\"{hname}\"/>");
                    }
                }
            }
            s.push_str("      </body>\n");
        }
        if !per_part_hulls {
            if let Some(ref hr) = asset.hull_report {
                for h in &hr.hulls {
                    let hname = xml_escape(&sanitize_ident(&h.name, "hull"));
                    let _ = writeln!(s, "      <geom class=\"collision\" mesh=\"{hname}\"/>");
                }
            }
        }
        s.push_str("    </body>\n");
    } else {
        let _ = writeln!(s, "    <body name=\"{model_name}\">");
        s.push_str("      <freejoint/>\n");
        write_inertial(&mut s, "      ", &phys.total);
        let mat_ref = mat_names_xml
            .first()
            .map(|x| x.as_str())
            .unwrap_or("asset_pbr");
        let _ = writeln!(
            s,
            "      <geom class=\"visual\" mesh=\"{model_name}_vis\" material=\"{mat_ref}\"/>"
        );
        if let Some(ref hr) = asset.hull_report {
            for h in &hr.hulls {
                let hname = xml_escape(&sanitize_ident(&h.name, "hull"));
                let _ = writeln!(s, "      <geom class=\"collision\" mesh=\"{hname}\"/>");
            }
        } else {
            let _ = writeln!(
                s,
                "      <geom class=\"collision\" mesh=\"{model_name}_vis\"/>"
            );
        }
        s.push_str("    </body>\n");
    }
    s.push_str("  </worldbody>\n");
    s.push_str("</mujoco>\n");
    s
}
