//! SVG telemetry and UV atlas inspection sheet.
use crate::io::prelude::*;

/// Export a clean dark-studio SVG telemetry + UV Atlas inspection sheet.
pub fn export_svg_sheet(asset: &AssetState) -> String {
    let st = asset.mesh.stats();
    let mut s = String::with_capacity(16 * 1024);
    s.push_str(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="620" viewBox="0 0 1000 620">"##);
    s.push_str(r##"<rect width="1000" height="620" fill="#0d1117"/>"##);
    s.push_str(r##"<rect x="20" y="64" width="520" height="532" rx="8" fill="#131922" stroke="#283445"/>"##);
    s.push_str(r##"<rect x="560" y="64" width="420" height="532" rx="8" fill="#131922" stroke="#283445"/>"##);

    let wt_col = if st.watertight { "#3fb950" } else { "#f85149" };
    let wt_txt = if st.watertight {
        "WT=OK (MANIFOLD)"
    } else {
        "OPEN / NON-MANIFOLD"
    };
    let _ = write!(
        s,
        r##"<text x="24" y="40" fill="#e6edf3" font-family="monospace" font-size="20" font-weight="bold">HULLYEAH ASSET CONDITIONING SHEET</text>
<rect x="440" y="18" width="188" height="28" rx="6" fill="{wt_col}" opacity="0.2" stroke="{wt_col}"/>
<text x="534" y="37" text-anchor="middle" fill="{wt_col}" font-family="monospace" font-size="13" font-weight="bold">{wt_txt}</text>
<text x="40" y="92" fill="#8b949e" font-family="monospace" font-size="13" font-weight="bold">PACKED UV ATLAS [0, 1]Â²</text>"##
    );

    // Draw UV triangles inside [48..512] x [112..576] (464x464)
    s.push_str(
        r##"<rect x="48" y="112" width="464" height="464" fill="#0b0f16" stroke="#30363d"/>"##,
    );
    if asset.mesh.has_uvs() {
        for uv3 in &asset.mesh.uvs {
            let x0 = 48.0 + uv3[0].x * 464.0;
            let y0 = 576.0 - uv3[0].y * 464.0;
            let x1 = 48.0 + uv3[1].x * 464.0;
            let y1 = 576.0 - uv3[1].y * 464.0;
            let x2 = 48.0 + uv3[2].x * 464.0;
            let y2 = 576.0 - uv3[2].y * 464.0;
            let _ = write!(
                s,
                r##"<polygon points="{x0:.1},{y0:.1} {x1:.1},{y1:.1} {x2:.1},{y2:.1}" fill="#388bfd" fill-opacity="0.32" stroke="#58a6ff" stroke-width="0.6"/>"##
            );
        }
    }

    // Telemetry panel
    s.push_str(r##"<text x="580" y="96" fill="#8b949e" font-family="monospace" font-size="13" font-weight="bold">TELEMETRY &amp; COLLISION HULLS</text>"##);
    let sz = st.bbox.size();
    let mut lines = vec![
        format!("Asset: {}", asset.mesh.name),
        format!("Mesh: V={} F={} E={}", st.verts, st.tris, st.edges),
        format!(
            "Topology: WT={} B={} NM={} C={}",
            if st.watertight { "ok" } else { "no" },
            st.boundary_edges,
            st.non_manifold_edges,
            st.components
        ),
        format!(
            "Volume: {:.4} mÂ³ | Area: {:.3} mÂ²",
            st.signed_volume, st.surface_area
        ),
        format!(
            "Size: [{:.2} Ã— {:.2} Ã— {:.2} m] Grounded={}",
            sz.x, sz.y, sz.z, st.grounded
        ),
    ];
    if let Some(ref uv) = asset.uv_report {
        lines.push(format!(
            "UV Atlas: charts={} coverage={:.1}% overlap={}",
            uv.charts,
            uv.coverage * 100.0,
            uv.overlapping_charts
        ));
    }
    if !asset.lods.is_empty() {
        let lod_s = asset
            .lods
            .iter()
            .map(|(n, m)| format!("{n}:{}t", m.tris.len()))
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(format!("LODs: {lod_s}"));
    }
    if let Some(ref hr) = asset.hull_report {
        lines.push(format!(
            "Hulls: {} (max_v={}, concavity={:.1}%)",
            hr.hulls.len(),
            hr.max_verts_per_hull,
            hr.concavity_ratio * 100.0
        ));
        lines.push(format!(
            "Hull Vol: {:.4} mÂ³ vs Mesh {:.4} mÂ³",
            hr.total_hull_volume, hr.mesh_volume
        ));
        for h in hr.hulls.iter().take(10) {
            lines.push(format!(
                "  â€¢ {} V={} F={} vol={:.4}",
                h.name,
                h.verts.len(),
                h.tris.len(),
                h.volume
            ));
        }
    }

    let mut y = 130;
    for l in lines {
        let _ = write!(
            s,
            r##"<text x="580" y="{y}" fill="#c9d1d9" font-family="monospace" font-size="12">{l}</text>"##
        );
        y += 24;
    }
    s.push_str("</svg>\n");
    s
}
