// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Coordinates a static source, display-space effects and publication to the UI.
mod filter;
mod placement;
mod source;

use egui::{ColorImage, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{
    Arc, Mutex, OnceLock,
    mpsc::{self, Receiver},
};

const MAX_EMBEDDED_SOURCES: usize = 2;
const MAX_EMBEDDED_PIXELS: usize = 4;

type SourceKey = (u64, usize);
type FilteredKey = (u64, usize, u32);
type CachedSource = (Arc<str>, Arc<image::RgbaImage>);
type CachedPixels = (Arc<str>, Arc<ColorImage>);

/// Process-wide cache for embedded `data:image/png;base64,` theme backgrounds, whose bytes are
/// immutable in `path`: windows opened across scenes or project tabs share the decoded and
/// filtered images instead of base64- and PNG-decoding multi-megabyte backdrops anew each time.
/// Filesystem paths stay uncached here so a file edited or repaired in place is always re-read.
#[derive(Default)]
struct EmbeddedCache {
    sources: HashMap<SourceKey, CachedSource>,
    filtered: HashMap<FilteredKey, CachedPixels>,
}

#[derive(Default)]
struct EmbeddedStore(Mutex<EmbeddedCache>);

impl EmbeddedStore {
    fn source(&self, path: &Arc<str>) -> Option<Arc<image::RgbaImage>> {
        if !is_embedded_png(path) {
            return None;
        }
        let cache = self.0.lock().ok()?;
        cache
            .sources
            .get(&path_key(path))
            .filter(|(stored, _)| stored.as_ref() == path.as_ref())
            .map(|(_, image)| Arc::clone(image))
    }

    fn filtered(&self, path: &Arc<str>, sigma: f32) -> Option<Arc<ColorImage>> {
        if !is_embedded_png(path) {
            return None;
        }
        let (hash, len) = path_key(path);
        let cache = self.0.lock().ok()?;
        cache
            .filtered
            .get(&(hash, len, sigma.to_bits()))
            .filter(|(stored, _)| stored.as_ref() == path.as_ref())
            .map(|(_, pixels)| Arc::clone(pixels))
    }

    fn insert(&self, path: &Arc<str>, source: &Arc<image::RgbaImage>, sigma: f32, pixels: &Arc<ColorImage>) {
        if !is_embedded_png(path) {
            return;
        }
        let (hash, len) = path_key(path);
        if let Ok(mut cache) = self.0.lock() {
            if cache.sources.len() >= MAX_EMBEDDED_SOURCES && !cache.sources.contains_key(&(hash, len)) {
                cache.sources.clear();
            }
            cache.sources.insert((hash, len), (Arc::clone(path), Arc::clone(source)));
            let key = (hash, len, sigma.to_bits());
            if cache.filtered.len() >= MAX_EMBEDDED_PIXELS && !cache.filtered.contains_key(&key) {
                cache.filtered.clear();
            }
            cache.filtered.insert(key, (Arc::clone(path), Arc::clone(pixels)));
        }
    }
}

fn embedded_cache() -> &'static EmbeddedStore {
    static CACHE: OnceLock<EmbeddedStore> = OnceLock::new();
    CACHE.get_or_init(EmbeddedStore::default)
}

fn is_embedded_png(path: &str) -> bool {
    path.starts_with("data:image/png;base64,")
}

fn path_key(path: &str) -> (u64, usize) {
    let mut hasher = std::hash::DefaultHasher::new();
    path.hash(&mut hasher);
    (hasher.finish(), path.len())
}

fn cached_embedded_source(path: &Arc<str>) -> Option<Arc<image::RgbaImage>> {
    embedded_cache().source(path)
}

fn cached_embedded_filtered(path: &Arc<str>, sigma: f32) -> Option<Arc<ColorImage>> {
    embedded_cache().filtered(path, sigma)
}

fn store_embedded(path: &Arc<str>, source: &Arc<image::RgbaImage>, sigma: f32, pixels: &Arc<ColorImage>) {
    embedded_cache().insert(path, source, sigma, pixels);
}

#[derive(Clone, PartialEq, Eq)]
struct Request {
    path: Arc<str>,
    blur: u8,
    size: [u32; 2],
}
struct Completed {
    request: Request,
    result: Result<(Arc<image::RgbaImage>, Arc<ColorImage>), String>,
}

#[derive(Default)]
pub(super) struct Background {
    requested: Option<Request>,
    worker: Option<Receiver<Completed>>,
    source: Option<(Arc<str>, Arc<image::RgbaImage>)>,
    texture: Option<TextureHandle>,
    texture_path: Arc<str>,
}

impl Background {
    /// An explicit picker action may retry a repaired file; frames never retry failed loads.
    pub(super) fn retry_failed(&mut self) {
        if self.worker.is_none() && self.texture.is_none() {
            self.requested = None;
        }
    }

    /// Blocks until a load in flight finishes; the next frame takes in its result.
    pub(super) fn wait(&mut self) {
        let Some(worker) = self.worker.take() else { return };
        if let Ok(completed) = worker.recv() {
            let (send, receive) = mpsc::sync_channel(1);
            let _ = send.send(completed);
            self.worker = Some(receive);
        }
    }

    /// Takes in a backdrop image that finished loading (or starts loading one) and gives the
    /// window's opacity over it to the style engine, which fades the window's, the panels' and the
    /// lines' colors by it. Called before the frame's styles are worked out
    /// (`native_css::frame_with_motion`), so the frame an image first shows in is faded already.
    pub(super) fn prepare(&mut self, ui: &Ui, settings: &crate::settings::Settings) -> Result<(), String> {
        let skin = crate::kit::skin::current();
        let themed = skin.background.as_ref();
        let path: Arc<str> = if settings.theme == "high-contrast" {
            Arc::from("")
        } else {
            themed.cloned().unwrap_or_else(|| Arc::from(settings.background_image.as_str()))
        };
        let blur = if themed.is_some() { skin.background_blur } else { settings.view.background_blur };
        let result = self.poll(ui, path, blur);
        let visible = result.as_ref().copied().unwrap_or(false);
        let opacity = if visible {
            f32::from(if themed.is_some() { skin.background_opacity } else { settings.view.background_tint }.min(100))
                / 100.0
        } else {
            1.0
        };
        crate::kit::native_css::set_window_opacity(ui.ctx(), opacity);
        result.map(|_| ())
    }

    /// Paints the backdrop image [`Self::prepare`] took in, if there is one, under the window.
    pub(super) fn update(&mut self, ui: &Ui) {
        // The theme's own window color, before the opacity fades it.
        let base = crate::kit::native_css::root_color("--window-background")
            .unwrap_or_else(|| crate::kit::element::app_fill("window"));
        crate::kit::liquid::set_panel_base(ui.ctx(), base);
        self.draw(ui);
    }

    /// Takes in a load that finished and paints the image: whether there is one.
    #[cfg(test)]
    fn paint(&mut self, ui: &Ui, path: Arc<str>, blur: u8) -> Result<bool, String> {
        let shown = self.poll(ui, path, blur)?;
        self.draw(ui);
        Ok(shown)
    }

    /// Takes in a load that finished, or starts the one `path` needs: whether an image shows.
    fn poll(&mut self, ui: &Ui, path: Arc<str>, blur: u8) -> Result<bool, String> {
        let rect = ui.max_rect();
        let request =
            Request { path: path.clone(), blur, size: [rect.width().max(1.0) as u32, rect.height().max(1.0) as u32] };
        if let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok(completed) => {
                    self.worker = None;
                    match completed.result {
                        Ok((source, pixels)) => {
                            if completed.request.path == path && !path.is_empty() {
                                self.source = Some((path.clone(), source));
                            }
                            if completed.request == request && !path.is_empty() {
                                let texture =
                                    ui.ctx().load_texture("private-background", pixels.clone(), TextureOptions::LINEAR);
                                crate::kit::liquid::set_background_image(
                                    ui.ctx(),
                                    Some(crate::kit::liquid::BackgroundImage { id: texture.id(), pixels }),
                                );
                                self.texture = Some(texture);
                                self.texture_path = path.clone();
                            }
                        }
                        Err(error) if completed.request == request => return Err(error),
                        Err(_) => {}
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.worker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if path.is_empty() || self.texture_path != path {
            self.texture = None;
            crate::kit::liquid::set_background_image(ui.ctx(), None);
        }
        if path.is_empty() {
            self.source = None;
            self.requested = None;
            return Ok(false);
        }
        if self.worker.is_none() && self.requested.as_ref() != Some(&request) {
            let cached = self
                .source
                .as_ref()
                .filter(|(cached_path, _)| cached_path == &path)
                .map(|(_, image)| Arc::clone(image))
                .or_else(|| cached_embedded_source(&path));
            let job = request.clone();
            let ctx = ui.ctx().clone();
            let (send, receive) = mpsc::sync_channel(1);
            if let Some(source) = cached.as_ref() {
                let sigma = placement::source_sigma(
                    job.blur,
                    Vec2::new(source.width() as f32, source.height() as f32),
                    Vec2::new(job.size[0] as f32, job.size[1] as f32),
                );
                if let Some(pixels) = cached_embedded_filtered(&job.path, sigma) {
                    let _ = send.send(Completed { request: job, result: Ok((Arc::clone(source), pixels)) });
                    ctx.request_repaint();
                    self.requested = Some(request);
                    self.worker = Some(receive);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    return Ok(self.texture.is_some());
                }
            }
            std::thread::Builder::new()
                .name("background-image".into())
                .spawn(move || {
                    let result =
                        cached.map(Ok).unwrap_or_else(|| source::load(&job.path).map(Arc::new)).map(|source| {
                            let sigma = placement::source_sigma(
                                job.blur,
                                Vec2::new(source.width() as f32, source.height() as f32),
                                Vec2::new(job.size[0] as f32, job.size[1] as f32),
                            );
                            let pixels = Arc::new(filter::apply(&source, sigma));
                            store_embedded(&job.path, &source, sigma, &pixels);
                            (source, pixels)
                        });
                    let _ = send.send(Completed { request: job, result });
                    ctx.request_repaint();
                })
                .map_err(|error| error.to_string())?;
            self.requested = Some(request);
            self.worker = Some(receive);
        }
        if self.worker.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        Ok(self.texture.is_some())
    }

    /// Paints the image taken in, if there is one, over the window's opaque color.
    fn draw(&self, ui: &Ui) {
        let Some(texture) = &self.texture else { return };
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, crate::kit::element::app_fill("window").to_opaque());
        ui.painter().image(
            texture.id(),
            rect,
            placement::cover_uv(texture.resolution_vec2(), rect.size()),
            egui::Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_load_retries_only_after_explicit_reselection() {
        let ctx = egui::Context::default();
        let mut background = Background::default();
        let mut request = None;
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = ui.max_rect();
            request = Some(Request {
                path: "repaired.png".into(),
                blur: 5,
                size: [rect.width().max(1.0) as u32, rect.height().max(1.0) as u32],
            });
        })
        .textures_delta
        .clear();
        let request = request.unwrap();
        let (send, receive) = mpsc::sync_channel(1);
        send.send(Completed { request: request.clone(), result: Err("invalid PNG".into()) }).unwrap();
        background.worker = Some(receive);
        background.requested = Some(request.clone());
        ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(background.paint(ui, "repaired.png".into(), 5).is_err());
            assert!(!background.paint(ui, "repaired.png".into(), 5).unwrap());
        })
        .textures_delta
        .clear();
        assert!(background.worker.is_none());
        background.retry_failed();
        assert!(background.requested.is_none());
        // Supply cached decoded pixels to exercise retry publication without filesystem timing.
        background.source = Some(("repaired.png".into(), Arc::new(image::RgbaImage::new(1, 1))));
        ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!background.paint(ui, "repaired.png".into(), 5).unwrap());
        })
        .textures_delta
        .clear();
        assert!(background.worker.is_some());
        background.retry_failed();
        assert!(background.requested.as_ref() == Some(&request), "never reset an in-flight request");
    }

    #[test]
    fn obsolete_worker_result_cannot_restore_a_cleared_background() {
        let (send, receive) = mpsc::sync_channel(1);
        send.send(Completed {
            request: Request { path: "old.png".into(), blur: 5, size: [100, 100] },
            result: Ok((
                Arc::new(image::RgbaImage::new(1, 1)),
                Arc::new(ColorImage::new([1, 1], vec![egui::Color32::RED])),
            )),
        })
        .unwrap();
        let mut background = Background { worker: Some(receive), ..Default::default() };
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!background.paint(ui, "".into(), 5).unwrap());
        });
        output.textures_delta.clear();
        assert!(background.texture.is_none());
        assert!(background.source.is_none());
        assert!(crate::kit::liquid::background_image(&ctx).is_none());
    }

    #[test]
    fn embedded_backgrounds_share_decoded_and_filtered_pixels_across_instances() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(8, 6, image::Rgba([40, 120, 200, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let data_url = crate::kit::skin::encode_png(&png).unwrap();
        let store = EmbeddedStore::default();
        let decoded = Arc::new(source::load(&data_url).unwrap());
        let rendered = Arc::new(filter::apply(&decoded, 0.0));
        store.insert(&data_url, &decoded, 0.0, &rendered);
        assert!(Arc::ptr_eq(&decoded, &store.source(&data_url).unwrap()));
        assert!(Arc::ptr_eq(&rendered, &store.filtered(&data_url, 0.0).unwrap()));

        let mut first = Background::default();
        let ctx_a = egui::Context::default();
        ctx_a
            .run_ui(egui::RawInput::default(), |ui| {
                assert!(!first.paint(ui, Arc::clone(&data_url), 0).unwrap());
            })
            .textures_delta
            .clear();
        first.wait();
        ctx_a
            .run_ui(egui::RawInput::default(), |ui| {
                assert!(first.paint(ui, Arc::clone(&data_url), 0).unwrap());
            })
            .textures_delta
            .clear();
        assert_eq!(crate::kit::liquid::background_image(&ctx_a).unwrap().pixels.resolution(), [8, 6]);

        let mut second = Background::default();
        let ctx_b = egui::Context::default();
        ctx_b
            .run_ui(egui::RawInput::default(), |ui| {
                assert!(!second.paint(ui, Arc::clone(&data_url), 0).unwrap());
            })
            .textures_delta
            .clear();
        assert!(second.worker.is_some(), "the cached handoff still publishes on the next poll");
        second.wait();
        ctx_b
            .run_ui(egui::RawInput::default(), |ui| {
                assert!(second.paint(ui, Arc::clone(&data_url), 0).unwrap());
            })
            .textures_delta
            .clear();
        assert_eq!(crate::kit::liquid::background_image(&ctx_b).unwrap().pixels.resolution(), [8, 6]);
    }
}
