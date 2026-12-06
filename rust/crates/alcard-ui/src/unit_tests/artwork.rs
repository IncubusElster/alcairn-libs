use super::*;
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = env::temp_dir().join(format!(
            "alcard-icons-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rgba(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&color.repeat(width as usize * height as usize))
        .unwrap();
    writer.finish().unwrap();
    data
}

fn chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    // Small test-fixture CRC, so malformed-input tests do not depend on
    // a new production dependency or on disabling PNG checksums.
    let mut crc = !0_u32;
    for byte in kind.iter().chain(payload) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320_u32 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    let mut data = Vec::new();
    data.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    data.extend_from_slice(kind);
    data.extend_from_slice(payload);
    data.extend_from_slice(&(!crc).to_be_bytes());
    data
}

#[test]
fn rejects_truncation_bad_checksums_oversized_dimensions_animation_and_chunk_flood() {
    let valid = rgba(2, 1, [23, 85, 180, 255]);
    assert!(decode_png(&valid).is_some());
    for length in 0..valid.len() {
        assert!(
            decode_png(&valid[..length]).is_none(),
            "accepted partial PNG of {length} bytes"
        );
    }
    let mut corrupt = valid.clone();
    corrupt[31] ^= 1;
    assert!(decode_png(&corrupt).is_none());
    for (width, height) in [
        (0, 1),
        (1, 0),
        (MAX_SIDE + 1, 1),
        (1, MAX_SIDE + 1),
        (u32::MAX, u32::MAX),
    ] {
        let mut header = valid[16..29].to_vec();
        header[..4].copy_from_slice(&width.to_be_bytes());
        header[4..8].copy_from_slice(&height.to_be_bytes());
        let mut oversized = valid[..8].to_vec();
        oversized.extend_from_slice(&chunk(b"IHDR", &header));
        oversized.extend_from_slice(&valid[33..]);
        assert!(decode_png(&oversized).is_none());
    }
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(decode_png(&trailing).is_none());
    assert!(decode_png(&vec![0; MAX_FILE_BYTES + 1]).is_none());

    let mut animated = Vec::new();
    let mut encoder = png::Encoder::new(&mut animated, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_animated(1, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[1, 2, 3, 255]).unwrap();
    writer.finish().unwrap();
    assert!(decode_png(&animated).is_none());

    let mut flooded = valid[..33].to_vec();
    for _ in 0..MAX_CHUNKS {
        flooded.extend_from_slice(&chunk(b"npAd", &[]));
    }
    flooded.extend_from_slice(&valid[33..]);
    assert!(png_dimensions(&flooded).is_none());
}

#[test]
fn alpha_palette_and_grayscale_are_preserved() {
    let image = decode_png(&rgba(8, 4, [200, 100, 50, 128])).unwrap();
    let pixel = image.pixels()[0];
    assert_eq!(
        (pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()),
        (100, 50, 25, 128)
    );
    let mut indexed = Vec::new();
    let mut encoder = png::Encoder::new(&mut indexed, 2, 1);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(vec![250, 10, 30, 20, 200, 100]);
    encoder.set_trns(vec![0, 255]);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[0, 1]).unwrap();
    writer.finish().unwrap();
    let image = decode_png(&indexed).unwrap();
    assert_eq!((image.pixels()[0].red(), image.pixels()[0].alpha()), (0, 0));
    assert_eq!(
        (image.pixels()[1].green(), image.pixels()[1].alpha()),
        (200, 255)
    );

    let mut gray = Vec::new();
    let mut encoder = png::Encoder::new(&mut gray, 1, 1);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Sixteen);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[0x80, 0]).unwrap();
    writer.finish().unwrap();
    let pixel = decode_png(&gray).unwrap().pixels()[0];
    assert_eq!(
        (pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()),
        (128, 128, 128, 255)
    );
}

#[test]
fn compressed_text_is_not_expanded_into_icon_memory() {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .add_ztxt_chunk("ignored".into(), "x".repeat(DECODER_LIMIT * 2))
        .unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[1, 2, 3, 255]).unwrap();
    writer.finish().unwrap();
    assert!(data.len() < MAX_FILE_BYTES);
    let image = decode_png(&data).unwrap();
    assert_eq!((image.width(), image.height()), (1, 1));
}

#[test]
fn artwork_uses_exact_native_dimensions_and_falls_back_per_file() {
    let temp = Temp::new();
    let name = "solid/16x16/terminal.png";
    temp.write(&format!("override/{name}"), &rgba(24, 24, [1, 2, 3, 255]));
    temp.write(&format!("default/{name}"), &rgba(16, 16, [77, 88, 99, 255]));
    let mut art = Artwork {
        theme: Some("classic".into()),
        roots: vec![temp.0.join("override"), temp.0.join("default")],
        ..Default::default()
    };
    assert_eq!(
        art.get("classic", name.into(), 16, 16).unwrap().pixels()[0].red(),
        77
    );
    temp.write(&format!("override/{name}"), &rgba(16, 16, [42, 9, 0, 255]));
    art.images.clear();
    assert_eq!(
        art.get("classic", name.into(), 16, 16).unwrap().pixels()[0].red(),
        42
    );
}

#[test]
fn battery_masks_are_available_without_installed_shell_artwork() {
    let mut art = Artwork {
        theme: Some("stock".into()),
        ..Default::default()
    };
    for name in ["battery-frame", "battery-charging"] {
        let mask = art
            .get("stock", format!("status/{name}.png"), 24, 16)
            .unwrap();
        assert_eq!((mask.width(), mask.height()), (24, 16));
        assert!(mask.pixels().iter().any(|pixel| pixel.alpha() != 0));
    }
}
