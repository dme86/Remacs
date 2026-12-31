use super::*;
use images::attribute;
use quick_xml::{events::Event as Xml, Reader};

impl Writer {
    pub(super) fn draw_picture(
        &mut self,
        graphics: &mut graphics::Graphics,
        row: usize,
        src: &str,
        requested: Option<usize>,
    ) -> bool {
        if graphics.mode == graphics::Mode::Off {
            return false;
        }
        let Some(url) = graphics.sources.resolve(src) else {
            return false;
        };
        let width = requested.map_or(self.width, |px| px.div_ceil(8).clamp(1, self.width));
        let Some(strips) = graphics.picture(&url, width) else {
            return false;
        };
        self.finish();
        for strip in strips {
            self.begin(row);
            self.line.picture = Some(strip.clone());
            self.line.width = strip.columns;
            self.lines.push(std::mem::take(&mut self.line));
        }
        true
    }
}

// HTML blocks can span multiple CommonMark events, including the theme
// source and fallback image on separate lines in a README.
#[derive(Default)]
pub(super) struct Html {
    source: Option<String>,
    heading: Option<u8>,
    bold: bool,
}

impl Html {
    pub fn write(
        &mut self,
        out: &mut Writer,
        graphics: &mut graphics::Graphics,
        mut row: usize,
        style: ContentStyle,
        text: &str,
    ) {
        let mut reader = Reader::from_str(text);
        reader.config_mut().check_end_names = false;
        reader.config_mut().allow_unmatched_ends = true;
        loop {
            let start = reader.buffer_position() as usize;
            let event = reader.read_event();
            let raw = &text[start..reader.buffer_position() as usize];
            match event {
                Ok(Xml::Start(tag) | Xml::Empty(tag)) => {
                    let name = tag.name().as_ref().to_ascii_lowercase();
                    match name.as_str() {
                        "picture" => self.source = None,
                        "source" => {
                            let media = attribute(&tag, "media")
                                .unwrap_or_default()
                                .to_ascii_lowercase()
                                .replace(' ', "");
                            if media
                                == if graphics.dark {
                                    "(prefers-color-scheme:dark)"
                                } else {
                                    "(prefers-color-scheme:light)"
                                }
                            {
                                self.source = attribute(&tag, "srcset");
                            }
                        }
                        "img" => {
                            let width = attribute(&tag, "width").and_then(|s| s.parse().ok());
                            let shown = self
                                .source
                                .take()
                                .is_some_and(|s| out.draw_picture(graphics, row, &s, width))
                                || attribute(&tag, "src")
                                    .is_some_and(|s| out.draw_picture(graphics, row, &s, width));
                            if !shown {
                                let alt = attribute(&tag, "alt").unwrap_or_default();
                                out.write(row, style.magenta(), &format!("Image · {alt}"));
                            }
                        }
                        "p" | "br" => out.finish(),
                        "strong" => self.bold = true,
                        "em" => {}
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                            out.finish();
                            self.heading = Some(name.as_bytes()[1] - b'0');
                        }
                        _ => out.write(row, style.dark_grey(), raw),
                    }
                }
                Ok(Xml::End(tag)) => {
                    let name = tag.name().as_ref().to_ascii_lowercase();
                    match name.as_str() {
                        "picture" => self.source = None,
                        "p" => out.finish(),
                        "strong" => self.bold = false,
                        "em" => {}
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                            if let Some(level) = self.heading.take() {
                                out.finish_heading(level, row);
                            }
                        }
                        _ => out.write(row, style.dark_grey(), raw),
                    }
                }
                Ok(Xml::Eof) => break,
                Ok(Xml::Text(_) | Xml::GeneralRef(_)) if !raw.trim().is_empty() => {
                    let style = if self.heading.is_some() {
                        style.bold().cyan()
                    } else if self.bold {
                        style.bold()
                    } else {
                        style
                    };
                    out.write(
                        row,
                        style,
                        &quick_xml::escape::unescape(raw).unwrap_or_else(|_| raw.into()),
                    );
                }
                Err(_) => {
                    out.write(row, style.dark_grey(), &text[start..]);
                    break;
                }
                _ => {}
            }
            row += raw.matches('\n').count();
        }
    }
}
