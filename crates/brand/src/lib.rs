// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suhina's logo (`assets/brand/suhina-logo.svg`), drawn into pixels of the size asked for, so it
//! stays sharp at any size: the app's windows (`ui`) and the plug-in host's editor windows draw it
//! from here, the same picture through the same code.
//!
//! Only what the file uses is read: its `viewBox`, one `matrix(...)` transform for every path,
//! and paths of absolute `M`, `L`, `C` and `Z` commands, filled even-odd with tiny-skia. A white
//! path is the name, drawn in the color asked for (a theme's text color); any other fill (the
//! wave) keeps its own color.

use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

/// The logo file.
pub const SVG: &str = include_str!("../../../assets/brand/suhina-logo.svg");

/// The largest side drawn, in pixels.
pub const MAX_SIDE: u32 = 4096;

/// The logo's paths and their place, read from the file once per texture.
struct Logo {
    /// The viewBox's width and height.
    size: [f32; 2],
    transform: Transform,
    /// Each path with its own color, or `None` for the name's color.
    shapes: Vec<(Path, Option<[u8; 3]>)>,
}

/// Width over height of the logo, from its viewBox.
pub fn aspect() -> f32 {
    parse(SVG).map_or(1.0, |logo| logo.size[0] / logo.size[1].max(1.0))
}

/// The logo drawn `width` × `height` pixels, fitted inside and kept to its proportions, the name
/// in `name` (RGBA, not premultiplied): its pixels row by row from the top, four bytes each, RGBA
/// premultiplied by alpha. Over `background` when one is given, so every pixel is opaque (for a
/// window that draws without blending); transparent around the logo otherwise. `None` for an
/// empty or too large size.
pub fn render(width: u32, height: u32, name: [u8; 4], background: Option<[u8; 3]>) -> Option<Vec<u8>> {
    render_svg(SVG, width, height, name, background)
}

fn render_svg(svg: &str, width: u32, height: u32, name: [u8; 4], background: Option<[u8; 3]>) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    let logo = parse(svg)?;
    let mut pixmap = Pixmap::new(width, height)?;
    if let Some([r, g, b]) = background {
        pixmap.fill(Color::from_rgba8(r, g, b, 255));
    }
    let scale = (width as f32 / logo.size[0]).min(height as f32 / logo.size[1]);
    let transform = Transform::from_scale(scale, scale).pre_concat(logo.transform);
    for (path, color) in &logo.shapes {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        match color {
            Some([r, g, b]) => paint.set_color_rgba8(*r, *g, *b, 255),
            None => {
                let [r, g, b, a] = name;
                paint.set_color_rgba8(r, g, b, a);
            }
        }
        pixmap.fill_path(path, &paint, FillRule::EvenOdd, transform, None);
    }
    Some(pixmap.take())
}

fn parse(svg: &str) -> Option<Logo> {
    let view: Vec<f32> = numbers(attribute(svg, "viewBox")?);
    let [_, _, width, height] = view.as_slice() else { return None };
    if !(*width > 0.0 && *height > 0.0) {
        return None;
    }
    let transform = match svg.find("matrix(") {
        Some(at) => {
            let rest = svg.get(at + "matrix(".len()..)?;
            let inside = rest.get(..rest.find(')')?)?;
            let values = numbers(inside);
            let [a, b, c, d, e, f] = values.as_slice() else { return None };
            Transform::from_row(*a, *b, *c, *d, *e, *f)
        }
        None => Transform::identity(),
    };
    let mut shapes = Vec::new();
    for element in svg.split("<path").skip(1) {
        let element = element.get(..element.find('>')?)?;
        let path = path(attribute(element, "d")?)?;
        let fill = attribute(element, "style")
            .and_then(|style| style.split(';').find_map(|part| part.trim().strip_prefix("fill:")))
            .or_else(|| attribute(element, "fill"))
            .unwrap_or("white");
        shapes.push((path, color(fill)?));
    }
    (!shapes.is_empty()).then_some(Logo { size: [*width, *height], transform, shapes })
}

/// The value of `name="..."` in `text`.
fn attribute<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = text.find(&key)? + key.len();
    let rest = text.get(start..)?;
    rest.get(..rest.find('"')?)
}

/// `None` inside for white (the name's color), else the color; `None` outside when unknown.
fn color(fill: &str) -> Option<Option<[u8; 3]>> {
    let fill = fill.trim();
    if fill.eq_ignore_ascii_case("white") || fill.eq_ignore_ascii_case("#ffffff") {
        return Some(None);
    }
    if let Some(inside) = fill.strip_prefix("rgb(").and_then(|f| f.strip_suffix(')')) {
        let parts: Vec<u8> = inside.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        let [r, g, b] = parts.as_slice() else { return None };
        return Some(Some([*r, *g, *b]));
    }
    let hex = fill.strip_prefix('#').filter(|h| h.len() == 6)?;
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    Some(Some([byte(0)?, byte(2)?, byte(4)?]))
}

/// The numbers in `text`, separated by spaces, commas or a sign.
fn numbers(text: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        let sign_starts = (c == '-' || c == '+') && !current.is_empty() && !current.ends_with(['e', 'E']);
        if c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E' || c == '-' || c == '+' {
            if sign_starts {
                out.extend(current.parse::<f32>().ok());
                current.clear();
            }
            current.push(c);
        } else {
            out.extend(current.parse::<f32>().ok());
            current.clear();
        }
    }
    out.extend(current.parse::<f32>().ok());
    out
}

/// A path from SVG path data of absolute `M`, `L`, `C` and `Z` commands.
fn path(d: &str) -> Option<Path> {
    let mut builder = PathBuilder::new();
    // Split before each command letter: "M1,2C3,4 5,6 7,8Z" gives "M1,2", "C3,4 5,6 7,8", "Z".
    let mut start = 0;
    let mut pieces = Vec::new();
    for (i, c) in d.char_indices() {
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' && i > start {
            pieces.push(d.get(start..i)?);
            start = i;
        }
    }
    pieces.push(d.get(start..)?);
    for piece in pieces {
        let piece = piece.trim();
        let command = piece.chars().next()?;
        let values = numbers(piece.get(1..)?);
        match command {
            'M' | 'L' => {
                for (n, [x, y]) in values.as_chunks::<2>().0.iter().enumerate() {
                    if command == 'M' && n == 0 {
                        builder.move_to(*x, *y);
                    } else {
                        builder.line_to(*x, *y);
                    }
                }
            }
            'C' => {
                for [x1, y1, x2, y2, x, y] in values.as_chunks::<6>().0 {
                    builder.cubic_to(*x1, *y1, *x2, *y2, *x, *y);
                }
            }
            'Z' | 'z' => builder.close(),
            _ => return None,
        }
    }
    builder.finish()
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
