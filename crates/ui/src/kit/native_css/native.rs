// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The native style engine's adapter: sheets in, `Computed` paint values and rectangles out.
use super::{Authored, Computed, Engine, StyleNode, Styled, element_id, name_of, shadows, text};
use egui::{Color32, Rect, Vec2};
use std::sync::Arc;
use suhina_style::{
    cascade::{self, AppliedSheet, ComputedStyle, Layer},
    media::Viewport,
    property::Property,
    selector::{Element, Tree},
    sheet::Sheet,
    value::{Color, Length, Value},
};

/// The border's side widths, in `padding`'s order: top, right, bottom, left.
const BORDER_SIDES: [Property; 4] =
    [Property::BorderTopWidth, Property::BorderRightWidth, Property::BorderBottomWidth, Property::BorderLeftWidth];

const MAX_PARSED_SHEETS: usize = 64;

type SheetKey = (u64, usize);
type CachedSheet = (Arc<str>, Arc<Sheet>);

#[derive(Default)]
pub(in crate::kit) struct SheetCache(std::sync::Mutex<std::collections::HashMap<SheetKey, CachedSheet>>);

impl SheetCache {
    pub(in crate::kit) fn get_or_parse(&self, source: &str) -> Option<Arc<Sheet>> {
        use std::hash::{Hash, Hasher};

        let mut hasher = std::hash::DefaultHasher::new();
        source.hash(&mut hasher);
        let key = (hasher.finish(), source.len());
        if let Ok(guard) = self.0.lock()
            && let Some((stored, sheet)) = guard.get(&key)
            && stored.as_ref() == source
        {
            return Some(Arc::clone(sheet));
        }
        let sheet = Arc::new(Sheet::parse(source).ok()?);
        if let Ok(mut guard) = self.0.lock() {
            if let Some((stored, existing)) = guard.get(&key)
                && stored.as_ref() == source
            {
                return Some(Arc::clone(existing));
            }
            if guard.len() >= MAX_PARSED_SHEETS && !guard.contains_key(&key) {
                guard.clear();
            }
            guard.insert(key, (Arc::from(source), Arc::clone(&sheet)));
        }
        Some(sheet)
    }
}

/// `source` parsed once per process while cached: scenes and threads share immutable `Sheet`s.
pub(in crate::kit) fn parsed_sheet(source: &str) -> Option<Arc<Sheet>> {
    static SHEETS: std::sync::OnceLock<SheetCache> = std::sync::OnceLock::new();
    SHEETS.get_or_init(SheetCache::default).get_or_parse(source)
}

pub(super) struct Paint {
    sheet: Arc<Sheet>,
    /// Whether the base sheet applies under the theme (`"base": "none"` turns it off).
    base: bool,
    /// The theme's color map as a `:root` rule ([`super::set_colors`]), in the base tier.
    colors: Option<Arc<Sheet>>,
    /// The window's faded colors over a backdrop ([`super::set_window_opacity`]), in the base tier.
    window: Option<Arc<Sheet>>,
    /// The whole tree's element styles, kept by what each depends on, so a tree that changed in a
    /// few elements works out only those (#1489).
    cache: std::cell::RefCell<cascade::StyleCache>,
    /// The paint values of the styles in `cache`, by the same key, with the style they were made
    /// from.
    paints: std::cell::RefCell<std::collections::HashMap<u64, Computed>>,
    /// The elements the sheets test for `:hover`, with the sheets key they were found for.
    hovered: std::cell::RefCell<Option<(u64, Arc<suhina_style::selector::StateNames>)>>,
}

impl Paint {
    /// `None` when the sheet does not parse at all. Declarations the engine does not know are
    /// skipped with a notice, as CSS does, and the rest applies.
    pub fn new(source: &str, base: bool) -> Option<Self> {
        let sheet = parsed_sheet(source)?;
        Some(Self {
            sheet,
            base,
            colors: None,
            window: None,
            cache: Default::default(),
            paints: Default::default(),
            hovered: Default::default(),
        })
    }

    /// Uses the theme's color map `colors` and the window's rule `window` from now on.
    pub fn set_base(&mut self, base: bool, colors: Option<Arc<Sheet>>, window: Option<Arc<Sheet>>) {
        self.base = base;
        self.colors = colors;
        self.window = window;
        self.cache.borrow_mut().clear();
        self.paints.borrow_mut().clear();
        self.hovered.borrow_mut().take();
    }

    /// [`Paint::styles`] shared through the cache: each element's style with its key.
    /// `sheets_key` changes whenever the variant's, a device panel's or the user's sheet does.
    fn styles_shared(
        &self,
        tree: &Tree,
        viewport: Viewport,
        variant: Option<&Sheet>,
        devices: &[(&Sheet, usize)],
        user: Option<&Sheet>,
        sheets_key: u64,
    ) -> Option<Vec<(u64, Arc<ComputedStyle>)>> {
        let mut cache = self.cache.borrow_mut();
        let styles =
            cascade::compute_shared(tree, viewport, &self.applied(variant, devices, user), sheets_key, &mut cache);
        if styles.is_err() {
            cache.clear();
        }
        styles.ok()
    }

    /// The paint values of `style`, kept under `key` while it is the style they were made from.
    fn paint_of(&self, key: u64, style: Arc<ComputedStyle>) -> Computed {
        let mut paints = self.paints.borrow_mut();
        if let Some(paint) = paints.get(&key).filter(|paint| Arc::ptr_eq(&paint.resolved, &style)) {
            return paint.clone();
        }
        let paint = computed_from(style);
        if paints.len() >= cascade::MAX_CACHED_STYLES {
            paints.clear();
        }
        paints.insert(key, paint.clone());
        paint
    }

    /// The elements the sheets test for `:hover` ([`cascade::state_names`]), kept while
    /// `sheets_key` is the same.
    fn hover_names(
        &self,
        variant: Option<&Sheet>,
        devices: &[(&Sheet, usize)],
        user: Option<&Sheet>,
        sheets_key: u64,
    ) -> Arc<suhina_style::selector::StateNames> {
        let mut kept = self.hovered.borrow_mut();
        if let Some((key, names)) = kept.as_ref()
            && *key == sheets_key
        {
            return Arc::clone(names);
        }
        let names = Arc::new(cascade::state_names(&self.applied(variant, devices, user), "hover"));
        *kept = Some((sheets_key, Arc::clone(&names)));
        names
    }

    /// How many element styles the last whole-tree resolve worked out rather than took from the
    /// cache.
    pub(super) fn computed_last(&self) -> usize {
        self.cache.borrow().computed()
    }

    /// The cascade of the user-agent sheet, the base tier (the core variables, the base sheet, the
    /// theme's color map and the window's faded colors), the theme, the chosen variant's values,
    /// device panel sheets (each bounded to its panel's element) and the user's sheet, in that
    /// order of precedence.
    fn styles(
        &self,
        tree: &Tree,
        viewport: Viewport,
        variant: Option<&Sheet>,
        devices: &[(&Sheet, usize)],
        user: Option<&Sheet>,
    ) -> Option<Vec<ComputedStyle>> {
        cascade::compute(tree, viewport, &self.applied(variant, devices, user)).ok()
    }

    /// The sheets of [`Paint::styles`], in their order.
    fn applied<'s>(
        &'s self,
        variant: Option<&'s Sheet>,
        devices: &[(&'s Sheet, usize)],
        user: Option<&'s Sheet>,
    ) -> Vec<AppliedSheet<'s>> {
        let mut sheets = Vec::with_capacity(8 + devices.len().min(16));
        if let Some(agent) = user_agent() {
            sheets.push(AppliedSheet { sheet: agent, layer: Layer::UserAgent, root: None });
        }
        for sheet in base_tier(self.base).into_iter().chain(self.colors.as_deref()).chain(self.window.as_deref()) {
            sheets.push(AppliedSheet { sheet, layer: Layer::Base, root: None });
        }
        sheets.push(AppliedSheet { sheet: &self.sheet, layer: Layer::Theme, root: None });
        if let Some(variant) = variant {
            sheets.push(AppliedSheet { sheet: variant, layer: Layer::Variant, root: None });
        }
        for (sheet, root) in devices.iter().take(16) {
            sheets.push(AppliedSheet { sheet, layer: Layer::Device, root: Some(*root) });
        }
        if let Some(user) = user {
            sheets.push(AppliedSheet { sheet: user, layer: Layer::User, root: None });
        }
        sheets
    }
}

/// Suhina's base sheet, parsed once.
fn base_sheet() -> Option<&'static Sheet> {
    static SHEET: std::sync::OnceLock<Option<Sheet>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| Sheet::parse(suhina_theme_package::BASE_SHEET).ok()).as_ref()
}

/// The fixed sheets of the base tier: the core variables' registrations, with Suhina Studio's
/// values, and the base sheet when `base`.
fn base_tier(base: bool) -> Vec<&'static Sheet> {
    let core = crate::kit::theme_vars::core_registrations();
    core.into_iter().chain(base.then(base_sheet).flatten()).collect()
}

/// Suhina's user-agent sheet, parsed once: the first tier of every cascade.
pub(in crate::kit) fn user_agent() -> Option<&'static Sheet> {
    static SHEET: std::sync::OnceLock<Option<Sheet>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| Sheet::parse(suhina_theme_package::USER_AGENT_SHEET).ok()).as_ref()
}

/// The color Suhina's base sheet alone gives the element `name` with `attributes`
/// (`sample-point[kind="kick"]`), with Suhina Studio's colors, as the element's own rule: what it
/// looks like where no sheet styles the window. `None` where the sheet gives it no color.
pub fn base_color(name: &str, attributes: &[(&str, &str)]) -> Option<Color32> {
    base_property(None, name, attributes, Property::Color)
}

/// The `background-color` Suhina's base sheet alone gives the element `name` with `attributes`
/// inside the element `within` (`arrangement clip[muted]`), as [`base_color`] does for `color`.
/// `None` where it gives none.
pub fn base_background(within: Option<&str>, name: &str, attributes: &[(&str, &str)]) -> Option<Color32> {
    base_property(within, name, attributes, Property::BackgroundColor)
}

fn base_property(within: Option<&str>, name: &str, attributes: &[(&str, &str)], property: Property) -> Option<Color32> {
    let parent = within.map(|ancestor| Element::new(ancestor, None));
    let element = attributes.iter().fold(Element::new(name, parent.as_ref().map(|_| 0)), |element, (name, value)| {
        element.with_attribute(name, value)
    });
    let tree = Tree::new(parent.into_iter().chain(std::iter::once(element)).collect()).ok()?;
    let viewport = Viewport { width: 1280.0, height: 800.0, reduced_motion: false, light: false };
    let sheets: Vec<AppliedSheet<'_>> =
        base_tier(true).into_iter().map(|sheet| AppliedSheet { sheet, layer: Layer::Base, root: None }).collect();
    let style = cascade::last_style(&tree, None, viewport, &sheets).ok()?;
    let value = style.get(property);
    if value == property.initial() { None } else { super::value_color(&value) }
}

fn viewport(engine: &Engine) -> Viewport {
    Viewport {
        width: engine.size[0] as f32,
        height: engine.size[1] as f32,
        reduced_motion: !engine.motion,
        light: engine.light,
    }
}

fn variant(engine: &Engine) -> Option<&Sheet> {
    engine.variant.as_ref().map(|(_, sheet)| sheet.as_ref())
}

/// `html` and under it `body`, and under that the `window` element when the window is laid out:
/// the ancestors painting has, so a rule through `body` matches in layout as it does when painted.
pub(super) fn roots(window: bool) -> Vec<Element> {
    let mut roots = vec![Element::new("html", None), Element::new("body", Some(0))];
    if window {
        roots.push(Element::new("window", Some(1)));
    }
    roots
}

/// A host element of the registry's `name`, with an optional id and project object.
pub(super) fn element(name: &str, id: Option<&str>, object: Option<&str>, parent: Option<usize>) -> Element {
    let mut element = Element::new(name, parent);
    element.id = id.map(str::to_owned);
    element.object = object.map(str::to_owned);
    element.states.push("enabled".into());
    element
}

/// The style tree's element for `node`, under the element at `parent`.
fn element_of(engine: &Engine, node: &StyleNode, parent: usize) -> Element {
    let mut element = Element::new(node.element.name(), Some(parent));
    element.id = Some(element_id(engine, node));
    element.object = name_of(engine, node).map(str::to_owned);
    element.attributes.clone_from(&node.attributes);
    element.states.push(if node.state & 4 != 0 { "disabled" } else { "enabled" }.into());
    for (bit, state) in [(1, "hover"), (2, "active"), (8, "focus"), (8, "focus-visible")] {
        if node.state & bit != 0 {
            element.states.push(state.into());
        }
    }
    // What the app knows about the element is an attribute: `[checked]`, `[selected]`.
    for (bit, attribute) in super::HOST_STATES {
        if node.state & bit != 0 {
            element.attributes.push((attribute.into(), String::new()));
        }
    }
    element
}

/// The style of the element at `at` in this frame's tree, worked out from its parent's and the
/// elements it is in, without its siblings: as `Resolver::leaf_style` styles a leaf.
pub(super) fn fresh(engine: &mut Engine, at: usize) -> Option<Styled> {
    let mut chain = vec![at];
    while let Some(parent) = chain.last().and_then(|&node| engine.nodes.get(node)).and_then(|node| node.parent) {
        chain.push(parent);
    }
    chain.reverse();
    let parent = match chain.len().checked_sub(2).and_then(|p| chain.get(p)) {
        Some(&parent) => engine.served.get(parent).cloned().flatten()?,
        None => body(engine)?,
    };
    let mut elements = roots(false);
    let mut devices = Vec::new();
    for (index, &node) in chain.iter().enumerate() {
        let node = engine.nodes.get(node)?;
        elements.push(element_of(engine, node, index + 1));
        if let Some(sheet) = (node.sheet != 0).then(|| engine.device_sheets.get(&node.sheet)).flatten() {
            devices.push((sheet.as_ref(), index + 2));
        }
    }
    let tree = Tree::new(elements).ok()?;
    let paint = engine.native.as_ref()?;
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    let sheets = paint.applied(variant(engine), &devices, user);
    let raw = Arc::new(cascade::last_style(&tree, Some(&parent), viewport(engine), &sheets).ok()?);
    Some(Styled { computed: computed_from(Arc::clone(&raw)), raw })
}

/// `html` and `body` under it, the parent of the tree's outermost elements, worked out once.
pub(super) fn body(engine: &mut Engine) -> Option<Arc<ComputedStyle>> {
    if let Some(body) = &engine.body {
        return Some(Arc::clone(body));
    }
    let tree = Tree::new(roots(false)).ok()?;
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    let paint = engine.native.as_ref()?;
    let body = Arc::new(paint.styles(&tree, viewport(engine), variant(engine), &[], user)?.pop()?);
    engine.body = Some(Arc::clone(&body));
    Some(body)
}

pub(super) fn retained(engine: &Engine) -> Option<Vec<(u64, Computed)>> {
    let paint = engine.native.as_ref()?;
    let (tree, devices, sheets_key) = frame_tree(engine)?;
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    let values = paint.styles_shared(&tree, viewport(engine), variant(engine), &devices, user, sheets_key)?;
    Some(
        engine
            .nodes
            .iter()
            .zip(values.into_iter().skip(2))
            .map(|(node, (key, style))| (node.key, paint.paint_of(key, style)))
            .collect(),
    )
}

/// The rules behind `tree`'s element at `node` and its style, with the sheets the frame was
/// styled with ([`frame_tree`]'s tree and device sheets).
pub(super) fn explain(
    engine: &Engine,
    tree: &Tree,
    devices: &[(&Sheet, usize)],
    node: usize,
) -> Result<(ComputedStyle, Vec<cascade::MatchedRule>), String> {
    let paint = engine.native.as_ref().ok_or("no theme sheet styles the window")?;
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    cascade::explain(tree, node, viewport(engine), &paint.applied(variant(engine), devices, user))
}

/// The theme's own sheet, which [`Paint`] styles the window with.
pub(super) fn theme_sheet(engine: &Engine) -> Option<&Sheet> {
    engine.native.as_ref().map(|paint| paint.sheet.as_ref())
}

/// The device panels' sheets with the elements they are the roots of.
pub(super) type DeviceSheets<'a> = Vec<(&'a Sheet, usize)>;

/// How many elements [`frame_tree`] puts before the frame's nodes (`html` and `body`): node `n`
/// is the tree's element `n + FRAME_ROOTS`.
pub(super) const FRAME_ROOTS: usize = 2;

/// This frame's whole style tree, as the frame's styles are worked out from it, with the device
/// panels' sheets and the elements they are the roots of, and the key of what the styles depend on
/// beyond the theme and the base tier.
pub(super) fn frame_tree(engine: &Engine) -> Option<(Tree, DeviceSheets<'_>, u64)> {
    let paint = engine.native.as_ref()?;
    let devices: Vec<(&Sheet, usize)> = engine
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.sheet != 0)
        .filter_map(|(index, node)| {
            engine.device_sheets.get(&node.sheet).map(|sheet| (sheet.as_ref(), index + FRAME_ROOTS))
        })
        .collect();
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    // What the cache's styles depend on beyond the theme and the base tier, which reset it
    // themselves: the variant's and the user's text, and the device panels' sheets in order.
    let sheets_key = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        engine.variant.as_ref().map(|(text, _)| text.as_ref()).hash(&mut hasher);
        engine.user.as_ref().map(|(text, _)| text.as_ref()).hash(&mut hasher);
        for node in engine.nodes.iter().filter(|node| node.sheet != 0 && engine.device_sheets.contains_key(&node.sheet))
        {
            node.sheet.hash(&mut hasher);
        }
        hasher.finish()
    };
    let mut elements = roots(false);
    for node in &engine.nodes {
        elements.push(element_of(engine, node, node.parent.map_or(FRAME_ROOTS - 1, |parent| parent + FRAME_ROOTS)));
    }
    // CSS :hover applies to the ancestors of the pointer target as well; only those a rule tests
    // for it take it, so the pointer moving between elements leaves the window and the rest of
    // the tree above them as they were, and their styles in the cache (#1489).
    let hovered = paint.hover_names(variant(engine), &devices, user, sheets_key);
    for (index, node) in engine.nodes.iter().enumerate().rev() {
        if node.state & 1 == 0 || node.state & super::ASKED != 0 {
            continue;
        }
        let mut parent = elements.get(index + FRAME_ROOTS).and_then(|element| element.parent);
        while let Some(index) = parent {
            let element = elements.get_mut(index)?;
            if hovered.tested(&element.kind, element.id.as_deref())
                && !element.states.iter().any(|state| state == "hover")
            {
                element.states.push("hover".into());
            }
            parent = element.parent;
        }
    }
    Some((Tree::new(elements).ok()?, devices, sheets_key))
}

#[cfg(test)]
pub(super) fn scoped(engine: &Engine, stack: &[String]) -> Option<Computed> {
    let mut elements = roots(false);
    for (index, class) in stack.iter().enumerate() {
        elements.push(element(class, Some(&format!("scope-{index}")), None, Some(index + 1)));
    }
    let tree = Tree::new(elements).ok()?;
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    engine.native.as_ref()?.styles(&tree, viewport(engine), variant(engine), &[], user)?.last().map(computed)
}

/// The style the window's sheets give the elements named by `path`, from `window` inward, under
/// `html > body > window` as painting has them ([`super::settings_of`]).
pub(super) fn settings_of(engine: &Engine, path: &[&str]) -> Option<Computed> {
    let mut elements = roots(true);
    for name in path.iter().filter(|name| **name != "window") {
        let parent = elements.len() - 1;
        elements.push(element(name, None, None, Some(parent)));
    }
    let tree = Tree::new(elements).ok()?;
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    engine.native.as_ref()?.styles(&tree, viewport(engine), variant(engine), &[], user)?.last().map(computed)
}

/// A `theme-swatch` element whose `color` attribute is `color`, as the theme in use styles it
/// over the user-agent sheet's rounded square.
pub(super) fn theme_swatch(engine: &Engine, color: &str) -> Option<Computed> {
    let mut elements = roots(false);
    elements.push(Element::new("theme-swatch", Some(1)).with_attribute("color", color));
    let tree = Tree::new(elements).ok()?;
    let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
    engine.native.as_ref()?.styles(&tree, viewport(engine), variant(engine), &[], user)?.last().map(computed)
}

/// Lays out the window's regions: `elements` are the children of `window`, which carries
/// `attributes`, each with its content size in `sizes` (the same order). Under the theme's
/// sheets when it has some and their layout works; otherwise, or with no theme at all, under the
/// user-agent sheet alone, which is built in and always lays the window out (#1370).
pub(super) fn window_layout(
    engine: Option<&Engine>,
    attributes: &[(&str, &str)],
    elements: Vec<Element>,
    sizes: &[Option<[Option<f32>; 2]>],
    size: [f32; 2],
) -> Option<Vec<(Option<Rect>, Computed)>> {
    host_layout(engine, attributes, true, elements, sizes, size)
}

/// Lays out host `elements` under `window` (which carries `attributes`), or under `body` as the
/// style tree has them when not `window`, each with its content size in `sizes`, in a box of
/// `size`: the window's regions, or a bar and its items (#1372).
/// Under the theme's sheets when it has some and their layout works; otherwise under the
/// user-agent sheet alone, which is built in and always parses.
pub(super) fn host_layout(
    engine: Option<&Engine>,
    attributes: &[(&str, &str)],
    window: bool,
    elements: Vec<Element>,
    sizes: &[Option<[Option<f32>; 2]>],
    size: [f32; 2],
) -> Option<Vec<(Option<Rect>, Computed)>> {
    let mut all = roots(window);
    // The attributes belong to the last root: `window`, or `body` for a bar.
    if let Some(last) = all.last_mut() {
        last.attributes = attributes.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    }
    let first = all.len();
    all.extend(elements);
    let mut measured = vec![None; first];
    // `body` is the box the window fills (`window { height: 100% }`).
    if window && let Some(body) = measured.get_mut(1) {
        *body = Some([Some(size[0].clamp(0.0, 16384.0)), Some(size[1].clamp(0.0, 16384.0))]);
    }
    measured.extend_from_slice(sizes);
    tree_layout(engine, all, first, &measured, size, true)
}

/// The style tree's elements from `html` down to `node`, as this frame's tree has them: the
/// ancestors a bar's items are laid out under, so a rule through the window or a view around the
/// bar (`clip-editor piano-roll-toolbar`) lays out as it paints (#1372).
pub(super) fn chain(engine: &Engine, node: usize) -> Option<Vec<Element>> {
    let mut nodes = vec![node];
    while let Some(parent) = nodes.last().and_then(|&at| engine.nodes.get(at)).and_then(|at| at.parent) {
        if nodes.len() > super::MAX_DEPTH * 4 {
            return None;
        }
        nodes.push(parent);
    }
    nodes.reverse();
    let mut elements = roots(false);
    for (index, &at) in nodes.iter().enumerate() {
        elements.push(element_of(engine, engine.nodes.get(at)?, index + 1));
    }
    Some(elements)
}

/// Lays out `all` (a tree from its root), each element with its content size in `sizes`, in a box
/// of `size`, and returns the rectangles and styles of the elements from `first` on. Under the
/// theme's sheets when it has some and their layout works; otherwise under the user-agent sheet
/// alone, which is built in and always parses. A parent's children are laid out by their `order`
/// when `by_order` (the window's regions), else in the tree's order (a bar's items).
pub(super) fn tree_layout(
    engine: Option<&Engine>,
    all: Vec<Element>,
    first: usize,
    sizes: &[Option<[Option<f32>; 2]>],
    size: [f32; 2],
    by_order: bool,
) -> Option<Vec<(Option<Rect>, Computed)>> {
    let tree = Tree::new(all).ok()?;
    let size = [size[0].clamp(0.0, 16384.0), size[1].clamp(0.0, 16384.0)];
    let lay = |styles: Vec<ComputedStyle>| -> Option<Vec<(Option<Rect>, Computed)>> {
        let rectangles = if by_order {
            suhina_style::layout::compute(&tree, &styles, size, sizes)
        } else {
            suhina_style::layout::compute_in_tree_order(&tree, &styles, size, sizes)
        }
        .ok()?;
        Some(
            rectangles
                .iter()
                .zip(&styles)
                .skip(first)
                .map(|(rect, style)| {
                    let rect = rect
                        .map(|r| Rect::from_min_size(egui::pos2(r.x, r.y), Vec2::new(r.width, r.height)))
                        .filter(|r| r.is_finite());
                    (rect, computed(style))
                })
                .collect(),
        )
    };
    let themed = engine.and_then(|engine| {
        let paint = engine.native.as_ref()?;
        let user = engine.user.as_ref().map(|(_, sheet)| sheet.as_ref());
        lay(paint.styles(&tree, viewport(engine), variant(engine), &[], user)?)
    });
    themed.or_else(|| {
        let agent = user_agent()?;
        let viewport =
            engine.map_or(Viewport { width: size[0], height: size[1], reduced_motion: false, light: false }, viewport);
        let applied = [AppliedSheet { sheet: agent, layer: Layer::UserAgent, root: None }];
        lay(cascade::compute(&tree, viewport, &applied).ok()?)
    })
}

pub(super) fn computed(style: &ComputedStyle) -> Computed {
    computed_from(Arc::new(style.clone()))
}

/// [`computed`], keeping `style` itself.
fn computed_from(resolved: Arc<ComputedStyle>) -> Computed {
    let style = resolved.as_ref();
    let color = |property| super::value_color(&style.get(property)).unwrap_or(Color32::TRANSPARENT);
    let font = match style.get(Property::FontSize) {
        Value::Length(Length::Px(value)) => value,
        _ => super::theme::TEXT,
    };
    let radius = match style.get(Property::Radius) {
        Value::Length(Length::Px(value)) => value,
        Value::Length(Length::Em(value)) => value * font,
        // A share of the size, which the painter learns only later: 50 % or more is round
        // (clamped to half the shorter side there), less is that share of 256 points.
        Value::Length(Length::Percent(value)) => value * 256.0,
        _ => 0.0,
    };
    let foreground = match style.get(Property::Color) {
        Value::Color(Color::Rgba(value)) => value,
        _ => [255; 4],
    };
    // currentColor in other colors resolves to the foreground.
    let ink = |property| match style.get(property) {
        Value::Color(Color::Current) => {
            let [r, g, b, a] = foreground;
            Color32::from_rgba_unmultiplied(r, g, b, a)
        }
        _ => color(property),
    };
    let resolved_shadows = |property| match style.get(property) {
        Value::Shadows(values) => values.iter().map(|shadow| shadow.resolve(font, foreground)).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let border_sides = BORDER_SIDES.map(|side| match style.get(side) {
        Value::Length(Length::Px(value)) if value.is_finite() => value.clamp(0.0, 16.0),
        _ => 0.0,
    });
    Computed {
        color: color(Property::Color),
        background: ink(Property::BackgroundColor),
        border: ink(Property::BorderColor),
        font_size: font.clamp(7.0, 96.0),
        radius: radius.clamp(0.0, 128.0),
        border_width: border_sides.into_iter().fold(0.0, f32::max),
        border_sides,
        text_align: match style.get(Property::TextAlign) {
            _ if !style.authored(Property::TextAlign) => None,
            Value::Keyword("left" | "start") => Some(-1),
            Value::Keyword("center") => Some(0),
            Value::Keyword("right" | "end") => Some(1),
            _ => None,
        },
        width: match style.get(Property::Width) {
            Value::Length(Length::Px(value)) if style.authored(Property::Width) => Some(value.clamp(0.0, 512.0)),
            _ => None,
        },
        height: match style.get(Property::Height) {
            Value::Length(Length::Px(value)) if style.authored(Property::Height) => Some(value.clamp(0.0, 512.0)),
            _ => None,
        },
        opacity: match style.get(Property::Opacity) {
            Value::Number(value) => value,
            _ => 1.0,
        },
        visible: style.get(Property::Visibility) == Value::Keyword("visible")
            && style.get(Property::Visible) != Value::Bool(false),
        accent: ink(Property::AccentColor),
        image: 1.0,
        authored: Authored {
            color: style.authored(Property::Color),
            background: style.authored(Property::BackgroundColor),
            border: style.authored(Property::BorderColor),
            font_size: style.authored(Property::FontSize),
            radius: style.authored(Property::Radius),
            accent: style.authored(Property::AccentColor),
            border_width: BORDER_SIDES.into_iter().any(|side| style.authored(side)),
            box_shadow: style.authored(Property::BoxShadow),
        },
        variables: style.shared_variables(),
        gradients: match style.get(Property::BackgroundImage) {
            Value::Gradients(values) => values
                .iter()
                .map(|gradient| super::paint::Gradient::from_native(gradient.resolved(font, foreground)))
                .collect::<Vec<_>>()
                .into(),
            _ => Vec::new().into(),
        },
        shadows: resolved_shadows(Property::BoxShadow)
            .iter()
            .map(shadows::Shadow::from_native)
            .collect::<Vec<_>>()
            .into(),
        text_shadows: resolved_shadows(Property::TextShadow)
            .iter()
            .map(text::Shadow::from_native)
            .collect::<Vec<_>>()
            .into(),
        transitions: match style.get(Property::Transition) {
            Value::Transitions(list) => list.into(),
            _ => Vec::new().into(),
        },
        animations: style.animations().to_vec().into(),
        resolved: Arc::clone(&resolved),
    }
}
