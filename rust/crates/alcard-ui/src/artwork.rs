//! Themed Alcard artwork and bounded decoding for local PNG icons.
use crate::{
    icons::IconKind,
    theme::{IconStyle, Theme},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    fs::OpenOptions,
    io::{Cursor, Read},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::{Component, Path, PathBuf},
};
use tiny_skia::{ColorU8, Pixmap, PixmapPaint, Transform};

const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_SIDE: u32 = 256;
const MAX_PIXELS: usize = MAX_SIDE as usize * MAX_SIDE as usize;
const MAX_DECODE_BYTES: usize = MAX_PIXELS * 4;
const DECODER_LIMIT: usize = 1024 * 1024;
const MAX_CHUNKS: usize = 256;
pub const MAX_PATH_BYTES: usize = 1024;
pub const MAX_DRAW_SIZE: u32 = 64;

thread_local! {
    static ART: RefCell<Artwork> = RefCell::new(Artwork::default());
}

pub fn clear() {
    ART.with(|art| *art.borrow_mut() = Artwork::default());
}

#[derive(Default)]
struct Artwork {
    theme: Option<String>,
    roots: Vec<PathBuf>,
    images: HashMap<String, Option<Pixmap>>,
}

impl Artwork {
    fn get(&mut self, theme: &str, key: String, width: u32, height: u32) -> Option<&Pixmap> {
        if self.theme.as_deref() != Some(theme) {
            self.images.clear();
            self.roots.clear();
            let user = env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| valid_absolute_path(p))
                .or_else(|| {
                    env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
                });
            if let Some(root) = user {
                if Path::new(theme).file_name() == Some(std::ffi::OsStr::new(theme)) {
                    self.roots.push(root.join("alcard/themes").join(theme));
                }
                self.roots.push(root.join("alcard/icons"));
            }
            self.roots.push(PathBuf::from("/usr/share/alcard/icons"));
            #[cfg(debug_assertions)]
            if let Ok(root) = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../assets/icons")
                .canonicalize()
            {
                self.roots.push(root);
            }
            self.theme = Some(theme.to_owned());
        }
        let roots = &self.roots;
        self.images
            .entry(key.clone())
            .or_insert_with(|| {
                roots
                    .iter()
                    .find_map(|root| {
                        read_png(&root.join(&key))
                            .filter(|p| p.width() == width && p.height() == height)
                    })
                    .or_else(|| match key.as_str() {
                        "status/battery-frame.png" => decode_png(include_bytes!(
                            "../../../../assets/icons/status/battery-frame.png"
                        )),
                        "status/battery-charging.png" => decode_png(include_bytes!(
                            "../../../../assets/icons/status/battery-charging.png"
                        )),
                        _ => None,
                    })
            })
            .as_ref()
    }
}

pub fn draw_icon(canvas: &mut Pixmap, x: i32, y: i32, size: u32, kind: IconKind, theme: &Theme) {
    if !(1..=MAX_DRAW_SIZE).contains(&size) {
        return;
    }
    let native = if size < 20 { 16 } else { 24 };
    let style = match theme.icon_style {
        IconStyle::Solid => "solid",
        IconStyle::Outline => "outline",
    };
    let key = format!("{style}/{native}x{native}/{}.png", kind.basename());
    ART.with(|art| {
        let mut art = art.borrow_mut();
        if let Some(image) = art.get(&theme.id, key, native, native) {
            let scale = size as f32 / native as f32;
            canvas.draw_pixmap(
                0,
                0,
                image.as_ref(),
                &PixmapPaint::default(),
                Transform::from_row(scale, 0., 0., scale, x as f32, y as f32),
                None,
            );
        }
    });
}

pub fn status_mask(canvas: &mut Pixmap, name: &str, x: i32, y: i32, color: u32, theme_id: &str) {
    let width = if name.starts_with("battery-") { 24 } else { 16 };
    ART.with(|art| {
        let mut art = art.borrow_mut();
        if let Some(mask) = art.get(theme_id, format!("status/{name}.png"), width, 16) {
            let mut tinted = mask.clone();
            for pixel in tinted.pixels_mut() {
                *pixel = ColorU8::from_rgba(
                    (color >> 16) as u8,
                    (color >> 8) as u8,
                    color as u8,
                    pixel.alpha(),
                )
                .premultiply();
            }
            canvas.draw_pixmap(
                x,
                y,
                tinted.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    });
}

pub fn valid_absolute_path(path: &Path) -> bool {
    path.is_absolute()
        && path.as_os_str().as_bytes().len() <= MAX_PATH_BYTES
        && !path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && !path.as_os_str().as_bytes().contains(&0)
}

pub fn read_png(path: &Path) -> Option<Pixmap> {
    if !valid_absolute_path(path) {
        return None;
    }
    // O_PATH follows export links and pins the inode without opening a FIFO
    // or device for I/O. Open only that verified regular file for decoding.
    let target = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    // Stat the pinned inode by path before opening it for I/O.
    let pinned = format!("/proc/self/fd/{}", target.as_raw_fd());
    let metadata = std::fs::metadata(&pinned).ok()?;
    if !metadata.is_file() || metadata.len() < 33 || metadata.len() > MAX_FILE_BYTES as u64 {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(pinned)
        .ok()?;
    let mut data = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    decode_png(&data)
}

/// Validate dimensions before constructing decoder buffers. A bounded chunk
/// walk also rejects animation, missing IEND, partial chunks and trailing data.
fn png_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 33
        || data.len() > MAX_FILE_BYTES
        || &data[..8] != b"\x89PNG\r\n\x1a\n"
        || &data[8..16] != b"\0\0\0\rIHDR"
    {
        return None;
    }
    let width = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(data[20..24].try_into().ok()?);
    if width == 0
        || height == 0
        || width > MAX_SIDE
        || height > MAX_SIDE
        || width as usize * height as usize > MAX_PIXELS
    {
        return None;
    }
    let mut at = 8_usize;
    let mut seen_data = false;
    for _ in 0..MAX_CHUNKS {
        let header = data.get(at..at.checked_add(8)?)?;
        let length = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        let end = at.checked_add(length)?.checked_add(12)?;
        if end > data.len() {
            return None;
        }
        match &header[4..] {
            b"acTL" | b"fcTL" | b"fdAT" => return None,
            b"IHDR" if at != 8 => return None,
            b"IDAT" => seen_data = true,
            b"IEND" => {
                return (seen_data && length == 0 && end == data.len()).then_some((width, height))
            }
            _ => {}
        }
        at = end;
    }
    None
}

fn decode_png(data: &[u8]) -> Option<Pixmap> {
    let (width, height) = png_dimensions(data)?;
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(data),
        png::Limits {
            bytes: DECODER_LIMIT,
        },
    );
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    if reader.info().animation_control.is_some() || reader.info().frame_control.is_some() {
        return None;
    }
    let length = reader.output_buffer_size()?;
    if length == 0 || length > MAX_DECODE_BYTES {
        return None;
    }
    let mut raw = vec![0; length];
    let frame = reader.next_frame(&mut raw).ok()?;
    if frame.width != width
        || frame.height != height
        || frame.bit_depth != png::BitDepth::Eight
        || frame.color_type == png::ColorType::Indexed
        || frame.buffer_size() != width as usize * height as usize * frame.color_type.samples()
    {
        return None;
    }
    // Validate final chunks/checksums rather than accepting a partial image.
    reader.finish().ok()?;
    let mut image = Pixmap::new(width, height)?;
    for (target, sample) in image
        .pixels_mut()
        .iter_mut()
        .zip(raw[..frame.buffer_size()].chunks_exact(frame.color_type.samples()))
    {
        let (r, g, b, a) = match frame.color_type {
            png::ColorType::Grayscale => (sample[0], sample[0], sample[0], 255),
            png::ColorType::GrayscaleAlpha => (sample[0], sample[0], sample[0], sample[1]),
            png::ColorType::Rgb => (sample[0], sample[1], sample[2], 255),
            png::ColorType::Rgba => (sample[0], sample[1], sample[2], sample[3]),
            png::ColorType::Indexed => return None,
        };
        *target = ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Some(image)
}

#[cfg(test)]
#[path = "unit_tests/artwork.rs"]
mod tests;
