//! A picture is split into cell-high strips so ordinary incremental painting,
//! clipping and scrolling also work for partially visible pictures.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{imageops, ImageReader, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    Kitty,
    Iterm,
    Blocks,
    Off,
}

impl Mode {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "kitty" => Self::Kitty,
            "iterm" => Self::Iterm,
            "blocks" => Self::Blocks,
            "off" => Self::Off,
            "auto" => {
                let term = env::var("TERM").unwrap_or_default();
                let program = env::var("TERM_PROGRAM").unwrap_or_default();
                if env::var_os("TMUX").is_some()
                    || term.starts_with("screen")
                    || term.starts_with("tmux")
                {
                    Self::Blocks
                } else if matches!(term.as_str(), "xterm-kitty" | "xterm-ghostty")
                    || program == "ghostty"
                {
                    Self::Kitty
                } else if matches!(program.as_str(), "iTerm.app" | "WezTerm") {
                    Self::Iterm
                } else {
                    Self::Blocks
                }
            }
            _ => return None,
        })
    }
}

pub(super) struct Graphics {
    pub sources: images::Images,
    pub mode: Mode,
    pub dark: bool,
    cache: HashMap<(String, usize), Vec<Rc<Strip>>>,
    rows: usize,
}

impl Default for Graphics {
    fn default() -> Self {
        let light = env::var("COLORFGBG")
            .ok()
            .and_then(|s| s.rsplit(';').next()?.parse::<u8>().ok())
            .is_some_and(|n| matches!(n, 7 | 15 | 231 | 248..=255));
        Self {
            sources: Default::default(),
            mode: env::var("VIMACS_IMAGES")
                .ok()
                .and_then(|s| Mode::from_name(&s))
                .unwrap_or_else(|| Mode::from_name("auto").unwrap()),
            dark: !light,
            cache: Default::default(),
            rows: 0,
        }
    }
}

impl Graphics {
    pub fn begin(&mut self, path: Option<&Path>) {
        self.sources.begin(path);
        self.rows = 0;
    }
    pub fn finish(&mut self) {
        self.sources.finish();
        self.cache
            .retain(|(url, _), _| self.sources.get(url).is_some());
    }
    pub fn clear(&mut self) {
        self.sources = Default::default();
        self.cache.clear();
    }
    pub fn picture(&mut self, url: &str, width: usize) -> Option<&[Rc<Strip>]> {
        if self.mode == Mode::Off || self.rows >= 512 {
            return None;
        }
        let width = width.min(120);
        let key = (url.to_owned(), width);
        if !self.cache.contains_key(&key) {
            let item = self.sources.get(url)?;
            let rgba = decode(item, width as u32 * 8)?;
            let strips = encode(rgba, self.mode);
            self.cache.insert(key.clone(), strips);
        }
        let result = self.cache.get(&key)?;
        self.rows += result.len();
        Some(result)
    }
}

fn decode(item: &images::Image, max_width: u32) -> Option<RgbaImage> {
    let fit = |w: f32, h: f32| {
        let scale = (max_width as f32 / w).min(384.0 / h).min(1.0);
        (
            (w * scale).round().clamp(1.0, max_width as f32) as u32,
            (h * scale).round().clamp(1.0, 384.0) as u32,
        )
    };
    if item.mime == "image/svg+xml" {
        // Never allow an SVG to resolve another file, URL or embedded image.
        let opts = usvg::Options {
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_string: Box::new(|_, _| None),
                resolve_data: Box::new(|_, _, _| None),
            },
            ..Default::default()
        };
        let tree = usvg::Tree::from_data(&item.data, &opts).ok()?;
        let size = tree.size();
        let (w, h) = fit(size.width(), size.height());
        let mut pixels = tiny_skia::Pixmap::new(w, h)?;
        let scale =
            tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
        resvg::render(&tree, scale, &mut pixels.as_mut());
        return Some(RgbaImage::from_fn(w, h, |x, y| {
            let p = pixels.pixel(x, y).unwrap().demultiply();
            image::Rgba([p.red(), p.green(), p.blue(), p.alpha()])
        }));
    }
    let mut reader = ImageReader::new(io::Cursor::new(&item.data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let source = reader.decode().ok()?;
    let (w, h) = fit(source.width() as f32, source.height() as f32);
    Some(source.thumbnail_exact(w, h).into_rgba8())
}

pub(super) struct Strip {
    pub columns: usize,
    mode: Mode,
    data: Vec<u8>,
}

fn encode(source: RgbaImage, mode: Mode) -> Vec<Rc<Strip>> {
    let columns = source.width().div_ceil(8);
    let rows = source.height().div_ceil(16);
    let mut canvas = RgbaImage::new(columns * 8, rows * 16);
    imageops::replace(
        &mut canvas,
        &source,
        ((columns * 8 - source.width()) / 2).into(),
        ((rows * 16 - source.height()) / 2).into(),
    );
    let palette = env::var("TERM_PROGRAM").is_ok_and(|s| s == "Apple_Terminal")
        || (env::var("TERM").is_ok_and(|s| s.ends_with("256color"))
            && env::var_os("COLORTERM").is_none());
    let blocks = (mode == Mode::Blocks).then(|| imageops::thumbnail(&canvas, columns, rows * 2));
    (0..rows)
        .map(|row| {
            let mut data = Vec::new();
            if let Some(bitmap) = &blocks {
                let color = |x, y| {
                    let [r, g, b, a] = bitmap.get_pixel(x, y).0;
                    if a < 28 {
                        Color::Reset
                    } else if palette {
                        let channel = |c: u8| ((c as u16 * 5 + 127) / 255) as u8;
                        Color::AnsiValue(16 + 36 * channel(r) + 6 * channel(g) + channel(b))
                    } else {
                        Color::Rgb { r, g, b }
                    }
                };
                for x in 0..columns {
                    let upper = color(x, row * 2);
                    let lower = color(x, row * 2 + 1);
                    match (upper, lower) {
                        (Color::Reset, Color::Reset) => queue!(data, ResetColor, Print(' ')),
                        (Color::Reset, c) => {
                            queue!(data, ResetColor, SetForegroundColor(c), Print('▄'))
                        }
                        (c, Color::Reset) => {
                            queue!(data, ResetColor, SetForegroundColor(c), Print('▀'))
                        }
                        (a, b) => queue!(
                            data,
                            SetForegroundColor(a),
                            SetBackgroundColor(b),
                            Print('▀')
                        ),
                    }
                    .unwrap();
                }
                queue!(data, ResetColor).unwrap();
            } else {
                let strip = imageops::crop_imm(&canvas, 0, row * 16, columns * 8, 16).to_image();
                strip
                    .write_to(&mut io::Cursor::new(&mut data), image::ImageFormat::Png)
                    .unwrap();
                data = STANDARD.encode(data).into_bytes();
            }
            Rc::new(Strip {
                columns: columns as usize,
                mode,
                data,
            })
        })
        .collect()
}

fn kitty_id(row: usize) -> u32 {
    0x524d0000 | row as u32
}

pub(super) fn remove(out: &mut impl Write, row: usize) -> io::Result<()> {
    write!(out, "\x1b_Ga=d,d=I,i={},q=2;\x1b\\", kitty_id(row))
}

impl Strip {
    pub fn kitty(&self) -> bool {
        self.mode == Mode::Kitty
    }
    pub fn paint(&self, out: &mut Vec<u8>, row: usize) -> io::Result<()> {
        match self.mode {
            Mode::Blocks => out.write_all(&self.data),
            Mode::Kitty => {
                for (i, piece) in self.data.chunks(4096).enumerate() {
                    let more = usize::from((i + 1) * 4096 < self.data.len());
                    if i == 0 {
                        write!(
                            out,
                            "\x1b_Ga=T,f=100,i={},q=2,C=1,c={},r=1,m={more};",
                            kitty_id(row),
                            self.columns
                        )?;
                    } else {
                        write!(out, "\x1b_Gm={more};")?;
                    }
                    out.extend_from_slice(piece);
                    out.extend_from_slice(b"\x1b\\");
                }
                Ok(())
            }
            Mode::Iterm => {
                write!(out,"\x1b]1337;File=inline=1;width={};height=1;preserveAspectRatio=0;doNotMoveCursor=1:",self.columns)?;
                out.extend_from_slice(&self.data);
                out.push(7);
                Ok(())
            }
            Mode::Off => Ok(()),
        }
    }
}
