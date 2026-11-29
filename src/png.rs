use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crc32fast::Hasher;
use flate2::write::ZlibEncoder;
use flate2::Compression;

/// Encodes a top-down 32-bit BGRA framebuffer (from a Win32 DIBSection) into a standard RGBA PNG file.
pub fn save_bgra_png(path: &Path, width: u32, height: u32, bgra_pixels: &[u32]) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("Cannot save empty image".into());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
    }

    let file = File::create(path).map_err(|e| format!("create png file: {e}"))?;
    let mut w = BufWriter::new(file);

    // PNG signature
    w.write_all(&[137, 80, 78, 71, 13, 10, 26, 10])
        .map_err(|e| format!("write sig: {e}"))?;

    // IHDR chunk
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type: RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_chunk(&mut w, b"IHDR", &ihdr)?;

    // Build raw scanlines with filter byte 0 (None)
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..height as usize {
        raw.push(0u8);
        let row_start = y * (width as usize);
        for x in 0..width as usize {
            let px = bgra_pixels.get(row_start + x).copied().unwrap_or(0);
            let b = (px & 0xFF) as u8;
            let g = ((px >> 8) & 0xFF) as u8;
            let r = ((px >> 16) & 0xFF) as u8;
            raw.push(r);
            raw.push(g);
            raw.push(b);
            raw.push(255); // opaque window framebuffer
        }
    }

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw).map_err(|e| format!("zlib write: {e}"))?;
    let compressed = enc.finish().map_err(|e| format!("zlib finish: {e}"))?;
    write_chunk(&mut w, b"IDAT", &compressed)?;
    write_chunk(&mut w, b"IEND", &[])?;
    w.flush().map_err(|e| format!("flush png: {e}"))?;
    Ok(())
}

fn write_chunk<W: Write>(w: &mut W, chunk_type: &[u8; 4], data: &[u8]) -> Result<(), String> {
    let len = data.len() as u32;
    w.write_all(&len.to_be_bytes())
        .map_err(|e| format!("write chunk len: {e}"))?;
    w.write_all(chunk_type)
        .map_err(|e| format!("write chunk type: {e}"))?;
    w.write_all(data)
        .map_err(|e| format!("write chunk data: {e}"))?;

    let mut crc = Hasher::new();
    crc.update(chunk_type);
    crc.update(data);
    let sum = crc.finalize();
    w.write_all(&sum.to_be_bytes())
        .map_err(|e| format!("write chunk crc: {e}"))?;
    Ok(())
}
