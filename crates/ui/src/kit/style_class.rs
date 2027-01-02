// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The style scopes of the elements being drawn: what the text drawn inside an element inherits
//! from it (its font size, its text shadows), the region's background a part takes, and how egui's
//! own widgets in it are styled.
use std::cell::RefCell;

thread_local! {
    /// The elements in scope, outermost first: interned ids, so entering one allocates nothing.
    static STACK: RefCell<Vec<super::element::Name>> = const { RefCell::new(Vec::new()) };
}

pub struct Scope {
    /// What the elements in scope inherited before this one was entered.
    inherited: Option<super::native_css::Computed>,
    /// The region's background in scope before this one was entered, when this is a region with
    /// a background of its own.
    surface: Option<Option<egui::Color32>>,
    /// The innermost element's own background before this one was entered ([`own_background_or`]).
    own_before: Option<egui::Color32>,
    /// The element's node in this frame's style tree, when the engine collected it.
    pub(super) node: Option<usize>,
}

thread_local! {
    /// The background of the innermost region or container whose sheet gives it one.
    static SURFACE: std::cell::Cell<Option<egui::Color32>> = const { std::cell::Cell::new(None) };
}

/// The background of the region or container something is drawn in, where the sheet gives it
/// one, else `fallback` (a token): for a part that takes its region's color (a stop button on
/// the launcher, a ruler's rows) and so matches a theme that styles that region. A region's
/// background writes no token (#1233), so the part asks for it here.
pub fn surface_or(fallback: egui::Color32) -> egui::Color32 {
    SURFACE.with(std::cell::Cell::get).unwrap_or(fallback)
}

/// Whether a region or container in scope gives itself a background.
pub fn has_surface() -> bool {
    SURFACE.with(std::cell::Cell::get).is_some()
}

/// [`surface_or`] for something that must hide what is under it, a modal dialog's panel or the
/// dim behind it: the region's background only while it is opaque, else `fallback`. On a
/// see-through window the region's background is clear, which would leave the dialog with no
/// fill and its text over the project.
pub fn opaque_surface_or(fallback: egui::Color32) -> egui::Color32 {
    SURFACE.with(std::cell::Cell::get).filter(|surface| surface.a() == u8::MAX).unwrap_or(fallback)
}

thread_local! {
    /// The `background-color` the innermost element in scope gives itself, if its sheet does.
    static OWN: std::cell::Cell<Option<egui::Color32>> = const { std::cell::Cell::new(None) };
}

/// The innermost element's own `background-color` where its sheet sets one, else `fallback` (a
/// token): for the panel of a dialog, which a theme may style on `dialog` but which must not take
/// the enclosing window's color, as [`surface_or`] would.
pub fn own_background_or(fallback: egui::Color32) -> egui::Color32 {
    OWN.with(std::cell::Cell::get).unwrap_or(fallback)
}

/// Runs `body` as if drawn inside a region whose sheet gives it `surface`.
#[cfg(test)]
pub(crate) fn with_surface<R>(surface: egui::Color32, body: impl FnOnce() -> R) -> R {
    let before = SURFACE.with(|s| s.replace(Some(surface)));
    let result = body();
    SURFACE.with(|s| s.set(before));
    result
}

thread_local! {
    /// The style of the innermost element that has one, for the properties CSS inherits: the font
    /// size [`super::theme::ui_font`] and the text shadows [`super::native_css::paint_text`] draw with.
    static INHERITED: RefCell<Option<super::native_css::Computed>> = const { RefCell::new(None) };
}

/// The `font-size` the text drawn now inherits, or `fallback` where no sheet sets one.
pub(super) fn inherited_font_size(fallback: f32) -> f32 {
    INHERITED.with(|inherited| {
        inherited.borrow().as_ref().filter(|style| style.authored.font_size).map_or(fallback, |style| style.font_size)
    })
}

/// Calls `paint` with the style the text drawn now inherits its `text-shadow` from, if any.
pub(super) fn with_inherited<R>(paint: impl FnOnce(Option<&super::native_css::Computed>) -> R) -> R {
    INHERITED.with(|inherited| paint(inherited.borrow().as_ref()))
}

impl Scope {
    /// This element's own style: the one resolved for its node, never an enclosing element's.
    pub(super) fn style(&self) -> Option<super::native_css::Computed> {
        super::native_css::style_of(self.node)
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        INHERITED.with(|inherited| *inherited.borrow_mut() = self.inherited.take());
        // `surface` is `Some` exactly when `enter_inner` replaced `SURFACE`, so only then is there
        // anything to put back.
        if let Some(surface) = self.surface {
            SURFACE.with(|s| s.set(surface));
        }
        OWN.with(|o| o.set(self.own_before));
        if self.node.is_some() {
            super::native_css::leave();
        }
        STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
}

/// Puts the element `class` in the style tree and in scope. `prepare` gives its node what
/// the app knows about it (its attributes, its variables) before its style is looked up.
pub(super) fn enter_inner(
    class: super::element::Name,
    name: Option<&str>,
    response: Option<&egui::Response>,
    prepare: impl FnOnce(usize),
) -> Scope {
    let node = super::native_css::enter(class, name, response);
    if let Some(node) = node {
        prepare(node);
    }
    STACK.with(|s| s.borrow_mut().push(class));
    let own = super::native_css::style_of(node);
    let own_before = OWN.with(|o| o.replace(own.as_ref().filter(|v| v.authored.background).map(|v| v.background)));
    let surface = own
        .as_ref()
        .filter(|values| values.authored.background && class.is_surface())
        .map(|values| SURFACE.with(|s| s.replace(Some(values.background))));
    // An element without a style of its own (not collected) inherits what its parent did.
    let inherited = INHERITED.with(|inherited| {
        let mut inherited = inherited.borrow_mut();
        match own {
            Some(own) => inherited.replace(own),
            None => inherited.clone(),
        }
    });
    Scope { inherited, surface, own_before, node }
}

/// The ink that keeps the text of the element whose style is `style` readable on `background`:
/// when the color it inherited (a bar's light text in a menu that opens over a light window) has
/// too little contrast, near black or near white, whichever reads on it; `None` when the inherited
/// color reads. Its caller gives it to the element's text (egui's `override_text_color`).
pub(super) fn readable_on(
    style: Option<super::native_css::Computed>,
    background: egui::Color32,
) -> Option<egui::Color32> {
    use super::theme::contrast;
    let inherited = style?.color();
    if contrast(inherited, background) >= 3.0 {
        return None;
    }
    let (dark, light) = (egui::Color32::from_rgb(0x1a, 0x1a, 0x1a), egui::Color32::from_rgb(0xf4, 0xf4, 0xf4));
    Some(if contrast(dark, background) >= contrast(light, background) { dark } else { light })
}
use super::element::{ARRANGEMENT, DEVICE, DEVICE_CONTROL, Entered};
use suhina_style::property::Property;

/// Whether `el`, a value control, is drawn as a knob: the sheet's `appearance: knob` or `field`
/// on it or an element it is in (`mixer pan { appearance: knob; }`), else the user's preference.
pub fn knob_preference(el: &Entered, fallback: bool) -> bool {
    match el.style().and_then(|style| style.keyword(Property::Appearance)) {
        Some("knob") => true,
        Some("field") => false,
        _ => fallback,
    }
}

/// Whether a value drag on `el` hides the pointer: the sheet's `drag-pointer: hidden` or
/// `visible` on it or an element it is in, else the user's setting (`fallback`).
pub fn drag_hides_pointer(el: &Entered, fallback: bool) -> bool {
    match el.style().and_then(|style| style.keyword(Property::DragPointer)) {
        Some("hidden") => true,
        Some("visible") => false,
        _ => fallback,
    }
}

/// Whether the sheet draws a track's artwork behind `el` (`track-column { track-artwork: on; }`).
pub fn track_artwork(el: &Entered) -> bool {
    el.style().and_then(|style| style.keyword(Property::TrackArtwork)) == Some("on")
}

/// The Arrangement view's settings as the theme gives them (`arrangement { track-height: 96px; }`).
fn arrangement() -> Option<super::native_css::Computed> {
    super::native_css::settings_of(&[ARRANGEMENT])
}

/// The side the theme puts the Arrangement view's track headers on (`arrangement {
/// track-headers: left }`), when it says one: `Some(true)` for the left.
pub fn theme_track_headers_left() -> Option<bool> {
    match arrangement()?.keyword(Property::TrackHeaders)? {
        "left" => Some(true),
        "right" => Some(false),
        _ => None,
    }
}

/// The least and most a theme's row height for tracks may be, in points.
const MIN_TRACK_HEIGHT: f32 = 20.0;
const MAX_TRACK_HEIGHT: f32 = 400.0;

/// The height a theme gives an Arrangement track that has none of its own (`arrangement {
/// track-height: 96px }`), in place of Settings › Arrangement's default size.
pub fn theme_track_height() -> Option<f32> {
    arrangement()?.points(Property::TrackHeight).filter(|v| (MIN_TRACK_HEIGHT..=MAX_TRACK_HEIGHT).contains(v))
}

/// The narrowest the theme lets the Arrangement view's header column be (`arrangement {
/// header-min-width: 330px }`): the width its header layout was made for, which the header's
/// narrower layouts would change. From 160 to 520 points.
pub fn theme_header_min_width() -> Option<f32> {
    arrangement()?.points(Property::HeaderMinWidth).filter(|v| (160.0..=520.0).contains(v))
}

/// How strongly the theme lets the track's color tint its Arrangement header (`arrangement {
/// header-tint: 0 }` for none, up to 100), over the user's header color strength; a see-through
/// theme takes the native tint away with 0.
pub fn theme_header_tint() -> Option<u8> {
    arrangement()?.integer(Property::HeaderTint).and_then(|v| u8::try_from(v).ok()).filter(|v| *v <= 100)
}

/// How a device panel's generated parameter list is laid out: the columns of the device's grid
/// (`device { grid-template-columns: repeat(3, 1fr); }`, at most 8) side by side, each cell as
/// tall as `device-control`'s `height` (16 to 160 points).
pub fn theme_param_grid() -> (usize, Option<f32>) {
    use suhina_style::value::Value;
    let columns = match super::native_css::settings_of(&[DEVICE])
        .and_then(|style| style.authored_value(Property::GridTemplateColumns))
    {
        Some(Value::TrackList(tracks)) => tracks.len().clamp(1, 8),
        _ => 1,
    };
    let row = super::native_css::settings_of(&[DEVICE, DEVICE_CONTROL])
        .and_then(|style| style.height)
        .filter(|v| (16.0..=160.0).contains(v));
    (columns, row)
}

/// Where a device panel's generated parameters show their names (`device { param-label: top }`):
/// `left`, `top` or `hidden`, over what each device says.
pub fn theme_param_label() -> Option<&'static str> {
    super::native_css::settings_of(&[DEVICE])?.keyword(Property::ParamLabel)
}

/// Whether an element `name` encloses what is drawn now (`pan` around a pan's knob).
pub fn within(name: super::element::Name) -> bool {
    STACK.with(|stack| stack.borrow().contains(&name))
}
/// The view being drawn, for artwork of one view: `mixer` (a strip, in any view), `session` or
/// `arrangement`.
pub fn view() -> Option<&'static str> {
    STACK.with(|stack| {
        let stack = stack.borrow();
        use super::element::{ARRANGEMENT, MIXER, SESSION};
        [MIXER, SESSION, ARRANGEMENT].into_iter().find(|view| stack.contains(view)).map(super::element::Name::name)
    })
}

/// Applies authored values to ordinary egui widgets as well as native painters.
/// The guard reborrows the same Ui: widget ids and layout are unchanged, and early
/// returns restore the caller's style without unsafe pointers or a new child Ui.
pub struct UiStyle<'a> {
    ui: &'a mut egui::Ui,
    previous: Option<std::sync::Arc<egui::Style>>,
    previous_clip: Option<egui::Rect>,
}
impl UiStyle<'_> {
    /// Bound both native painting and interaction to CSS geometry, restoring the
    /// caller's clipping on return without creating a different widget identity.
    pub fn clipped_to(mut self, rect: egui::Rect) -> Self {
        let previous = self.ui.clip_rect();
        self.previous_clip = Some(previous);
        self.ui.set_clip_rect(previous.intersect(rect));
        self
    }
}
impl std::ops::Deref for UiStyle<'_> {
    type Target = egui::Ui;
    fn deref(&self) -> &Self::Target {
        &*self.ui
    }
}
impl std::ops::DerefMut for UiStyle<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut *self.ui
    }
}
impl Drop for UiStyle<'_> {
    fn drop(&mut self) {
        if let Some(previous) = self.previous_clip.take() {
            self.ui.set_clip_rect(previous);
        }
        if let Some(previous) = self.previous.take() {
            self.ui.set_style(previous);
        }
    }
}
/// The outline `own`'s rule gives over the `existing` one: its color, and its width only when the
/// rule authors a width (0 included, which removes the line) that is one all round. A rule that
/// gives a color alone keeps the width, as egui's separators in a menu are drawn with a
/// widget's outline and a color is not a reason to hide them.
fn outline(own: &super::native_css::Computed, existing: egui::Stroke) -> egui::Stroke {
    let width = if own.authored.border_width { own.even_border().unwrap_or(existing.width) } else { existing.width };
    egui::Stroke::new(width, own.border)
}

/// What the sheet's generic rules say about egui's own widgets: `button` (plain, `:hover`,
/// `:active`) for buttons, check boxes and drop-downs, `button[checked]` for the
/// selection, and `text-input` for text fields; at the root also `text-input:focus`, `menu` for
/// menus and pop-ups, and `scroll-bar` (plain, `:hover`, `:active`) for scroll handles. The one
/// mapping both a style scope ([`ui_for`]) and the root's `Visuals` ([`root_visuals`]) use.
pub(super) struct WidgetRules {
    controls: [Option<super::native_css::Computed>; 3],
    /// What `button[checked]` says of the selection's fill and ink, where it differs from `button`.
    chosen: (Option<egui::Color32>, Option<egui::Color32>),
    input: Option<super::native_css::Computed>,
    focused_input: Option<super::native_css::Computed>,
    menu: Option<super::native_css::Computed>,
    bars: [Option<super::native_css::Computed>; 3],
}
impl WidgetRules {
    /// The rules, each element's style given by `look`: its style as drawn in a scope, or a
    /// lookup that adds nothing to the style tree at the root (`root`: also the elements only
    /// the root's `Visuals` take).
    pub(super) fn read(
        look: impl Fn(super::element::Builder<'static>) -> Option<super::native_css::Computed>,
        root: bool,
    ) -> Self {
        use super::element::{BUTTON, Checked, MENU, SCROLL_BAR, TEXT_INPUT};
        let control = |hovered: bool, pressed: bool| {
            look(BUTTON.pointer(hovered, pressed, false)).filter(|c| {
                c.authored.background
                    || c.authored.border
                    || c.authored.border_width
                    || c.authored.color
                    || c.authored.radius
            })
        };
        let input = |c: &super::native_css::Computed| c.authored.background || c.authored.border || c.authored.color;
        let plain_input = look(TEXT_INPUT.builder());
        // Only what `:focus` changes about the outline is the focus's: the plain rule's border is
        // every field's.
        let focused_input = if root {
            look(TEXT_INPUT.builder().focused(true)).filter(|focused| {
                plain_input
                    .as_ref()
                    .is_none_or(|plain| plain.border != focused.border || plain.border_sides != focused.border_sides)
                    && (focused.authored.border || focused.authored.border_width)
            })
        } else {
            None
        };
        Self {
            // Not `button:disabled`: egui fades a disabled widget in its own state's look, and its
            // non-interactive look is its lines, frames and labels, `widget[kind="static"]`'s
            // (#1487).
            controls: [control(false, false), control(true, false), control(true, true)],
            // `button[checked]`: a chosen item in a list or a menu (egui's selection).
            // Only what the state itself says: a rule for every `button` is not the selection's.
            chosen: {
                // Looked up without a place in the style tree, and before the state's own.
                let plain = BUTTON.builder().probe().style().cloned();
                let chosen = look(BUTTON.attr(Checked, true));
                let unlike = |own: fn(&super::native_css::Computed) -> Option<egui::Color32>| {
                    chosen.as_ref().and_then(own).filter(|c| Some(*c) != plain.as_ref().and_then(own))
                };
                (
                    unlike(|c| c.authored.background.then_some(c.background)),
                    unlike(|c| c.authored.color.then_some(c.color)),
                )
            },
            input: plain_input.filter(input),
            focused_input,
            menu: if root {
                look(MENU.builder()).filter(|c| {
                    c.authored.background
                        || c.authored.border
                        || c.authored.border_width
                        || c.authored.radius
                        || c.authored.box_shadow
                })
            } else {
                None
            },
            bars: if root {
                [(false, false), (true, false), (true, true)].map(|(hovered, pressed)| {
                    look(SCROLL_BAR.pointer(hovered, pressed, false)).filter(|c| c.authored.background)
                })
            } else {
                [None, None, None]
            },
        }
    }

    /// Whether the sheet says anything about these widgets.
    pub(super) fn any(&self) -> bool {
        self.controls.iter().any(Option::is_some)
            || self.chosen != (None, None)
            || self.input.is_some()
            || self.focused_input.is_some()
            || self.menu.is_some()
            || self.bars.iter().any(Option::is_some)
    }

    /// Writes what the rules say over `visuals`, which keep every other value they hold.
    pub(super) fn apply(&self, visuals: &mut egui::Visuals) {
        let [idle, hovered, pressed] = &self.controls;
        for (widget, own) in [
            (&mut visuals.widgets.inactive, idle.as_ref()),
            (&mut visuals.widgets.hovered, hovered.as_ref()),
            (&mut visuals.widgets.active, pressed.as_ref()),
            (&mut visuals.widgets.open, pressed.as_ref()),
        ] {
            let Some(own) = own else { continue };
            if own.authored.background {
                widget.bg_fill = own.background;
                widget.weak_bg_fill = own.background;
            }
            // egui draws one outline all round: sides of different widths (an underline, `0 0
            // 2px`) leave its width as it was, and only a color is taken (#1336).
            if own.authored.border || own.authored.border_width {
                widget.bg_stroke = outline(own, widget.bg_stroke);
            }
            if own.authored.color {
                widget.fg_stroke.color = own.color;
            }
            if own.authored.radius {
                widget.corner_radius = egui::CornerRadius::same(own.radius.clamp(0.0, 128.0) as u8);
            }
        }
        // egui draws a scroll handle in a widget's `bg_fill` (not the `weak_bg_fill` of its
        // buttons), so `scroll-bar` writes only that.
        for (widget, own) in [
            (&mut visuals.widgets.inactive, self.bars[0].as_ref()),
            (&mut visuals.widgets.hovered, self.bars[1].as_ref()),
            (&mut visuals.widgets.active, self.bars[2].as_ref()),
        ] {
            if let Some(own) = own {
                widget.bg_fill = own.background;
            }
        }
        if let Some(fill) = self.chosen.0 {
            visuals.selection.bg_fill = fill;
        }
        if let Some(ink) = self.chosen.1 {
            visuals.selection.stroke.color = ink;
        }
        if let Some(input) = &self.input {
            if input.authored.background {
                visuals.extreme_bg_color = input.background;
                visuals.text_edit_bg_color = Some(input.background);
            }
            if input.authored.color {
                visuals.widgets.inactive.fg_stroke.color = input.color;
            }
        }
        // egui outlines a focused text field with the selection's stroke.
        if let Some(focused) = &self.focused_input {
            if focused.authored.border {
                visuals.selection.stroke.color = focused.border;
            }
            visuals.selection.stroke.width = outline(focused, visuals.selection.stroke).width;
        }
        if let Some(menu) = &self.menu {
            apply_menu(menu, visuals);
        }
    }
}

/// egui already reserves the frame stroke outside the inner margin. CSS insets include
/// the border, so count it only once. Leave the default alone for paint-only themes.
pub(crate) fn popup_margin(style: &super::native_css::Computed, stroke: f32) -> Option<egui::Margin> {
    use suhina_style::property::Property::{PaddingBottom, PaddingLeft, PaddingRight, PaddingTop};
    let padded =
        [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft].iter().any(|&p| style.authored_value(p).is_some());
    if !padded && !style.authored.border_width {
        return None;
    }
    let [top, right, bottom, left] = style.insets().map(|n| (n - stroke).round().clamp(0.0, 127.0) as i8);
    Some(egui::Margin { top, right, bottom, left })
}

/// egui frames its menus and pop-ups with the window's fill and stroke: `menu`'s rules over them.
pub(super) fn apply_menu(menu: &super::native_css::Computed, visuals: &mut egui::Visuals) {
    // From whichever sheet gives it, the user-agent's included (see `floating::frame`).
    if menu.authored.background || menu.background.a() > 0 {
        visuals.window_fill = menu.background;
    }
    if menu.authored.border || menu.authored.border_width {
        visuals.window_stroke = outline(menu, visuals.window_stroke);
    }
    if menu.authored.radius {
        visuals.menu_corner_radius = egui::CornerRadius::same(menu.radius.clamp(0.0, 128.0) as u8);
    }
    if menu.authored.box_shadow {
        visuals.popup_shadow = menu.egui_shadow();
    }
}

/// `popup`'s style where a pop-up opens from now (a drop-down's list), when a sheet says anything
/// about its frame or its blur: there, a device panel's sheet reaches it, which the root's never
/// does.
pub(super) fn popup_in_scope() -> Option<super::native_css::Computed> {
    super::element::POPUP.builder().style().filter(|c| {
        popup_margin(c, 0.0).is_some()
            || c.authored.background
            || c.authored.border
            || c.authored.border_width
            || c.authored.radius
            || c.authored.box_shadow
            || c.text(suhina_style::property::Property::BackdropFilter).is_some()
    })
}

/// egui's `Visuals` at the root: `widget`'s (`fallback`), with what the sheet's rules for
/// egui's own widgets say written over them. Every element is looked up without entering it, so
/// the style tree has none of them; with no rule, or no style engine, they are `fallback`'s.
pub(super) fn root_visuals(fallback: egui::Visuals) -> egui::Visuals {
    let mut visuals = fallback;
    let rules = WidgetRules::read(|element| element.probe().style().cloned(), true);
    rules.apply(&mut visuals);
    super::theme::unseen_strokes_take_no_room(&mut visuals);
    visuals
}

/// egui's own widgets in `ui` styled as the element whose style is `values` (`surface` for a
/// region or container, whose background lies behind its widgets rather than filling them).
pub(super) fn ui_for(ui: &mut egui::Ui, values: Option<super::native_css::Computed>, surface: bool) -> UiStyle<'_> {
    let color = values.as_ref().filter(|style| style.authored.color).map(|style| style.color);
    let font = values.as_ref().filter(|style| style.authored.font_size).map(|style| style.font_size);
    // A control's own radius and border (a drop-down's, a field's) are its egui widget's. A region's
    // or container's (a menu, Settings, a dialog) are its frame's, not each of its widgets': they
    // take theirs from the `button` rules that reach them (`menu button`), so a round menu's rows
    // are not pills with a rim of the menu's (#1487).
    let radius = values.as_ref().filter(|style| style.authored.radius && !surface).map(|style| style.radius);
    // A border the sheet gives (a width, 0 for none) is the ordinary widgets' outline too, in
    // every state: without it they keep egui's own. Only one width all round: a bar's line along
    // one side is not a box round each of its buttons (#1336).
    let border = values
        .as_ref()
        .filter(|style| style.authored.border_width && !surface)
        .and_then(|style| style.even_border().map(|width| egui::Stroke::new(width, style.border)));
    // A panel's or view's background is the surface behind its widgets, not their fill: a
    // device panel's color would otherwise hide its sliders' rails.
    let fill = values.as_ref().filter(|style| style.authored.background && !surface).map(|style| style.background);
    // egui's own widgets in the scope (Settings, dialogs, the start page, the browser) take the
    // sheet's generic control rules, the same ones the root's `Visuals` are built from.
    let rules = WidgetRules::read(|element| element.style(), false);
    let has_controls = rules.any();
    let previous = if color.is_some()
        || font.is_some()
        || radius.is_some()
        || border.is_some()
        || fill.is_some()
        || has_controls
    {
        let previous = ui.style().clone();
        let style = ui.style_mut();
        rules.apply(&mut style.visuals);
        // egui's lines, frames and labels in the scope are not its widgets: they keep
        // `widget[kind="static"]`'s look (#1487).
        if let Some(stroke) = border {
            for widget in [
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
                &mut style.visuals.widgets.open,
            ] {
                widget.bg_stroke = stroke;
            }
            style.visuals.selection.stroke.width = style.visuals.selection.stroke.width.min(stroke.width.max(1.0));
        }
        if let Some(fill) = fill {
            for widget in [&mut style.visuals.widgets.inactive, &mut style.visuals.widgets.open] {
                widget.bg_fill = fill;
                widget.weak_bg_fill = fill;
            }
        }
        if let Some(color) = color {
            style.visuals.override_text_color = Some(color);
        }
        if let Some(size) = font {
            for font in style.text_styles.values_mut() {
                font.size = size;
            }
        }
        if let Some(radius) = radius {
            let radius = egui::CornerRadius::same(radius.clamp(0.0, 128.0) as u8);
            for widget in [
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
                &mut style.visuals.widgets.open,
            ] {
                widget.corner_radius = radius;
            }
        }
        Some(previous)
    } else {
        None
    };
    UiStyle { ui, previous, previous_clip: None }
}

/// What the rows of a control's open list take (a drop-down's): `styled`, the control's own
/// style in its scope, with what CSS does not inherit, the widgets' radius, outline and fill, as
/// they are in `around` (the style around the control) under the sheet's rules for egui's widgets
/// in the scope (`dropdown button`). Its words and font size stay the control's. The rows are not
/// the field, so a pill field's rows are not pills (#1487).
pub(super) fn rows_in_scope(around: &egui::Style, styled: &egui::Style) -> egui::Style {
    let mut plain = around.visuals.clone();
    WidgetRules::read(|element| element.style(), false).apply(&mut plain);
    let mut rows = styled.clone();
    for (row, plain) in [
        (&mut rows.visuals.widgets.inactive, &plain.widgets.inactive),
        (&mut rows.visuals.widgets.hovered, &plain.widgets.hovered),
        (&mut rows.visuals.widgets.active, &plain.widgets.active),
        (&mut rows.visuals.widgets.open, &plain.widgets.open),
    ] {
        row.corner_radius = plain.corner_radius;
        row.bg_stroke = plain.bg_stroke;
        row.bg_fill = plain.bg_fill;
        row.weak_bg_fill = plain.weak_bg_fill;
    }
    rows.visuals.selection.stroke.width = plain.selection.stroke.width;
    rows
}

#[cfg(test)]
#[path = "style_class_tests.rs"]
mod tests;
