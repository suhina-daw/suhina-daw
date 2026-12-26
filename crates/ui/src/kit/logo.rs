// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suhina's logo in the app's windows: `suhina-brand` draws it into a texture of the size asked
//! for, so it stays sharp at any zoom, the name in the theme's text color.

use egui::{
    Align2, Color32, ColorImage, Context, FontId, Id, Painter, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui,
};

use crate::kit::widgets;

/// Width over height of the logo, from its viewBox.
pub fn aspect() -> f32 {
    suhina_brand::aspect()
}

/// The logo as a texture `width` × `height` pixels, the name in `name`; made once per size and
/// color and kept in the context. `None` when it cannot be drawn.
pub fn texture(ctx: &Context, width: u32, height: u32, name: Color32) -> Option<TextureHandle> {
    let id = Id::unique(("suhina-logo", width, height, name.to_array()));
    if let Some(texture) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(texture);
    }
    let image = render(width, height, name)?;
    let texture = ctx.load_texture("suhina-logo", image, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

/// Paints the logo into `rect`, the name in the theme's text color, all of it `opacity` opaque; the
/// name as text in `font` when it cannot be drawn. Screen readers read it as "Suhina".
pub fn paint(ui: &Ui, painter: &Painter, rect: Rect, font: FontId, opacity: f32) {
    let pixels = (rect.size() * ui.ctx().pixels_per_point()).round();
    let ink = super::element::name_ink();
    match texture(ui.ctx(), pixels.x as u32, pixels.y as u32, ink) {
        Some(logo) => {
            let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
            painter.image(logo.id(), rect, uv, Color32::WHITE.gamma_multiply(opacity));
        }
        None => widgets::text_in(painter, rect, Align2::CENTER_CENTER, "Suhina", font, ink.gamma_multiply(opacity)),
    }
    let response = ui.interact(rect, Id::unique(("suhina-logo", rect.min.x as i32, rect.min.y as i32)), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Suhina"));
}

fn render(width: u32, height: u32, name: Color32) -> Option<ColorImage> {
    let pixels = suhina_brand::render(width, height, name.to_srgba_unmultiplied(), None)?;
    let size = [usize::try_from(width).ok()?, usize::try_from(height).ok()?];
    Some(ColorImage::from_rgba_premultiplied(size, &pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texture_is_the_brand_drawing_and_bad_sizes_are_refused() {
        let image = render(400, 117, Color32::from_rgb(10, 20, 30)).unwrap();
        assert_eq!(image.resolution(), [400, 117]);
        let drawn: Vec<Color32> = image.pixels().iter().copied().filter(|p| p.a() == 255).collect();
        assert!(drawn.contains(&Color32::from_rgb(10, 20, 30)), "the name");
        assert!(drawn.contains(&Color32::from_rgb(255, 217, 125)), "the wave");
        assert!(render(0, 10, Color32::WHITE).is_none());
        assert!(texture(&Context::default(), suhina_brand::MAX_SIDE + 1, 10, Color32::WHITE).is_none());
    }
}
