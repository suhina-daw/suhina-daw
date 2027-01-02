// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's layout: one grid on `window`, whose children are the bars, the lines over and
//! under the views, the notice strip and the three panels (#1370). The user-agent sheet states
//! the default grid, so this is the only path that places the window's regions.
use egui::{Rect, Vec2};

/// A region of the window's grid, in the order its elements are given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region {
    MenuBar,
    Tabs,
    Toolbar,
    /// The 1 px line over the views.
    TopLine,
    /// The strip that asks about an opened project or names missing files.
    Notice,
    Browser,
    Main,
    /// The Arrangement view's mixer, under the view (`docs/spec/arrangement-mixer.md`).
    Mixer,
    Detail,
    /// The 1 px line under the views.
    BottomLine,
    StatusBar,
}

impl Region {
    pub const ALL: [Region; 11] = [
        Region::MenuBar,
        Region::Tabs,
        Region::Toolbar,
        Region::TopLine,
        Region::Notice,
        Region::Browser,
        Region::Main,
        Region::Mixer,
        Region::Detail,
        Region::BottomLine,
        Region::StatusBar,
    ];

    /// Its element's name, id and `kind` attribute, as a theme selects it.
    pub fn element(self) -> (&'static str, Option<&'static str>, Option<&'static str>) {
        match self {
            Region::MenuBar => ("menu-bar", None, None),
            Region::Tabs => ("project-tabs", None, None),
            Region::Toolbar => ("toolbar", None, None),
            Region::TopLine => ("separator", Some("views-top"), Some("views-top")),
            Region::Notice => ("notice-bar", None, None),
            Region::Browser => ("workspace-panel", Some("panel-browser"), Some("browser")),
            Region::Main => ("workspace-panel", Some("panel-main"), Some("main")),
            Region::Mixer => ("workspace-panel", Some("panel-mixer"), Some("mixer")),
            Region::Detail => ("workspace-panel", Some("panel-detail"), Some("detail")),
            Region::BottomLine => ("separator", Some("views-bottom"), Some("views-bottom")),
            Region::StatusBar => ("status-bar", None, None),
        }
    }

    fn index(self) -> usize {
        Region::ALL.iter().position(|region| *region == self).unwrap_or(0)
    }
}

/// Where the detail area lies: `window[detail]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DetailPlace {
    /// Along the bottom of the views, beside the browser.
    #[default]
    Below,
    /// Along the bottom across the full width, the browser above it.
    FullWidth,
    /// Stacked beside the view.
    Beside,
}

impl DetailPlace {
    /// Its `window[detail]` value.
    pub fn attribute(self) -> &'static str {
        match self {
            DetailPlace::Below => "below",
            DetailPlace::FullWidth => "full-width",
            DetailPlace::Beside => "beside",
        }
    }
}

/// The side the browser shows on: `window[browser]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrowserSide {
    Left,
    Right,
}

impl BrowserSide {
    /// Its `window[browser]` value.
    pub fn attribute(self) -> &'static str {
        match self {
            BrowserSide::Left => "left",
            BrowserSide::Right => "right",
        }
    }
}

/// What the app knows about the window this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    /// The room the grid lays out in.
    pub size: Vec2,
    pub detail: DetailPlace,
    /// The browser's side while it shows (`window[browser="left"]`); `None` while it does not.
    pub browser: Option<BrowserSide>,
    /// Whether the window has its own menu bar (`window[menu-bar]`).
    pub menu_bar: bool,
    /// Whether the detail area is closed (`#panel-detail[closed]`): it keeps its place, with no
    /// size, for its splitter.
    pub detail_closed: bool,
    /// Each region's content size, by [`Region::ALL`]'s order; `None` where the region is not
    /// there this frame (the menu bar turned off, one project's tabs, a hidden browser). A size
    /// left `None` on an axis is the grid's to decide.
    pub regions: [Option<[Option<f32>; 2]>; 11],
    /// The least content height the mixer is drawn at, and the height it leaves the main view.
    /// Its height in `regions` is the one the user wants: with less room it is laid out lower,
    /// and under its least height it is left out.
    pub mixer_room: Option<(f32, f32)>,
}

/// The gap over a mixer laid along the bottom of the main view, for its splitter: the margin the
/// user-agent sheet gives it in an area of its own.
const MIXER_GAP: f32 = 6.0;

impl Input {
    pub fn set(&mut self, region: Region, size: [Option<f32>; 2]) {
        if let Some(slot) = self.regions.get_mut(region.index()) {
            *slot = Some(size);
        }
    }

    /// Takes `region` out of the window.
    fn set_absent(&mut self, region: Region) {
        if let Some(slot) = self.regions.get_mut(region.index()) {
            *slot = None;
        }
    }

    /// The content height the mixer is given.
    fn mixer_height(&self) -> f32 {
        self.regions.get(Region::Mixer.index()).copied().flatten().and_then(|size| size[1]).unwrap_or(0.0)
    }
}

/// The rectangles the grid gives the regions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    rects: [Option<Rect>; 11],
    /// Whether the browser's width follows its splitter: the sheet leaves its size to its content
    /// size, the saved width, so the splitter stays (#1240).
    pub browser_follows: bool,
    /// The same for the detail area's height, or its width beside the view.
    pub detail_follows: bool,
    /// The same for the mixer's height.
    pub mixer_follows: bool,
    /// The mixer is asked for and the sheet has it in the window, but there is no room for it.
    pub mixer_left_out: bool,
}

impl Window {
    /// `region`'s rectangle: none when it is not there or the sheet hides it (`display: none`, an
    /// area its template lacks). It may be empty: the closed detail area keeps its place.
    pub fn rect(&self, region: Region) -> Option<Rect> {
        self.rects.get(region.index()).copied().flatten()
    }

    pub fn translated(mut self, offset: Vec2) -> Self {
        for rect in self.rects.iter_mut().flatten() {
            *rect = rect.translate(offset);
        }
        self
    }
}

#[cfg(test)]
thread_local! {
    /// How many times `window` laid the grid out, for the tests.
    pub(super) static LAYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One layout of the window's grid.
struct Laid {
    /// Each region's rectangle.
    rects: [Option<Rect>; 11],
    /// The detail area's content box: its rectangle less its border and padding.
    detail: Option<Rect>,
    /// The mixer's border and padding, top and bottom, where the sheet's grid has no area for it
    /// though the sheet does not hide it: a theme's `grid-template-areas` from before it.
    mixer_unplaced: Option<f32>,
}

/// The regions' rectangles and the detail area's content box, from `laid`, the layout of `input`,
/// with the mixer as tall as the main view leaves it: `room` is the mixer's least content height
/// and the height the main view keeps. With less room the mixer is laid out again lower, and
/// without room for its least height it is left out.
#[allow(clippy::type_complexity)]
fn fit_mixer(
    mut laid: Laid,
    input: &Input,
    (least, main_least): (f32, f32),
    lay: &dyn Fn(&Input) -> Option<Laid>,
) -> Option<([Option<Rect>; 11], Option<Rect>)> {
    let (main, mixer) = (Region::Main.index(), Region::Mixer.index());
    let rect = |laid: &Laid, at: usize| laid.rects.get(at).copied().flatten();
    let wanted = input.mixer_height();
    if let Some(insets) = laid.mixer_unplaced {
        // Along the bottom of the main view.
        let Some(view) = rect(&laid, main) else { return Some((laid.rects, laid.detail)) };
        let most = view.height() - main_least - MIXER_GAP - insets;
        if most >= least {
            let top = view.bottom() - wanted.min(most) - insets;
            if let Some(slot) = laid.rects.get_mut(mixer) {
                *slot = Some(Rect::from_min_max(egui::pos2(view.left(), top), view.max));
            }
            if let Some(slot) = laid.rects.get_mut(main) {
                *slot = Some(Rect::from_min_max(view.min, egui::pos2(view.right(), top - MIXER_GAP)));
            }
        }
        return Some((laid.rects, laid.detail));
    }
    // Hidden by the sheet, or the main view has its height: as laid out.
    let main_height = |laid: &Laid| rect(laid, main).map_or(0.0, |rect| rect.height());
    if rect(&laid, mixer).is_none() || main_height(&laid) >= main_least {
        return Some((laid.rects, laid.detail));
    }
    // The room there is, measured with the mixer at its least height: with it taller, a main view
    // squeezed to nothing would not say how much is missing.
    let mut input = input.clone();
    input.set(Region::Mixer, [None, Some(least)]);
    laid = lay(&input)?;
    let spare = main_height(&laid) - main_least;
    if spare < 0.0 {
        input.set_absent(Region::Mixer);
        laid = lay(&input)?;
    } else {
        let fits = wanted.min(least + spare);
        if fits > least {
            input.set(Region::Mixer, [None, Some(fits)]);
            let taller = lay(&input)?;
            // A theme that gives the mixer a height of its own keeps the first one.
            if main_height(&taller) + 0.5 >= main_least {
                laid = taller;
            }
        }
    }
    Some((laid.rects, laid.detail))
}

/// Lays the window's regions out in `input.size`. `None` only for a size with no room (zero or
/// not finite): every sheet lays the window out, the user-agent sheet when the theme's cannot.
pub fn window(input: &Input) -> Option<Window> {
    if !input.size.is_finite() || input.size.x <= 0.0 || input.size.y <= 0.0 {
        return None;
    }
    let mut attributes = vec![("detail", input.detail.attribute())];
    if let Some(side) = input.browser {
        attributes.push(("browser", side.attribute()));
    }
    if input.menu_bar {
        attributes.push(("menu-bar", ""));
    }
    super::ENGINE.with(|engine| {
        let mut engine = engine.borrow_mut();
        let key = format!("{input:?}");
        if let Some((previous, laid)) = &engine.window
            && previous == &key
        {
            return Some(laid.clone());
        }
        // A sheet the engine holds for another theme (the theme just changed) is not used: the
        // user-agent sheet lays the window out until the engine has the new one.
        let themed = engine.source.is_some() && super::same_source(engine.source.as_ref());
        let lay = |input: &Input| -> Option<Laid> {
            let mut elements = Vec::new();
            let mut sizes = Vec::new();
            let mut present = Vec::new();
            for (region, size) in Region::ALL.iter().zip(&input.regions) {
                let Some(size) = size else { continue };
                let (name, id, kind) = region.element();
                let mut element = super::native::element(name, id, None, Some(2));
                if let Some(kind) = kind {
                    element.attributes.push(("kind".into(), kind.into()));
                }
                if *region == Region::Detail && input.detail_closed {
                    element.attributes.push(("closed".into(), String::new()));
                }
                elements.push(element);
                sizes.push(Some(*size));
                present.push(*region);
            }
            #[cfg(test)]
            LAYS.with(|lays| lays.set(lays.get() + 1));
            let laid = super::native::window_layout(
                themed.then_some(&*engine),
                &attributes,
                elements,
                &sizes,
                [input.size.x.min(16384.0), input.size.y.min(16384.0)],
            )?;
            let mut rects = [None; 11];
            let mut detail = None;
            let mut mixer_unplaced = None;
            for (region, (rect, style)) in present.iter().zip(laid) {
                if *region == Region::Mixer && rect.is_none() && style.visible && style.displayed() {
                    let [top, _, bottom, _] = style.insets_in(input.size.x);
                    mixer_unplaced = Some(top + bottom);
                }
                let rect = rect.filter(|rect| style.visible && rect.width() >= 0.0 && rect.height() >= 0.0);
                if *region == Region::Detail {
                    detail = rect.map(|rect| {
                        let [top, right, bottom, left] = style.insets_in(rect.width());
                        Rect::from_min_max(rect.min + Vec2::new(left, top), rect.max - Vec2::new(right, bottom))
                    });
                }
                if let Some(slot) = rects.get_mut(region.index()) {
                    *slot = rect;
                }
            }
            Some(Laid { rects, detail, mixer_unplaced })
        };
        let first = lay(input)?;
        let has_mixer =
            first.mixer_unplaced.is_some() || first.rects.get(Region::Mixer.index()).is_some_and(Option::is_some);
        // The mixer is laid out lower than asked, or left out, for want of room.
        let (mut rects, detail_content) = match input.mixer_room {
            Some(room) => fit_mixer(first, input, room, &lay)?,
            None => (first.rects, first.detail),
        };
        // A closed detail area keeps its place, with no content size, for its splitter; one whose
        // size the sheet sets would leave an empty hole instead, so it is left out of the grid.
        // Its border and padding are not such a size: they stay round its empty content box.
        if input.detail_closed && detail_content.is_some_and(|content| content.width().min(content.height()) > 0.5) {
            let mut without = input.clone();
            without.set_absent(Region::Detail);
            let laid = lay(&without)?;
            rects = match input.mixer_room {
                Some(room) => fit_mixer(laid, &without, room, &lay)?.0,
                None => laid.rects,
            };
        }
        // Laid out again with one panel's content size changed at a time: a panel the sheet does
        // not size grows with it, and keeps its splitter. No list of properties says which:
        // the layout does. One at a time, so a sheet that swaps the panels' tracks does not count
        // one panel's growth as the other's. Cached apart from the sizes, which a drag changes
        // every frame.
        let shape = {
            let mut shape = input.clone();
            for size in shape.regions.iter_mut().flatten() {
                *size = [size[0].map(|_| 0.0), size[1].map(|_| 0.0)];
            }
            shape
        };
        let follows_key = format!("{shape:?}");
        let known = engine.window_follows.as_ref().filter(|(previous, _)| previous == &follows_key).map(|(_, f)| *f);
        let (browser_follows, detail_follows, mixer_follows) = match known {
            Some(follows) => follows,
            None => {
                // The shape (every content size 0) and, one panel at a time, the shape with the
                // window's whole room as that panel's content size: one the sheet leaves to its
                // content grows between the two, even where it caps it (`max-height`) or gives it
                // a least size; one whose size the sheet sets does not. The answer depends on the
                // shape alone, the key it is cached under, not on the sizes of this frame.
                let shaped = lay(&shape);
                // Laid along the bottom of the main view, where the theme's grid has no area for
                // it, the mixer is the size the app gives it.
                let unplaced = shaped.as_ref().is_some_and(|laid| laid.mixer_unplaced.is_some());
                let least = shaped.map(|laid| laid.rects);
                let grown = |region: Region| -> bool {
                    let Some(Some(size)) = shape.regions.get(region.index()) else { return false };
                    // The mixer may be left out of this frame for want of room: what it follows
                    // does not depend on that, and is kept for the frames that have room.
                    if region != Region::Mixer && rects.get(region.index()).copied().flatten().is_none() {
                        return false;
                    }
                    let axis = usize::from(size[0].is_none());
                    let room = if axis == 0 { input.size.x } else { input.size.y };
                    let mut probe = shape.clone();
                    let mut sized = *size;
                    if let Some(value) = sized.get_mut(axis) {
                        *value = Some(room.min(16384.0));
                    }
                    probe.set(region, sized);
                    let most = lay(&probe).and_then(|laid| laid.rects.get(region.index()).copied().flatten());
                    let least = least.and_then(|r| r.get(region.index()).copied().flatten());
                    let (Some(least), Some(most)) = (least, most) else { return false };
                    if axis == 0 { most.width() > least.width() } else { most.height() > least.height() }
                };
                let follows = (grown(Region::Browser), grown(Region::Detail), unplaced || grown(Region::Mixer));
                engine.window_follows = Some((follows_key, follows));
                follows
            }
        };
        let mixer_left_out = has_mixer && rects.get(Region::Mixer.index()).is_some_and(Option::is_none);
        let laid = Window { rects, browser_follows, detail_follows, mixer_follows, mixer_left_out };
        engine.window = Some((key, laid.clone()));
        Some(laid)
    })
}

/// The strip between a `panel` and the `main` view beside, above or under it, where its splitter
/// goes: their gap, at least `thickness` across, centered on it; nothing when they overlap.
pub fn splitter_between(panel: Rect, main: Rect, thickness: f32) -> Rect {
    let strip = |from: f32, to: f32| {
        let middle = (from + to) / 2.0;
        let half = (to - from).max(thickness) / 2.0;
        egui::Rangef::new(middle - half, middle + half)
    };
    if panel.right() <= main.left() {
        Rect::from_x_y_ranges(strip(panel.right(), main.left()), panel.y_range())
    } else if main.right() <= panel.left() {
        Rect::from_x_y_ranges(strip(main.right(), panel.left()), panel.y_range())
    } else if main.bottom() <= panel.top() {
        Rect::from_x_y_ranges(panel.x_range(), strip(main.bottom(), panel.top()))
    } else if panel.bottom() <= main.top() {
        Rect::from_x_y_ranges(panel.x_range(), strip(panel.bottom(), main.top()))
    } else {
        Rect::NOTHING
    }
}
