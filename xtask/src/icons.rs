//! Renders the brand's drawings into what each system, the window and the tray load.
use crate::quill::{Picture, Pose};
use anyhow::Context as _;
use resvg::{tiny_skia, usvg};
use std::{fs, path::Path};
use tracel_xtask::prelude::*;

/// The sizes Windows picks an icon from, for every place and scale it shows one.
const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
/// Up to this size the simplified drawing stays sharper than the detailed one.
const SMALL: u32 = 40;
/// The sizes of a tray icon, from a display at 100 % to one at 400 %.
const TRAY: [u32; 8] = [16, 20, 24, 28, 32, 40, 48, 64];

/// The side the detailed drawing is made at, before it is reduced.
const LARGE: u32 = 1024;

#[macros::declare_command_args(None, None)]
pub struct IconsArgs {}

/// `drawing` on a square of `size` pixels.
fn render(drawing: &usvg::Tree, size: u32) -> anyhow::Result<tiny_skia::Pixmap> {
    let mut pixels = tiny_skia::Pixmap::new(size, size).context("empty icon")?;
    let scale = size as f32 / drawing.size().width();
    resvg::render(
        drawing,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    Ok(pixels)
}

/// The quill and its star on a clear square, as the application draws them.
fn quill() -> Picture {
    let side = LARGE as f32;
    let pose = Pose {
        middle: [side * 0.53, side * 0.482],
        length: side * 0.86,
        lean: 0.60,
        breeze: 0.0,
        time: 0.0,
    };
    // The moment the star passes the lit side, its trail across the quill.
    let (turns, soft) = (0.43, 0.8);
    let mut picture = Picture::default();
    pose.magic(&mut picture, turns, false, soft);
    pose.quill(&mut picture, soft);
    pose.magic(&mut picture, turns, true, soft);
    picture
}

/// Paints `picture` over `pixels`.
fn paint(picture: &Picture, pixels: &mut tiny_skia::Pixmap) {
    let size = [pixels.width() as usize, pixels.height() as usize];
    let painted = picture.painted(size, 1.0);
    let under = pixels.data_mut().as_chunks_mut::<4>().0;
    for (pixel, over) in under.iter_mut().zip(painted) {
        for part in 0..4 {
            let mixed = over[part] * 255.0 + f32::from(pixel[part]) * (1.0 - over[3]);
            pixel[part] = mixed.round() as u8;
        }
    }
}

/// `drawing` reduced to `size` pixels, each the mean of those it covers.
fn reduce(drawing: &tiny_skia::Pixmap, size: u32) -> anyhow::Result<tiny_skia::Pixmap> {
    let mut pixels = tiny_skia::Pixmap::new(size, size).context("empty icon")?;
    let from = drawing.width();
    let covered = |at: u32| at * from / size..((at + 1) * from).div_ceil(size);
    for (i, pixel) in pixels
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (columns, rows) = (covered(i as u32 % size), covered(i as u32 / size));
        let count = (columns.len() * rows.len()) as u32;
        for (part, mean) in pixel.iter_mut().enumerate() {
            let sum: u32 = rows
                .clone()
                .flat_map(|y| columns.clone().map(move |x| (y * from + x) as usize * 4))
                .map(|at| u32::from(drawing.data()[at + part]))
                .sum();
            *mean = ((sum + count / 2) / count) as u8;
        }
    }
    Ok(pixels)
}

/// The macOS icon: PNGs one after the other, each behind its kind and length.
fn icns(detailed: &tiny_skia::Pixmap, small: &usvg::Tree) -> anyhow::Result<Vec<u8>> {
    // 16 and 32 points, then 128 to 512, each also at twice its pixels.
    let kinds = [
        (b"icp4", 16),
        (b"icp5", 32),
        (b"ic11", 32),
        (b"ic12", 64),
        (b"ic07", 128),
        (b"ic13", 256),
        (b"ic08", 256),
        (b"ic14", 512),
        (b"ic09", 512),
        (b"ic10", LARGE),
    ];
    let mut images = Vec::new();
    for (kind, size) in kinds {
        let pixels = if size <= SMALL {
            render(small, size)?
        } else {
            reduce(detailed, size)?
        };
        let png = pixels.encode_png()?;
        images.extend_from_slice(kind);
        images.extend_from_slice(&(u32::try_from(png.len())? + 8).to_be_bytes());
        images.extend_from_slice(&png);
    }
    let mut icon = b"icns".to_vec();
    icon.extend_from_slice(&(u32::try_from(images.len())? + 8).to_be_bytes());
    icon.append(&mut images);
    Ok(icon)
}

pub fn handle(_: IconsArgs) -> anyhow::Result<()> {
    let brand = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/brand");
    let read = |name: &str| -> anyhow::Result<usvg::Tree> {
        let path = brand.join(name).with_extension("svg");
        let svg = fs::read(&path).with_context(|| path.display().to_string())?;
        Ok(usvg::Tree::from_data(&svg, &usvg::Options::default())?)
    };
    // The capsule behind the quill, then the light on its glass.
    let mut detailed = render(&read("gachascribe-back")?, LARGE)?;
    paint(&quill(), &mut detailed);
    detailed.draw_pixmap(
        0,
        0,
        render(&read("gachascribe-front")?, LARGE)?.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        tiny_skia::Transform::identity(),
        None,
    );
    let small = read("gachascribe-small")?;
    let trays = ["gachascribe-tray", "gachascribe-tray-recording"];
    let drawn = [read(trays[0])?, read(trays[1])?];
    let icon =
        |name: &str, sizes: &[u32], drawing: &dyn Fn(u32) -> anyhow::Result<tiny_skia::Pixmap>| {
            let mut icon = ico::IconDir::new(ico::ResourceType::Icon);
            for size in sizes {
                let png = drawing(*size)?.encode_png()?;
                let image = ico::IconImage::read_png(png.as_slice())?;
                icon.add_entry(if *size == 256 {
                    ico::IconDirEntry::encode_as_png(&image)?
                } else {
                    // Parts of the shell read only bitmaps below 256 pixels.
                    ico::IconDirEntry::encode_as_bmp(&image)?
                });
            }
            icon.write(fs::File::create(brand.join(name).with_extension("ico"))?)?;
            anyhow::Ok(())
        };
    icon("gachascribe", &SIZES, &|size| {
        if size <= SMALL {
            render(&small, size)
        } else {
            reduce(&detailed, size)
        }
    })?;
    for (name, drawing) in trays.into_iter().zip(&drawn) {
        icon(name, &TRAY, &|size| render(drawing, size))?;
    }
    for (name, pixels) in [
        ("gachascribe-tray.png", render(&drawn[0], 64)?),
        ("gachascribe-tray-recording.png", render(&drawn[1], 64)?),
        ("gachascribe.png", reduce(&detailed, 256)?),
        ("gachascribe-small.png", render(&small, 128)?),
    ] {
        fs::write(brand.join(name), pixels.encode_png()?)?;
    }
    fs::write(brand.join("gachascribe.icns"), icns(&detailed, &small)?)?;
    println!("Icons written to {}", brand.display());
    Ok(())
}
