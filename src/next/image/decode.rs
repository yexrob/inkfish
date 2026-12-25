//! From an encoded picture to what the terminal is given.

use super::{Data, Grid};
use crate::Color;

/// Two pixels for each cell, one above the other. `None` lets the background
/// through.
pub(in crate::next) struct Blocks {
    pub(super) columns: usize,
    /// The upper and lower color of each cell, row by row.
    pub(super) cells: Vec<[Option<Color>; 2]>,
}

#[cfg(feature = "image")]
pub(super) use codecs::{blocks, png};

/// Without the codecs there is no [`super::Picture`] to begin with.
#[cfg(not(feature = "image"))]
pub(super) fn png(_: &Data, _: Grid, _: (u16, u16)) -> Option<Vec<u8>> {
    None
}

#[cfg(not(feature = "image"))]
pub(super) fn blocks(_: &Data, _: Grid, _: (u16, u16)) -> Option<Blocks> {
    None
}

#[cfg(feature = "image")]
mod codecs {
    use std::fs::File;
    use std::io::{BufRead, BufReader, Cursor, Seek};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use image::codecs::png::{CompressionType, FilterType as Filter, PngEncoder};
    use image::imageops::{self, FilterType};
    use image::metadata::Orientation;
    use image::{
        DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageError, ImageReader,
        ImageResult, Limits, RgbaImage,
    };

    use super::super::{Picture, PictureError, Source, contain};
    use super::{Blocks, Color, Data, Grid};

    const LONGEST_SIDE: u32 = 32_768;
    /// Bytes a decoder may use, and a decoded picture.
    const MOST_MEMORY: u64 = 256 << 20;

    impl Picture {
        /// The picture encoded in `bytes`.
        pub fn new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, PictureError> {
            Self::from_source(Source::Bytes(bytes.into()))
        }

        /// The picture in a file, which is read again when it is shown.
        pub fn open(path: impl Into<PathBuf>) -> Result<Self, PictureError> {
            Self::from_source(Source::File(path.into()))
        }

        fn from_source(source: Source) -> Result<Self, PictureError> {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let size = natural_size(&source).map_err(|error| match error {
                ImageError::IoError(error) => PictureError::Read(error),
                error => PictureError::Decode(error.to_string()),
            })?;
            Ok(Self(Arc::new(Data {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                source,
                size,
            })))
        }
    }

    trait Input: BufRead + Seek {}
    impl<T: BufRead + Seek> Input for T {}

    fn decoder(source: &Source) -> ImageResult<impl ImageDecoder> {
        let input: Box<dyn Input> = match source {
            Source::Bytes(bytes) => Box::new(Cursor::new(bytes.clone())),
            Source::File(path) => Box::new(BufReader::new(File::open(path)?)),
        };
        let mut reader = ImageReader::new(input).with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(LONGEST_SIDE);
        limits.max_image_height = Some(LONGEST_SIDE);
        limits.max_alloc = Some(MOST_MEMORY);
        reader.limits(limits.clone());
        let decoder = reader.into_decoder()?;
        limits.reserve(decoder.total_bytes())?;
        Ok(decoder)
    }

    fn is_sideways(orientation: Orientation) -> bool {
        use Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
        matches!(
            orientation,
            Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH
        )
    }

    fn natural_size(source: &Source) -> ImageResult<(u32, u32)> {
        let mut decoder = decoder(source)?;
        let (width, height) = decoder.dimensions();
        Ok(if is_sideways(decoder.orientation()?) {
            (height, width)
        } else {
            (width, height)
        })
    }

    fn scaled(data: &Data, size: (u32, u32), filter: FilterType) -> ImageResult<RgbaImage> {
        let mut decoder = decoder(&data.source)?;
        let orientation = decoder.orientation()?;
        let image = DynamicImage::from_decoder(decoder)?;
        let (width, height) = if is_sideways(orientation) {
            (size.1, size.0)
        } else {
            size
        };
        let has_alpha = image.color().has_alpha();
        let mut image = image.into_rgba8();
        if (width, height) != image.dimensions() {
            // Colors below transparent pixels must not bleed into the others.
            if has_alpha {
                for pixel in image.pixels_mut() {
                    let alpha = u16::from(pixel[3]);
                    for channel in &mut pixel.0[..3] {
                        *channel = (u16::from(*channel) * alpha / 255) as u8;
                    }
                }
            }
            image = imageops::resize(&image, width, height, filter);
            if has_alpha {
                for pixel in image.pixels_mut().filter(|pixel| pixel[3] > 0) {
                    let alpha = u16::from(pixel[3]);
                    for channel in &mut pixel.0[..3] {
                        *channel = (u16::from(*channel) * 255 / alpha).min(255) as u8;
                    }
                }
            }
        }
        let mut image = DynamicImage::ImageRgba8(image);
        image.apply_orientation(orientation);
        Ok(image.into_rgba8())
    }

    /// A PNG that fills `grid` exactly, so that the terminal does not scale it.
    pub(crate) fn png(data: &Data, grid: Grid, cell: (u16, u16)) -> Option<Vec<u8>> {
        let bounds = grid.pixels(cell);
        let image = scaled(data, contain(data.size, bounds), FilterType::Lanczos3).ok()?;
        let mut canvas = RgbaImage::new(bounds.0, bounds.1);
        imageops::replace(&mut canvas, &image, 0, 0);
        let mut output = Vec::new();
        PngEncoder::new_with_quality(&mut output, CompressionType::Fast, Filter::Adaptive)
            .write_image(&canvas, bounds.0, bounds.1, ExtendedColorType::Rgba8)
            .ok()?;
        Some(output)
    }

    pub(crate) fn blocks(data: &Data, grid: Grid, cell: (u16, u16)) -> Option<Blocks> {
        let (columns, rows) = (u32::from(grid.columns), u32::from(grid.rows) * 2);
        let shown = contain(data.size, grid.pixels(cell));
        let half = |pixels: u32, half_cell: f64, most| {
            ((f64::from(pixels) / half_cell).round() as u32).clamp(1, most)
        };
        let size = (
            half(shown.0, f64::from(cell.0), columns),
            half(shown.1, f64::from(cell.1) / 2.0, rows),
        );
        let image = scaled(data, size, FilterType::Triangle).ok()?;
        let color = |x, y| {
            let [r, g, b, alpha] = image.get_pixel_checked(x, y)?.0;
            (alpha >= 128).then_some(Color::Rgb(r, g, b))
        };
        Some(Blocks {
            columns: columns as usize,
            cells: (0..rows)
                .step_by(2)
                .flat_map(|y| (0..columns).map(move |x| (x, y)))
                .map(|(x, y)| [color(x, y), color(x, y + 1)])
                .collect(),
        })
    }

    #[cfg(test)]
    mod tests {
        use image::{ImageFormat, Rgba};

        use super::*;

        fn encoded(image: &RgbaImage, format: ImageFormat) -> Vec<u8> {
            let mut bytes = Cursor::new(Vec::new());
            image.write_to(&mut bytes, format).unwrap();
            bytes.into_inner()
        }

        const CELL: (u16, u16) = (10, 20);
        const RED: Rgba<u8> = Rgba([255, 0, 0, 255]);

        #[test]
        fn what_is_sent_fills_the_cells_and_leaves_the_rest_clear() {
            let source = RgbaImage::from_pixel(35, 45, RED);
            let picture = Picture::new(encoded(&source, ImageFormat::Png)).unwrap();
            let grid = Grid::fit(picture.size(), CELL, (None, None));
            let png = png(&picture.0, grid, CELL).unwrap();
            let sent = image::load_from_memory(&png).unwrap().into_rgba8();
            assert_eq!(sent.dimensions(), (40, 60));
            assert_eq!(*sent.get_pixel(34, 44), RED);
            assert_eq!(sent.get_pixel(35, 44)[3], 0);
            assert_eq!(sent.get_pixel(34, 45)[3], 0);
        }

        #[test]
        fn each_cell_shows_two_pixels() {
            let blue = Rgba([0, 0, 255, 255]);
            // As large as the blocks, so that no colors are mixed.
            let source = RgbaImage::from_fn(2, 3, |_, y| if y < 1 { RED } else { blue });
            let picture = Picture::new(encoded(&source, ImageFormat::Png)).unwrap();
            let grid = Grid::fit(picture.size(), (1, 2), (None, None));
            assert_eq!((grid.columns, grid.rows), (2, 2));
            let blocks = blocks(&picture.0, grid, (1, 2)).unwrap();
            let top = [Some(Color::Rgb(255, 0, 0)), Some(Color::Rgb(0, 0, 255))];
            let bottom = [Some(Color::Rgb(0, 0, 255)), None];
            assert_eq!(blocks.cells, [top, top, bottom, bottom]);
        }

        #[test]
        fn hidden_colors_do_not_bleed_into_visible_ones() {
            let hidden = Rgba([0, 255, 0, 0]);
            let source = RgbaImage::from_fn(64, 64, |x, _| if x % 2 == 0 { RED } else { hidden });
            let picture = Picture::new(encoded(&source, ImageFormat::Png)).unwrap();
            let small = scaled(&picture.0, (16, 16), FilterType::Triangle).unwrap();
            assert!(small.pixels().all(|pixel| pixel[1] < 8), "green shows");
        }

        #[test]
        fn a_photo_taken_sideways_stands_upright() {
            // A JPEG whose Exif says to turn it by 90 degrees.
            let source = RgbaImage::from_fn(40, 20, |x, _| if x < 20 { RED } else { Rgba([0; 4]) });
            let rgb = DynamicImage::ImageRgba8(source).into_rgb8();
            let mut bytes = Cursor::new(Vec::new());
            rgb.write_to(&mut bytes, ImageFormat::Jpeg).unwrap();
            let mut bytes = bytes.into_inner();
            let exif = b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
            bytes.splice(2..2, exif.iter().copied());
            let picture = Picture::new(bytes).unwrap();
            assert_eq!(picture.size(), (20, 40));
            let upright = scaled(&picture.0, (20, 40), FilterType::Triangle).unwrap();
            assert!(upright.get_pixel(10, 5)[0] > 200);
            assert!(upright.get_pixel(10, 35)[0] < 50);
        }

        #[test]
        fn what_is_not_a_picture_is_refused() {
            let refused = |bytes: &[u8]| Picture::new(bytes).unwrap_err();
            assert!(matches!(refused(b"hello"), PictureError::Decode(_)));
            let missing = Picture::open("no/such/picture.png").unwrap_err();
            assert!(matches!(missing, PictureError::Read(_)));
        }
    }
}
