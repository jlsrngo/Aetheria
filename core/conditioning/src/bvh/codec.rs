//! Packed leaf-child descriptor codec (single-`u32` child slots).

pub(crate) const LEAF_BIT: u32 = 0x8000_0000;
pub(crate) const EMPTY_CHILD: u32 = u32::MAX;
pub(crate) const PKT_START_MASK: u32 = 0x03FF_FFFF; // 26 bits -> up to 67M packets (268M tris)
pub(crate) const PKT_CNT_SHIFT: u32 = 26;
pub(crate) const PKT_CNT_MAX_INLINE: u32 = 30; // 1..=30 packets inline; 31 = overflow lookup

#[inline(always)]
pub(crate) fn encode_leaf(
    pkt_start: usize,
    pkt_count: usize,
    overflow: &mut Vec<(u32, u32)>,
) -> u32 {
    if pkt_count <= PKT_CNT_MAX_INLINE as usize {
        LEAF_BIT | ((pkt_count as u32) << PKT_CNT_SHIFT) | (pkt_start as u32)
    } else {
        let ov_idx = overflow.len() as u32;
        overflow.push((pkt_start as u32, pkt_count as u32));
        LEAF_BIT | (31u32 << PKT_CNT_SHIFT) | ov_idx
    }
}

#[inline(always)]
pub(crate) fn decode_leaf(child: u32, overflow: &[(u32, u32)]) -> (usize, usize) {
    let cnt_bits = (child >> PKT_CNT_SHIFT) & 31;
    let payload = (child & PKT_START_MASK) as usize;
    if cnt_bits < 31 {
        (payload, cnt_bits as usize)
    } else {
        let (s, c) = overflow[payload];
        (s as usize, c as usize)
    }
}
