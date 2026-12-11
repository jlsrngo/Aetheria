//! OPC ZIP writer (CRC-32 + Deflate method = 8).
use crate::print::PrintError;

use super::deflate::deflate_rfc1951;

// ============================================================================
// Pure-Rust OPC ZIP Writer (CRC-32 + Deflate method = 8)
// ============================================================================

const fn make_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const CRC32_TABLE: [u32; 256] = make_crc32_table();

pub(crate) fn zip_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = (crc >> 8) ^ CRC32_TABLE[((crc ^ u32::from(b)) & 0xFF) as usize];
    }
    !crc
}

pub(crate) fn write_zip(entries: &[(&str, &[u8])]) -> crate::print::Result<Vec<u8>> {
    if entries.len() > u16::MAX as usize {
        return Err(PrintError::Export(
            "too many ZIP entries for standard 32-bit archive".into(),
        ));
    }

    let mut zip = Vec::with_capacity(entries.iter().map(|(_, d)| d.len() / 2 + 128).sum());
    let mut central = Vec::with_capacity(entries.len() * 96);

    for &(name, data) in entries {
        let nb = name.as_bytes();
        let name_len = u16::try_from(nb.len())
            .map_err(|_| PrintError::Export(format!("ZIP entry name too long: '{name}'")))?;
        let uncomp_len = u32::try_from(data.len())
            .map_err(|_| PrintError::Export(format!("ZIP entry '{name}' exceeds 4 GiB")))?;
        let comp = deflate_rfc1951(data);
        let comp_len = u32::try_from(comp.len())
            .map_err(|_| PrintError::Export(format!("compressed '{name}' exceeds 4 GiB")))?;
        let local_off = u32::try_from(zip.len())
            .map_err(|_| PrintError::Export("ZIP archive exceeds 4 GiB".into()))?;

        let crc = zip_crc32(data);
        let flags: u16 = if name.is_ascii() { 0x0000 } else { 0x0800 };
        let method: u16 = 8; // Deflate
        let dos_time: u16 = 0x0000; // 00:00:00
        let dos_date: u16 = 0x0021; // 1980-01-01 (valid calendar date)

        // Local file header
        zip.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&flags.to_le_bytes());
        zip.extend_from_slice(&method.to_le_bytes());
        zip.extend_from_slice(&dos_time.to_le_bytes());
        zip.extend_from_slice(&dos_date.to_le_bytes());
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&comp_len.to_le_bytes());
        zip.extend_from_slice(&uncomp_len.to_le_bytes());
        zip.extend_from_slice(&name_len.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(nb);
        zip.extend_from_slice(&comp);

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&flags.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&dos_time.to_le_bytes());
        central.extend_from_slice(&dos_date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&comp_len.to_le_bytes());
        central.extend_from_slice(&uncomp_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_off.to_le_bytes());
        central.extend_from_slice(nb);
    }

    let cd_off = u32::try_from(zip.len())
        .map_err(|_| PrintError::Export("ZIP central directory offset exceeds 4 GiB".into()))?;
    let cd_len = u32::try_from(central.len())
        .map_err(|_| PrintError::Export("ZIP central directory exceeds 4 GiB".into()))?;
    let n_entries = entries.len() as u16;

    zip.extend_from_slice(&central);
    zip.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&n_entries.to_le_bytes());
    zip.extend_from_slice(&n_entries.to_le_bytes());
    zip.extend_from_slice(&cd_len.to_le_bytes());
    zip.extend_from_slice(&cd_off.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    Ok(zip)
}
