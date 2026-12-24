mod core;
mod nodes;
mod effects;

use super::*;

pub(super) fn gray(w: u32, h: u32, values: &[f32]) -> FloatImage {
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for &v in values {
        data.extend_from_slice(&[v, v, v, 1.0]);
    }
    FloatImage::new(w, h, data).unwrap()
}

pub(super) fn link(from_node: &str, from_socket: &str, to_node: &str, to_socket: &str) -> DagLink {
    DagLink {
        from_node: from_node.to_string(),
        from_socket: from_socket.to_string(),
        to_node: to_node.to_string(),
        to_socket: to_socket.to_string(),
    }
}

pub(super) fn decl(name: &str, socket_type: SocketType) -> DagSocketDecl {
    DagSocketDecl {
        name: name.to_string(),
        socket_type,
    }
}

pub(super) fn aov_node(id: &str, channel: AovChannel) -> DagNode {
    DagNode {
        id: id.to_string(),
        kind: DagNodeKind::AovImageInput { channel },
    }
}

