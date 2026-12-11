//! ROS / Gazebo URDF exporter.
use super::strings::{sanitize_ident, xml_escape};
use crate::io::prelude::*;

/// Export pure-Rust ROS / Gazebo / Isaac Lab URDF `.urdf` with exact closed-form polyhedral
/// `<inertial>` tensors, preserved PBR `<material>` colors, per-hull `<collision>` entries,
/// and multi-link fixed-joint hierarchy for named assembly parts.
pub fn export_urdf(asset: &AssetState, mesh_prefix: &str) -> String {
    let m = &asset.mesh;
    let phys = asset
        .physics_report
        .clone()
        .unwrap_or_else(|| Arc::new(compute_physics_report(m, None, None)));
    let robot_name = xml_escape(&sanitize_ident(&m.name, "asset"));
    let mut s = String::with_capacity(2048);

    s.push_str("<?xml version=\"1.0\"?>\n");
    let _ = writeln!(
        s,
        "<!-- Exported by hullyeah (exact polyhedral inertia + convex collision hulls) -->"
    );
    let _ = writeln!(s, "<robot name=\"{robot_name}\">");

    let mut mat_names_xml: Vec<String> = Vec::new();
    if !m.materials.is_empty() {
        for (mi, pm) in m.materials.iter().enumerate() {
            let mn = xml_escape(&sanitize_ident(&pm.name, &format!("mat_{mi}")));
            let r = linear_to_srgb(pm.base_color[0] as f64);
            let g = linear_to_srgb(pm.base_color[1] as f64);
            let b = linear_to_srgb(pm.base_color[2] as f64);
            let a = pm.base_color[3] as f64;
            let _ = writeln!(s, "  <material name=\"{mn}\"><color rgba=\"{r:.4} {g:.4} {b:.4} {a:.4}\"/></material>");
            mat_names_xml.push(mn);
        }
    } else {
        s.push_str("  <material name=\"asset_pbr\"><color rgba=\"0.7400 0.7800 0.8400 1.0000\"/></material>\n");
        mat_names_xml.push("asset_pbr".to_string());
    }

    let write_urdf_inertial = |out: &mut String, bi: &BodyInertia| {
        out.push_str("    <inertial>\n");
        let _ = writeln!(
            out,
            "      <origin xyz=\"{:.6} {:.6} {:.6}\" rpy=\"0 0 0\"/>",
            bi.com.x, bi.com.y, bi.com.z
        );
        let _ = writeln!(out, "      <mass value=\"{:.6}\"/>", bi.mass);
        let _ = writeln!(
            out,
            "      <inertia ixx=\"{:.8e}\" ixy=\"{:.8e}\" ixz=\"{:.8e}\" iyy=\"{:.8e}\" iyz=\"{:.8e}\" izz=\"{:.8e}\"/>",
            bi.inertia[0], bi.inertia[3], bi.inertia[4], bi.inertia[1], bi.inertia[5], bi.inertia[2]
        );
        out.push_str("    </inertial>\n");
    };

    let part_ids = m.used_part_ids();
    if part_ids.len() > 1 {
        let mut root_link: Option<String> = None;
        for &pid in &part_ids {
            let sub = m.extract_part_mesh(pid);
            let lname = xml_escape(&sanitize_ident(&sub.name, &format!("part_{pid}")));
            let mat_ref = sub
                .tri_mat
                .first()
                .and_then(|&mi| mat_names_xml.get(mi as usize))
                .or_else(|| mat_names_xml.first())
                .map(|x| x.as_str())
                .unwrap_or("asset_pbr");
            let _ = writeln!(s, "  <link name=\"{lname}\">");
            if let Some(p_bi) = phys.parts.iter().find(|p| p.name == sub.name) {
                write_urdf_inertial(&mut s, p_bi);
            }
            s.push_str("    <visual>\n");
            let _ = writeln!(
                s,
                "      <geometry><mesh filename=\"{mesh_prefix}{lname}.glb\"/></geometry>"
            );
            let _ = writeln!(s, "      <material name=\"{mat_ref}\"/>");
            s.push_str("    </visual>\n");
            if let Some(ref hr) = asset.hull_report {
                for h in hr
                    .hulls
                    .iter()
                    .filter(|h| h.part_name.as_deref() == Some(sub.name.as_str()))
                {
                    let hname = xml_escape(&sanitize_ident(&h.name, "hull"));
                    let _ = writeln!(s, "    <collision name=\"{hname}\">");
                    let _ = writeln!(
                        s,
                        "      <geometry><mesh filename=\"{mesh_prefix}{hname}.stl\"/></geometry>"
                    );
                    s.push_str("    </collision>\n");
                }
            }
            s.push_str("  </link>\n");
            if let Some(ref parent) = root_link {
                let _ = writeln!(s, "  <joint name=\"joint_{lname}\" type=\"fixed\">");
                let _ = writeln!(s, "    <parent link=\"{parent}\"/>");
                let _ = writeln!(s, "    <child link=\"{lname}\"/>");
                s.push_str("    <origin xyz=\"0 0 0\" rpy=\"0 0 0\"/>\n");
                s.push_str("  </joint>\n");
            } else {
                root_link = Some(lname);
            }
        }
    } else {
        let mat_ref = mat_names_xml
            .first()
            .map(|x| x.as_str())
            .unwrap_or("asset_pbr");
        let _ = writeln!(s, "  <link name=\"{robot_name}\">");
        write_urdf_inertial(&mut s, &phys.total);
        s.push_str("    <visual>\n");
        let _ = writeln!(
            s,
            "      <geometry><mesh filename=\"{mesh_prefix}{robot_name}.glb\"/></geometry>"
        );
        let _ = writeln!(s, "      <material name=\"{mat_ref}\"/>");
        s.push_str("    </visual>\n");
        if let Some(ref hr) = asset.hull_report {
            for h in &hr.hulls {
                let hname = xml_escape(&sanitize_ident(&h.name, "hull"));
                let _ = writeln!(s, "    <collision name=\"{hname}\">");
                let _ = writeln!(
                    s,
                    "      <geometry><mesh filename=\"{mesh_prefix}{hname}.stl\"/></geometry>"
                );
                s.push_str("    </collision>\n");
            }
        } else {
            s.push_str("    <collision>\n");
            let _ = writeln!(
                s,
                "      <geometry><mesh filename=\"{mesh_prefix}{robot_name}.stl\"/></geometry>"
            );
            s.push_str("    </collision>\n");
        }
        s.push_str("  </link>\n");
    }

    s.push_str("</robot>\n");
    s
}
