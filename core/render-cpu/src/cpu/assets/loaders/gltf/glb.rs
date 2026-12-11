//! GLB container parsing (JSON chunk, binary-source streaming, loader entry points).
use crate::ir::Scene;

use super::super::json::parse_json;
use super::core::load_gltf_core;

pub(crate) fn decode_base64_data_uri(uri: &str) -> Option<Vec<u8>> {
    let (_, payload) = uri.split_once(";base64,")?;
    let mut out = Vec::with_capacity((payload.len() * 3) / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for b in payload.bytes() {
        let v = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

pub(crate) fn load_gltf_bytes(
    scene: &mut Scene,
    json_bytes: &[u8],
    base_dir: Option<&std::path::Path>,
    alias: &str,
) -> Result<Vec<usize>, String> {
    let json_str = std::str::from_utf8(json_bytes).map_err(|_| "gltf: invalid utf8 JSON")?;
    let root = parse_json(json_str)?;
    let buffers_j = root.get("buffers").and_then(|v| v.as_arr()).unwrap_or(&[]);
    let mut owned_bufs: Vec<Vec<u8>> = Vec::with_capacity(buffers_j.len());
    for bj in buffers_j {
        if let Some(uri) = bj.get("uri").and_then(|v| v.as_str()) {
            if let Some(data) = decode_base64_data_uri(uri) {
                owned_bufs.push(data);
            } else {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let p = match base_dir {
                        Some(bd) => bd.join(uri),
                        None => std::path::PathBuf::from(uri),
                    };
                    let data = std::fs::read(&p).map_err(|e| {
                        format!("gltf: failed to read buffer '{}': {e}", p.display())
                    })?;
                    owned_bufs.push(data);
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = base_dir;
                    return Err(format!(
                        "gltf: external buffer '{uri}' requires .glb or data: URI in WASM"
                    ));
                }
            }
        } else {
            owned_bufs.push(Vec::new());
        }
    }
    let buf_refs: Vec<&[u8]> = owned_bufs.iter().map(|b| b.as_slice()).collect();
    load_gltf_core(
        scene,
        &root,
        &BinSource::Slices(&buf_refs),
        base_dir,
        None,
        alias,
    )
}

pub(crate) enum BinSource<'a> {
    Slices(&'a [&'a [u8]]),
    #[cfg(all(not(target_arch = "wasm32"), unix))]
    GlbFile {
        file: std::fs::File,
        bin_off: u64,
        bin_len: usize,
    },
    #[cfg(all(not(target_arch = "wasm32"), not(unix)))]
    GlbFile {
        file: std::sync::Mutex<std::fs::File>,
        bin_off: u64,
        bin_len: usize,
    },
}

impl<'a> BinSource<'a> {
    pub(crate) fn buf_len(&self, buf_i: usize) -> usize {
        match self {
            BinSource::Slices(s) => s.get(buf_i).map(|b| b.len()).unwrap_or(0),
            #[cfg(not(target_arch = "wasm32"))]
            BinSource::GlbFile { bin_len, .. } => {
                if buf_i == 0 {
                    *bin_len
                } else {
                    0
                }
            }
        }
    }

    pub(crate) fn read_range(
        &self,
        buf_i: usize,
        off: usize,
        len: usize,
    ) -> Option<std::borrow::Cow<'a, [u8]>> {
        if len == 0 {
            return Some(std::borrow::Cow::Borrowed(&[]));
        }
        match self {
            BinSource::Slices(s) => {
                let slice = s.get(buf_i).copied()?;
                if off + len <= slice.len() {
                    Some(std::borrow::Cow::Borrowed(&slice[off..off + len]))
                } else {
                    None
                }
            }
            #[cfg(all(not(target_arch = "wasm32"), unix))]
            BinSource::GlbFile {
                file,
                bin_off,
                bin_len,
            } => {
                use std::os::unix::fs::FileExt;
                if buf_i != 0 || off + len > *bin_len {
                    return None;
                }
                let mut buf = vec![0u8; len];
                file.read_exact_at(&mut buf, *bin_off + off as u64).ok()?;
                Some(std::borrow::Cow::Owned(buf))
            }
            #[cfg(all(not(target_arch = "wasm32"), not(unix)))]
            BinSource::GlbFile {
                file,
                bin_off,
                bin_len,
            } => {
                use std::io::{Read, Seek, SeekFrom};
                if buf_i != 0 || off + len > *bin_len {
                    return None;
                }
                let mut f = file.lock().ok()?;
                f.seek(SeekFrom::Start(*bin_off + off as u64)).ok()?;
                let mut buf = vec![0u8; len];
                f.read_exact(&mut buf).ok()?;
                Some(std::borrow::Cow::Owned(buf))
            }
        }
    }
}

/// Stream a `.glb` directly from disk: reads only the small JSON chunk + on-demand accessor/image
/// byte ranges so a 70 MB `.glb` never sits in RAM simultaneously with decoded meshes & BVH4!
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_glb_file(
    scene: &mut Scene,
    path: &std::path::Path,
    alias: &str,
) -> Result<Vec<usize>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(|e| format!("open '{}': {e}", path.display()))?;
    let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if file_len < 20 {
        return Err("glb: file too small".into());
    }
    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr)
        .map_err(|e| format!("glb header: {e}"))?;
    if &hdr[0..4] != b"glTF" {
        return Err("glb: invalid magic header".into());
    }
    let version = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    if version != 2 {
        return Err(format!("glb: unsupported glTF version {version}"));
    }

    let mut pos = 12u64;
    let mut json_bytes: Option<Vec<u8>> = None;
    let mut bin_off = 0u64;
    let mut bin_len = 0usize;
    while pos + 8 <= file_len {
        f.seek(SeekFrom::Start(pos))
            .map_err(|e| format!("glb seek: {e}"))?;
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let clen = u32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]) as u64;
        let ctype = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]);
        pos += 8;
        if pos + clen > file_len {
            break;
        }
        match ctype {
            0x4E4F_534A => {
                let mut jb = vec![0u8; clen as usize];
                f.read_exact(&mut jb)
                    .map_err(|e| format!("glb json: {e}"))?;
                json_bytes = Some(jb);
            }
            0x004E_4942 => {
                bin_off = pos;
                bin_len = clen as usize;
            }
            _ => {}
        }
        pos += clen;
    }
    let jb = json_bytes.ok_or("glb: missing JSON chunk")?;
    let json_str = std::str::from_utf8(&jb).map_err(|_| "glb: invalid utf8 JSON")?;
    let root = parse_json(json_str)?;
    drop(jb);
    #[cfg(unix)]
    let src = BinSource::GlbFile {
        file: f,
        bin_off,
        bin_len,
    };
    #[cfg(not(unix))]
    let src = BinSource::GlbFile {
        file: std::sync::Mutex::new(f),
        bin_off,
        bin_len,
    };
    load_gltf_core(scene, &root, &src, path.parent(), Some(path), alias)
}

pub fn load_glb(scene: &mut Scene, bytes: &[u8], alias: &str) -> Result<Vec<usize>, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("glb: invalid magic header".into());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(format!("glb: unsupported glTF version {version}"));
    }

    let mut pos = 12usize;
    let mut json_slice: Option<&[u8]> = None;
    let mut bin_slice: &[u8] = &[];
    while pos + 8 <= bytes.len() {
        let clen = u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let ctype = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]);
        pos += 8;
        if pos + clen > bytes.len() {
            break;
        }
        match ctype {
            0x4E4F_534A => json_slice = Some(&bytes[pos..pos + clen]),
            0x004E_4942 => bin_slice = &bytes[pos..pos + clen],
            _ => {}
        }
        pos += clen;
    }
    let json_str = std::str::from_utf8(json_slice.ok_or("glb: missing JSON chunk")?)
        .map_err(|_| "glb: invalid utf8 JSON")?;
    let root = parse_json(json_str)?;
    let slices = [bin_slice];
    load_gltf_core(scene, &root, &BinSource::Slices(&slices), None, None, alias)
}
