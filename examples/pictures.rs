//! Pictures in the terminal's own scrollback or fullscreen.
//!
//! ```sh
//! cargo run --release --example pictures --features image -- photo.jpg
//! ```

use std::io::Cursor;
use std::path::Path;
use std::rc::Rc;

use image::{ImageFormat, Rgba, RgbaImage};
use inkfish::{
    Element, Handled, Image, List, Mode, Options, Picture, Scope, Text, View, component, run,
};

#[derive(Clone, PartialEq)]
struct Shot {
    name: String,
    picture: Picture,
}

fn gallery(cx: &mut Scope, shots: &Rc<[Shot]>) -> Element {
    let feed = cx.use_feed(|| shots.to_vec());
    let app = cx.use_app();
    let screen = cx.use_screen();
    let list = cx.use_list();
    let is_fullscreen = screen.mode() == Mode::Fullscreen;
    let mut keys = vec!["f  fullscreen", "q  quit"];
    if is_fullscreen {
        keys = vec!["f  back", "↑↓ scroll", "q  quit"];
    }
    let footer = View::row()
        .rigid()
        .gap(3)
        .padding_x(1)
        .children(shots.iter().take(4).map(thumbnail))
        .child(View::column().children(keys.into_iter().map(|key| Text::new(key).dim())));
    View::column()
        .grow()
        .gap(1)
        .child(
            List::new(feed, |_, shot| card(shot))
                .gap(1)
                .handle(list)
                .scrollbar(true),
        )
        .child(footer)
        .focus(true)
        .on_key(move |key| {
            if key.is("q") {
                app.exit();
            } else if key.is("f") && is_fullscreen {
                screen.set_mode(Mode::Inline);
            } else if key.is("f") {
                screen.set_mode(Mode::Fullscreen);
            } else if key.is("up") {
                list.scroll(-1);
            } else if key.is("down") {
                list.scroll(1);
            } else {
                return Handled::No;
            }
            Handled::Yes
        })
        .into()
}

fn card(shot: &Shot) -> Element {
    let (width, height) = shot.picture.size();
    View::column()
        .padding_x(1)
        .child(
            View::row()
                .gap(1)
                .child(Text::new(shot.name.as_str()).bold())
                .child(Text::new(format!("{width} × {height}")).dim()),
        )
        .child(
            Image::new(&shot.picture)
                .alt(&shot.name)
                .max_width(60)
                .max_height(16),
        )
        .into()
}

fn thumbnail(shot: &Shot) -> Element {
    Image::new(&shot.picture)
        .alt(&shot.name)
        .max_width(10)
        .max_height(3)
        .into()
}

/// A sphere on nothing, for want of a file.
fn sphere() -> Result<Shot, Box<dyn std::error::Error>> {
    const SIDE: u32 = 320;
    let image = RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let place = |at: u32| (f64::from(at) + 0.5) / f64::from(SIDE) * 2.0 - 1.0;
        let (x, y) = (place(x), place(y));
        let Some(depth) = Some(1.0 - x * x - y * y).filter(|depth| *depth > 0.0) else {
            return Rgba([0; 4]);
        };
        let light = ((depth.sqrt() * 0.7 - x * 0.4 - y * 0.6).max(0.0) + 0.12).min(1.0);
        let shade = |channel: f64| (channel * light) as u8;
        Rgba([shade(250.0), shade(140.0), shade(90.0), 255])
    });
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(Shot {
        name: "a sphere".to_owned(),
        picture: Picture::new(bytes.into_inner())?,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = Options::default();
    let mut shots = Vec::new();
    for arg in std::env::args().skip(1) {
        if arg == "--fullscreen" {
            options.mode = Mode::Fullscreen;
            continue;
        }
        let picture = Picture::open(&arg).map_err(|error| format!("{arg}: {error}"))?;
        let name = Path::new(&arg).file_name().unwrap_or_default();
        shots.push(Shot {
            name: name.to_string_lossy().into_owned(),
            picture,
        });
    }
    if shots.is_empty() {
        shots.push(sphere()?);
    }
    run(component(gallery, Rc::from(shots)), options)?;
    Ok(())
}
