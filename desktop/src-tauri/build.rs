//! Draws the window icon when it is missing (the repository holds only text: everything in MacroBuilder arrives
//! through the suggestion box, which takes code files), then runs Tauri's build step.

use std::path::Path;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

/// A 64×64 RGBA PNG: a light frame and an X on a dark ground. Deflate's stored blocks, no compression crate.
fn icon_png() -> Vec<u8> {
    const SIZE: usize = 64;
    let mut raw = Vec::with_capacity(SIZE * (SIZE * 4 + 1));
    for y in 0..SIZE {
        raw.push(0);
        for x in 0..SIZE {
            let edge = x < 4 || y < 4 || x >= SIZE - 4 || y >= SIZE - 4;
            let cross = (x as i32 - y as i32).abs() < 4 || (x as i32 + y as i32 - SIZE as i32).abs() < 4;
            raw.extend_from_slice(if edge || cross { &[232, 234, 240, 255] } else { &[24, 28, 38, 255] });
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let chunk = |out: &mut Vec<u8>, kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&(SIZE as u32).to_be_bytes());
    header.extend_from_slice(&(SIZE as u32).to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn main() {
    let icon = Path::new("icons/icon.png");
    if !icon.exists() {
        std::fs::create_dir_all("icons").expect("icons folder");
        std::fs::write(icon, icon_png()).expect("window icon");
    }
    tauri_build::build();
}
