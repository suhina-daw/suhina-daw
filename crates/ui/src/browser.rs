// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The browser's state and what it lists (`docs/spec/browser.md`): the search, the category,
//! the place chosen in the sidebar, the open folders of the tree, the selection, and what is
//! known about files (length, tempo, key, waveform), read on a thread of its own so the window
//! never waits for the disk. `browser_view` draws it.

pub mod browser_view;
mod preset_strip;
pub(crate) mod preset_view;
pub mod sample_map;
mod sample_map_crowd;
pub mod sample_map_panel;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use suhina_device_api::Role;
use suhina_engine::AudioData;
use suhina_library::{FileKind, Group, Item, Listing};
use suhina_media::info::{Tempo, TempoSource};
use suhina_session::{Category, Found, Projects};

use crate::interaction::drop::{BrowserItem, ItemKind};

use crate::kit::waveform::{Peaks, peaks};

use egui::Pos2;

/// The fill the browser paints for itself, of `kind` (`panel` or `window`): the region's own
/// background where it gives one, else the `background-color` of `browser-fill[kind]`.
pub(crate) fn browser_fill(kind: &str) -> egui::Color32 {
    crate::kit::style_class::surface_or(crate::kit::element::BROWSER_FILL.attribute("kind", kind).look().background())
}

/// What the sidebar can show instead of the whole tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    Pinned,
    /// The recent items: of one group, or of every group (`None`, #711).
    Recent(Option<Group>),
    /// A tag's place, as one row of the sidebar's Tags section (#1196): every item that
    /// carries the tags, of any kind. Ctrl-click on a tag row adds one to the list, so a
    /// place of several shows the items that carry any of them.
    Tag(Vec<u32>),
    Folder(PathBuf),
}

impl Place {
    /// As `library.search` takes it. A tag's place is `tag:#<id>`; a place of several joins
    /// its ids with `+` (`tag:#1+#2`), the ids because no two names can join one param
    /// unambiguously ([#1254] review).
    pub fn param(&self) -> String {
        match self {
            Self::Pinned => "pinned".into(),
            Self::Recent(Some(group)) => format!("recent:{}", group.name()),
            Self::Recent(None) => "recent:all".into(),
            Self::Tag(tags) => format!("tag:{}", tags.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join("+")),
            Self::Folder(path) => path.display().to_string(),
        }
    }
}

impl Place {
    /// The category a recent group's place belongs to: choosing the place chooses it, so the
    /// category never hides everything the place lists. `None` for the places that hold any
    /// kind (the pins, a folder, the recent projects, a tag).
    pub fn category(&self) -> Option<Category> {
        match self {
            Self::Recent(Some(Group::Samples)) => Some(Category::Samples),
            Self::Recent(Some(Group::Midi)) => Some(Category::Midi),
            Self::Recent(Some(Group::Instruments)) => Some(Category::Instruments),
            Self::Recent(Some(Group::Effects)) => Some(Category::Effects),
            Self::Recent(Some(Group::Plugins)) => Some(Category::Plugins),
            Self::Recent(Some(Group::Presets)) => Some(Category::Presets),
            Self::Recent(Some(Group::Projects) | None) | Self::Pinned | Self::Tag(_) | Self::Folder(_) => None,
        }
    }

    /// Whether the place can hold samples, so the list can show as the sample map (#862):
    /// a folder, Pinned, Recent of every kind or of samples, and a tag's place ([#1254]):
    /// the tags that hold samples map with it.
    pub fn holds_samples(&self) -> bool {
        matches!(self, Self::Folder(_) | Self::Pinned | Self::Recent(None | Some(Group::Samples)) | Self::Tag(_))
    }
}

/// How the results area shows what was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResultsMode {
    /// The list or tree of rows.
    #[default]
    List,
    /// Another view, drawn by `browser_view::Context::other_results`: the sample map, chosen
    /// with its own button in the category row.
    Other,
}

/// One row of the results.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub item: BrowserItem,
    pub depth: usize,
    /// It opens (a folder, a heading, a preset bank).
    pub opens: bool,
    pub open: bool,
    /// What it is shown under in a flat list (the folder a search found it in).
    pub context: Option<String>,
    /// The columns the plug-ins' flat list shows, for a plug-in row there.
    pub columns: Option<PluginColumns>,
    /// Where it is in the tree, when that is not its key alone: what opens and closes it and
    /// tells it from another row of the same item. A library folder inside another library
    /// folder is listed twice, at the top and inside the other one, and each opens on its own
    /// (#869). `None` for a row listed once (a heading, a top-level folder, a search's row).
    pub node: Option<String>,
}

impl Row {
    /// What opens and closes this row ([`BrowserState::toggle`]) and identifies it on screen.
    pub fn node(&self) -> &str {
        self.node.as_deref().unwrap_or(&self.item.key)
    }
}

/// The node of `key` listed inside the folder whose node is `parent` (see [`Row::node`]).
fn child_node(parent: &str, key: &str) -> String {
    format!("{parent}\u{1}{key}")
}

/// The stock presets of the device `id`.
fn stock_of(id: &str) -> impl Iterator<Item = &'static suhina_device_registry::StockPreset> + use<'_> {
    suhina_device_registry::stock_presets().iter().filter(move |stock| stock.preset.device == id)
}

/// The library's own presets for every device (docs/decisions/0036-library-and-shipped-content.md
/// › 5): the shared walk ([`suhina_session::user_presets`]) mapped by device, so the tree's
/// rows read the same files in the same order the search does, and a change to the naming
/// cannot leave the two disagreeing ([ADR 0036] › 5, the review). Read when the tree's rows
/// are built; a preset saved from a device panel reaches the browser on its next build.
fn user_presets(library: Option<&Path>) -> HashMap<&'static str, Vec<(PathBuf, String)>> {
    let Some(library) = library else { return HashMap::new() };
    let mut out: HashMap<&'static str, Vec<(PathBuf, String)>> = HashMap::new();
    for (id, path, stem) in suhina_session::user_presets(library) {
        out.entry(id).or_default().push((path, stem));
    }
    out
}

/// Adds a row per stock preset of the device `id`, inside the node `parent`: a preset is listed under
/// its device and among the presets, and each row has a node of its own.
fn stock_rows_of(id: &str, parent: &str, depth: usize, rows: &mut Vec<Row>) {
    for stock in stock_of(id) {
        let item = BrowserItem {
            key: format!("stock:{}", stock.key),
            name: stock.preset.name.clone(),
            kind: ItemKind::Preset,
            plugin: false,
        };
        let node = child_node(parent, &item.key);
        rows.push(Row { item, depth, opens: false, open: false, context: None, columns: None, node: Some(node) });
    }
}

/// Adds a row per preset of the person's own for the device `id`, as [`stock_rows_of`] does for the
/// stock ones.
fn user_rows_of(
    id: &str,
    parent: &str,
    depth: usize,
    user: &HashMap<&str, Vec<(PathBuf, String)>>,
    rows: &mut Vec<Row>,
) {
    for (path, name) in user.get(id).into_iter().flatten() {
        let item =
            BrowserItem { key: path.display().to_string(), name: name.clone(), kind: ItemKind::Preset, plugin: false };
        let node = child_node(parent, &item.key);
        rows.push(Row { item, depth, opens: false, open: false, context: None, columns: None, node: Some(node) });
    }
}

/// The columns of one row of the Plug-ins category's list besides the name
/// ([the plug-in browsing spec](../../docs/spec/plugin-browsing.md) › Instruments and Effects).
/// The vendor, version and file are the plug-in manager's (Settings › Plug-ins).
#[derive(Debug, Clone, PartialEq)]
pub struct PluginColumns {
    /// `vst3`, `clap`, …
    pub format: &'static str,
}

/// What is known about a file, as it is read in the background.
#[derive(Debug, Clone, Default)]
pub struct FileInfo {
    pub seconds: Option<f64>,
    pub tempo: Option<Tempo>,
    pub key: Option<String>,
    /// The decoded sample and its waveform, once read whole (only for the selected file).
    pub data: Option<Arc<AudioData>>,
    pub peaks: Option<Arc<Peaks>>,
    /// A MIDI file's notes as (start, length, key) in beats, and its length in beats.
    pub notes: Option<Arc<Vec<(f64, f64, u8)>>>,
    pub beats: f64,
    /// A MIDI file's tracks: each one's name and where its last note ends, in beats; a drop
    /// makes one clip of each.
    pub midi_tracks: Vec<(Option<String>, f64)>,
    pub error: Option<String>,
}

enum Request {
    /// The header: length, rate, tempo and key from metadata or the name.
    Header(PathBuf),
    /// Everything: decoded, with its waveform and a detected tempo.
    Whole(PathBuf),
    /// A sample's tempo as a drop finds it (its metadata or name, else detected at any length):
    /// for a sample carried onto the Arrangement whose header has none.
    Tempo(PathBuf),
}

struct Answer {
    path: PathBuf,
    whole: bool,
    info: FileInfo,
}

/// Lets go of a file's decoded audio, keeping its waveform (without the samples it would keep
/// alive).
fn forget_audio(info: &mut FileInfo) {
    info.data = None;
    if let Some(peaks) = info.peaks.as_mut().filter(|p| p.has_samples()) {
        *peaks = Arc::new(peaks.without_samples());
    }
}

/// Files whose headers are kept; the oldest are forgotten first.
const MAX_INFO: usize = 4096;
/// Samples longer than this get no tempo detection in the browser.
const DETECT_SECONDS: f64 = 60.0;

/// Reads files on a thread of its own.
struct Reader {
    to: Option<Sender<Request>>,
    from: Option<Receiver<Answer>>,
}

impl Reader {
    fn start() -> Self {
        let (to, requests) = std::sync::mpsc::channel::<Request>();
        let (answers, from) = std::sync::mpsc::channel();
        let started = std::thread::Builder::new().name("suhina-browser-files".into()).spawn(move || {
            while let Ok(request) = requests.recv() {
                let (path, whole) = match request {
                    Request::Header(path) => (path, false),
                    Request::Whole(path) => (path, true),
                    Request::Tempo(path) => {
                        let tempo = drop_tempo(&path);
                        let info = FileInfo { tempo, ..FileInfo::default() };
                        if tempo.is_some() && answers.send(Answer { path, whole: false, info }).is_err() {
                            return;
                        }
                        continue;
                    }
                };
                let info = read_info(&path, whole);
                // The decoded audio goes back at once, so a preview starts without waiting for
                // the tempo; a short sample's tempo is detected after and sent on its own.
                let detect = info
                    .data
                    .clone()
                    .filter(|_| info.tempo.is_none() && info.seconds.is_some_and(|s| s <= DETECT_SECONDS));
                if answers.send(Answer { path: path.clone(), whole, info }).is_err() {
                    return;
                }
                if let Some(data) = detect {
                    let tempo =
                        suhina_media::tempo::detect(&data).map(|bpm| Tempo { bpm, source: TempoSource::Detected });
                    if tempo.is_some() {
                        let info = FileInfo { tempo, ..FileInfo::default() };
                        if answers.send(Answer { path, whole: false, info }).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        match started {
            Ok(_) => Self { to: Some(to), from: Some(from) },
            Err(_) => Self { to: None, from: None },
        }
    }
}

/// The tempo a drop gives the sample at `path`: its metadata or name, else detected, whatever its
/// length (`suhina_session::file_tempo`, as `clip.addFiles` finds it).
fn drop_tempo(path: &Path) -> Option<Tempo> {
    suhina_media::decode_file(path).ok().and_then(|data| suhina_session::file_tempo(path, &data))
}

fn read_info(path: &Path, whole: bool) -> FileInfo {
    let mut info = FileInfo::default();
    match suhina_media::info::kind_of(path) {
        Some(FileKind::Sample | FileKind::Stems) => {
            match suhina_media::info::sample_info(path) {
                Ok(header) => {
                    info.seconds = header.duration_seconds;
                    info.tempo = header.tempo;
                    info.key = header.key;
                }
                Err(e) => info.error = Some(e.into()),
            }
            if whole {
                match suhina_media::decode_file(path) {
                    Ok(data) => {
                        let seconds = data.frames() as f64 / f64::from(data.sample_rate.max(1));
                        info.seconds = Some(seconds);
                        let data = Arc::new(data);
                        info.peaks = Some(Arc::new(peaks(&data)));
                        info.data = Some(data);
                        info.error = None;
                    }
                    Err(e) => info.error = Some(e.into()),
                }
            }
        }
        Some(FileKind::Midi) => match suhina_media::midi::read_file(path) {
            Ok(midi) => {
                let notes: Vec<(f64, f64, u8)> =
                    midi.tracks.iter().flat_map(|t| t.notes.iter().map(|n| (n.time, n.duration, n.key))).collect();
                info.beats = midi.tracks.iter().map(|t| t.end()).fold(0.0, f64::max);
                info.midi_tracks = midi.tracks.iter().map(|t| (t.name.clone(), t.end())).collect();
                let bpm = midi.tempo_bpm.unwrap_or(120.0);
                info.seconds = Some(info.beats * 60.0 / bpm);
                info.tempo = midi.tempo_bpm.map(|bpm| Tempo { bpm, source: TempoSource::Metadata });
                info.notes = Some(Arc::new(notes));
            }
            Err(e) => info.error = Some(e.into()),
        },
        _ => {}
    }
    info
}

/// The rows of a search's or a place's items.
fn flat_rows(found: Vec<Found>) -> Vec<Row> {
    found
        .into_iter()
        .map(|f| {
            let context = f.folder.as_ref().and_then(|folder| {
                let path = match &f.item {
                    Item::File(p) => p.parent().map(Path::to_path_buf),
                    _ => None,
                }?;
                let below = path.strip_prefix(folder.parent().unwrap_or(folder)).ok()?;
                // A library's own folder (a tagged one) sits in no folder of the library.
                Some(below.display().to_string()).filter(|below| !below.is_empty())
            });
            let context = context.or_else(|| f.detail.clone());
            let item = BrowserItem { key: f.item.key(), name: f.name.clone(), kind: item_kind(&f), plugin: f.plugin };
            Row { item, depth: 0, opens: false, open: false, context, columns: None, node: None }
        })
        .collect()
}

/// A search looking through more files than this runs on a thread of its own, so typing never
/// waits for it; a smaller one takes less than a frame and answers at once.
pub(crate) const SEARCH_ON_THE_WINDOW_THREAD: usize = 4096;

/// A search running on its thread: its answer comes through `answer`, and `cancel` ends it when
/// the search field has changed since.
struct SearchJob {
    cancel: Arc<AtomicBool>,
    answer: Receiver<Vec<Found>>,
}

/// The browser panel's state. One for the window: it is the same whichever project shows.
pub struct BrowserState {
    pub mode: ResultsMode,
    pub search: String,
    pub category: Category,
    pub place: Option<Place>,
    /// The library's root (`Documents/Suhina`), where the user's own presets save into
    /// `Presets/<device id>/` (docs/decisions/0036-library-and-shipped-content.md › 5) and the
    /// browser lists them beside the stock ones.
    library: Option<PathBuf>,
    /// The collections among the presets, and an export's faults ([`preset_view`]).
    pub(crate) presets: preset_view::PresetRows,
    /// The key of a row to select and scroll to once it is listed.
    pub(crate) reveal: Option<String>,
    /// Open nodes: folders by path, headings and vendors by name.
    pub open: HashSet<String>,
    pub selected: Vec<BrowserItem>,
    /// The node of the row last clicked, for Shift+click. A node, not an index: opening a folder
    /// rebuilds the rows and keeps the folder's place as the anchor, and a nested copy of the
    /// same item keeps its own place (`Row::node`).
    pub anchor: Option<String>,
    /// Only items carrying any of these tags' ids ([#1254]: items and filters carry ids).
    pub tag_filter: Vec<u32>,
    /// The tag whose Remove is armed in the tag's right-click menus: the second click removes
    /// it.
    pub(crate) tag_remove_confirm: Option<String>,
    /// The user preset whose Delete is armed in its row's right-click menu: the second click
    /// moves it to the Trash, and leaving the menu cancels.
    pub(crate) preset_delete_confirm: Option<String>,
    /// The preset whose texts are open for editing in the strip at the bottom.
    preset_edit: Option<preset_strip::Edit>,
    /// Presets whose fields closed on a text that was refused.
    preset_refused: Vec<preset_strip::Edit>,
    /// The row menu open in the last results frame, so a menu opened afresh starts unarmed
    /// even if its row was not drawn when the previous one closed.
    pub(crate) open_row_menu: Option<egui::Id>,
    /// How many items carry each tag, counted when the library's tags last changed (the
    /// sidebar's rows share the cache).
    pub(crate) tag_counts: Arc<HashMap<u32, usize>>,
    /// The library's tag revision `tag_counts` was counted at, `None` before the first count
    /// or after a relist.
    pub(crate) tag_counts_revision: Option<u64>,
    /// The Plug-ins category's list sorts by this column (0 name, 1 format), `true`
    /// descending. The window's own, not kept between runs.
    pub plugin_sort: (u8, bool),
    /// Put the cursor in the search field on the next frame.
    pub focus_search: bool,
    /// And select what it says, so typing replaces it (Ctrl+F).
    pub select_search: bool,
    /// The search field had the keyboard last frame.
    pub search_focused: bool,
    /// A row of the list was pressed last, not anything outside the browser: the arrow keys move
    /// through the list.
    pub list_focused: bool,
    /// Escape in the search field asked for the preview to stop.
    pub stop_preview: bool,
    /// The sidebar's field for a folder to add, while it shows.
    pub new_folder: Option<String>,
    /// What the folder being added is kept for, chosen under the field; the system's dialog
    /// adds its folder for the same.
    pub new_folder_content: suhina_library::FolderContent,
    /// The tag row under the pointer while items are dragged, which a drop tags (#1196); set
    /// as the sidebar's rows are drawn.
    pub drop_tag: Option<String>,
    /// The tag a tag row's press carries, from the drag that took it to an item row to be
    /// dropped there: the same tagging the other way round (#1196). `None` while nothing
    /// carries it.
    pub drag_tag: Option<String>,
    /// The id of the tag `drag_tag` carries ([#1254]: moves and lays-outs go by id).
    pub drag_tag_id: Option<u32>,
    /// The row a carried tag or tag folder is over: the id of the tag or folder of the
    /// sidebar's row under the pointer, set as the rows are drawn ([#1254]). Where a drop
    /// moves the carried entry to.
    pub drop_tag_row: Option<u32>,
    /// The tags picked for one carry (Shift-click; a plain click or a place's build clears
    /// the set, [#1254] review): a drag of any of them lands them all in the folder of the
    /// drop, in the pick's order.
    pub tag_selection: Vec<u32>,
    /// What a carried tag's drop does, worded by the sidebar's rows as they draw: the pill
    /// by the pointer and the status bar say it while the drag lasts ([#1254] review).
    pub drop_pill: Option<String>,
    /// The tag folder a carried tag goes **before**, when the pointer holds its top half:
    /// a folder takes a drop into itself by the row's lower half, and the top half orders
    /// it among its siblings as the spec's *before another row* says ([#1254] review).
    /// `None` while no such pointing is on.
    pub drop_folder_before: Option<u32>,
    /// The section title a drag carries ([#1254] review: a section moves by dragging it
    /// among the others; Folders is never carried).
    pub drag_section: Option<suhina_library::SectionKind>,
    /// Where a drag from the map's own window is, in this window: that drag's own position,
    /// given before the views draw ([#1254] review). The main window's pointer stays unset
    /// or stale while the map window has it, so the hits test the drags with this instead.
    /// `None` when no such drag is on.
    pub drag_pointer: Option<Pos2>,
    /// The results row a tag is carried over, which a drop tags; set as the rows are drawn.
    pub drop_item: Option<BrowserItem>,
    /// The section a carried section title is over, for reordering the sidebar's sections
    /// ([#1254] › Sidebar sections). The Folders section cannot move and is never carried.
    pub drop_section: Option<suhina_library::SectionKind>,
    /// The sidebar's scroll when its entries are more than its room: rows above its top have
    /// gone past, as the results list scrolls.
    pub sidebar_scroll: f32,
    /// A tag or tag folder just added from a menu, whose row the sidebar scrolls into view
    /// once it has laid the row out ([#1254] review: a tag added below many others stayed
    /// under the bottom edge). Gone once shown, or when the Tags section draws without it.
    pub reveal_tag_row: Option<u32>,
    /// Counts the libraries the browser has shown: the tag menus' state (open menus, typed
    /// names, pickers) keys on it with the tag's id, so a replaced library's tag that has an
    /// old one's id finds none of the old one's state ([#1254] review: an open rename draft
    /// renamed the replacement's tag).
    pub tag_epoch: u64,
    /// How far the sidebar's scroll moves at the end of this frame to show
    /// [`BrowserState::reveal_tag_row`]; added after the frame's room is measured.
    pub(crate) sidebar_reveal_by: Option<f32>,
    /// Items being dragged into the project.
    pub drag: Option<Vec<BrowserItem>>,
    /// The folder row under the pointer while samples are dragged, which a drop moves or
    /// copies them into (#943); set as the rows are drawn.
    pub drop_folder: Option<PathBuf>,
    /// The file previewing, by key.
    pub previewing: Option<String>,
    /// A sample waiting to be read whole before it previews.
    pending_preview: Option<(PathBuf, f64)>,
    /// The preview voice has been seen playing since `previewing` was set: until then a voice
    /// that is not playing yet has not started, not ended (#836).
    preview_heard: bool,
    /// How many previews the voice had started at the last look.
    preview_seen: u64,
    /// The row a button press selected, so its release does not select it again.
    pub(crate) handled_press: Option<String>,
    /// Why the sample waiting to preview could not be read, to show once.
    preview_error: Option<String>,
    pub scroll: f32,
    rows: Vec<Row>,
    rows_key: Option<String>,
    /// The query and filters `rows` were built for: when these change, a rebuilt list forgets
    /// the Shift anchor; opening a folder keeps it.
    rows_scope: Option<String>,
    /// The search whose rows are still to come; the rows before it stay until they do.
    search_job: Option<SearchJob>,
    /// How many files a search looks through on the window's thread.
    search_inline_files: usize,
    listings: HashMap<PathBuf, Arc<Vec<Listing>>>,
    voices: HashMap<PathBuf, Arc<Vec<(usize, String)>>>,
    info: HashMap<PathBuf, FileInfo>,
    asked: HashSet<(PathBuf, bool)>,
    /// The samples whose tempo a carry asked to be detected ([`BrowserState::detect_tempo`]).
    tempo_asked: HashSet<PathBuf>,
    reader: Option<Reader>,
    /// Bumped when the tree must be listed again (a folder opened, refreshed).
    generation: u64,
    /// The results and a selection changed this frame.
    pub selection_changed: bool,
}

impl Default for BrowserState {
    fn default() -> Self {
        Self {
            mode: ResultsMode::List,
            search: String::new(),
            category: Category::All,
            place: None,
            library: None,
            presets: Default::default(),
            reveal: None,
            open: HashSet::new(),
            selected: Vec::new(),
            anchor: None,
            tag_filter: Vec::new(),
            tag_remove_confirm: None,
            preset_delete_confirm: None,
            preset_edit: None,
            preset_refused: Vec::new(),
            open_row_menu: None,
            tag_counts: Arc::new(HashMap::new()),
            tag_counts_revision: None,
            plugin_sort: (0, false),
            focus_search: false,
            select_search: false,
            search_focused: false,
            list_focused: false,
            stop_preview: false,
            new_folder: None,
            new_folder_content: suhina_library::FolderContent::All,
            drop_tag: None,
            drag_tag: None,
            drag_tag_id: None,
            drop_tag_row: None,
            tag_selection: Vec::new(),
            drop_pill: None,
            drop_folder_before: None,
            drag_section: None,
            drop_section: None,
            drag_pointer: None,
            drop_item: None,
            sidebar_scroll: 0.0,
            reveal_tag_row: None,
            tag_epoch: 0,
            sidebar_reveal_by: None,
            drag: None,
            drop_folder: None,
            previewing: None,
            pending_preview: None,
            preview_heard: false,
            preview_seen: 0,
            preview_error: None,
            handled_press: None,
            scroll: 0.0,
            rows: Vec::new(),
            rows_key: None,
            rows_scope: None,
            search_job: None,
            search_inline_files: SEARCH_ON_THE_WINDOW_THREAD,
            listings: HashMap::new(),
            voices: HashMap::new(),
            info: HashMap::new(),
            asked: HashSet::new(),
            tempo_asked: HashSet::new(),
            reader: None,
            generation: 0,
            selection_changed: false,
        }
    }
}

fn item_kind(found: &Found) -> ItemKind {
    match found.kind {
        "sample" | "stems" => ItemKind::Sample,
        "midi" => ItemKind::Midi,
        "preset" | "plugin_preset" => ItemKind::Preset,
        "project" => ItemKind::Project,
        "instrument" => ItemKind::Instrument,
        "effect" => ItemKind::Effect,
        "audio_effect" => ItemKind::AudioEffect,
        "midi_effect" => ItemKind::MidiEffect,
        "folder" => ItemKind::Folder,
        _ => ItemKind::Heading,
    }
}

fn file_kind_item(kind: FileKind) -> ItemKind {
    match kind {
        FileKind::Sample | FileKind::Stems => ItemKind::Sample,
        FileKind::Midi => ItemKind::Midi,
        FileKind::Preset | FileKind::PluginPreset => ItemKind::Preset,
        FileKind::Project => ItemKind::Project,
        FileKind::Effect => ItemKind::AudioEffect,
    }
}

fn heading(key: &str, name: &str) -> BrowserItem {
    BrowserItem { key: key.into(), name: name.into(), kind: ItemKind::Heading, plugin: false }
}

impl BrowserState {
    /// The rows as last built.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Forgets what was listed, so folders are read again (after a refresh or a change): the
    /// tags' counts too, whose cache keys only on a revision that a replaced library may
    /// carry again (or a moved file's records, [#1196]).
    pub fn relist(&mut self) {
        self.listings.clear();
        self.voices.clear();
        self.tag_counts_revision = None;
        self.generation = self.generation.wrapping_add(1);
        self.rows_key = None;
    }

    /// Where the library's own presets save ([`crate::app::App::set_library_base`]); the
    /// browser's tree reads them when it builds rows.
    pub fn set_library(&mut self, base: Option<PathBuf>) {
        self.library = base;
        self.preset_delete_confirm = None;
        self.open_row_menu = None;
        self.rows_key = None;
    }

    /// The user preset `item` is, when it is one the library's Presets folder carries and the
    /// browser may therefore delete (`device.deletePreset`); stock presets, banks and files in
    /// other folders are none.
    pub(crate) fn user_preset(&self, item: &BrowserItem) -> Option<suhina_session::UserPreset> {
        if item.kind != ItemKind::Preset {
            return None;
        }
        let Item::File(path) = item.item()? else { return None };
        suhina_session::user_preset(self.library.as_deref()?, &path).ok()
    }

    /// The preset file `key` was deleted: what the strip kept for it goes too.
    pub(crate) fn preset_deleted(&mut self, key: &str) {
        preset_strip::forget(self, key);
    }

    /// The rows build again after a user's own preset saved into the library.
    pub fn refresh(&mut self) {
        self.rows_key = None;
    }

    /// What the library no longer holds the browser lets go ([#1254] review): a place, a
    /// filter or a pick that names a tag the library dropped reads back as nothing of its
    /// own — a place that fails its search, a footer filter without its control, a carry
    /// that tries a deleted id first. The rows and their caches are read again after.
    pub fn reconcile(&mut self, projects: &mut Projects) {
        let forest = projects.file_library_mut().tags();
        // The filter and the place are tags' alone; the pick and the carry hold the
        // sidebar's rows, folders among them ([#1254] review: a folder that still is kept
        // its pick and its carry).
        let live_tags: HashSet<u32> = suhina_library::store::tag_ids(&forest).into_iter().collect();
        let live_rows: HashSet<u32> =
            live_tags.iter().copied().chain(suhina_library::store::folders_iter(&forest).map(|f| f.id)).collect();
        self.tag_filter.retain(|id| live_tags.contains(id));
        self.tag_selection.retain(|id| live_rows.contains(id));
        if let Some(Place::Tag(tags)) = &mut self.place {
            tags.retain(|id| live_tags.contains(id));
            if tags.is_empty() {
                self.place = None;
            }
        }
        // A carried tag or folder the library dropped mid-carry: the carry ends, for its
        // id is none it can land for.
        if self.drag_tag_id.is_some_and(|id| !live_rows.contains(&id)) {
            self.end_tag_carry();
        }
        // A section drag mid-flight would land the old library's order on the
        // replacement's titles: it ends with the library it belonged to ([#1254]
        // review).
        self.drag_section = None;
        self.drop_section = None;
        // A carried tag or folder renamed meanwhile carries its new name: the pill and the
        // status say what will land ([#1254] review).
        if let Some(id) = self.drag_tag_id {
            let name = suhina_library::store::tag_by_id(&forest, id)
                .map(|tag| tag.name.clone())
                .or_else(|| suhina_library::store::folder_by_id(&forest, id).map(|folder| folder.name.clone()));
            if name.is_some() {
                self.drag_tag = name;
            }
        }
        self.relist();
    }

    /// The library went under a replacement: its tag ids are another library's, and the
    /// same number can name another tag there, so nothing kept by id stays — the place of
    /// tags, the filter, the pick, a carry, an asked-first removal, a row to show, and the tag
    /// menus' state, by a new epoch ([#1254] review: a kept id selected the replacement's tag
    /// of that number, and an open menu's draft renamed it).
    pub fn forget_tags(&mut self) {
        self.tag_filter.clear();
        self.tag_selection.clear();
        if matches!(self.place, Some(Place::Tag(_))) {
            self.place = None;
        }
        self.end_tag_carry();
        // A section drag mid-flight lands the old library's order on the replacement's
        // titles: it ends with the library it belonged to ([#1254] review).
        self.drag_section = None;
        self.drop_section = None;
        self.tag_remove_confirm = None;
        self.preset_delete_confirm = None;
        self.open_row_menu = None;
        self.reveal_tag_row = None;
        self.tag_epoch = self.tag_epoch.wrapping_add(1);
        self.relist();
    }

    /// Ends a carried tag's or folder's drag, landing nothing.
    fn end_tag_carry(&mut self) {
        self.drag_tag = None;
        self.drag_tag_id = None;
        self.drop_tag_row = None;
        self.drop_folder_before = None;
        self.drop_pill = None;
    }

    /// Opens or closes a node of the tree.
    pub fn toggle(&mut self, node: &str) {
        if !self.open.remove(node) {
            self.open.insert(node.to_string());
        }
        self.rows_key = None;
    }

    /// Selects `items`, replacing the selection (for a view that is not the results list, such
    /// as another way of showing the files).
    pub fn select(&mut self, items: Vec<BrowserItem>) {
        self.selected = items;
        self.selection_changed = true;
    }

    /// How many items carry each tag, by id: counted once, when the library's tags changed
    /// since the last count. The rows read it every frame, so a frame gets the cache itself
    /// behind an `Arc`, not a copy of the whole map ([#1250] review). The sidebar's Tags rows
    /// and the row menus share the cache.
    pub fn tag_counts(&mut self, library: &mut suhina_library::Library) -> Arc<HashMap<u32, usize>> {
        let revision = library.tag_revision();
        if self.tag_counts_revision != Some(revision) {
            let mut counts = HashMap::new();
            for (_, ids) in library.tagged() {
                for id in ids {
                    counts.entry(id).and_modify(|c| *c += 1).or_insert(1);
                }
            }
            self.tag_counts = Arc::new(counts);
            self.tag_counts_revision = Some(revision);
        }
        Arc::clone(&self.tag_counts)
    }

    /// The selected items.
    pub fn selected(&self) -> &[BrowserItem] {
        &self.selected
    }

    /// Starts dragging `items` into the project, as dragging rows of the results does.
    pub fn start_drag(&mut self, items: Vec<BrowserItem>) {
        if !items.is_empty() {
            self.drag = Some(items);
        }
    }

    /// Builds the rows when what they come from changed.
    pub fn refresh_rows(&mut self, projects: &mut Projects) -> Result<(), String> {
        let revision = projects.file_library_mut().revision();
        // The tags filter or place the rows through, so a tag change (even one made
        // elsewhere, as the sample map's, [#1196]) rebuilds them with the revision.
        let tag_revision = projects.file_library_mut().tag_revision();
        let plugins_view = projects.file_library_mut().plugins_view();
        let scope = format!(
            "{}\u{1}{:?}\u{1}{:?}\u{1}{:?}\u{1}{}\u{1}{:?}",
            self.search,
            self.category,
            self.place,
            self.tag_filter,
            plugins_view.name(),
            self.plugin_sort
        );
        // A preset does not leave the list while its texts are being edited: closing them reads
        // the list again.
        if self.preset_edit.is_none() {
            self.presets.listed_at = projects.preset_revision();
        }
        let presets = self.presets.listed_at;
        let key = format!("{scope}\u{1}{revision}\u{1}{tag_revision}\u{1}{}\u{1}{presets}", self.generation);
        if self.rows_key.as_deref() == Some(key.as_str()) {
            self.take_search_answer(false);
            return Ok(());
        }
        // A search, category, place, tag filter or view change is a rebuilt list: it starts a
        // new Shift range, even when the old anchor's row is still among its rows. Opening a
        // folder changes nothing here, so its anchor stays.
        if self.rows_scope.as_deref() != Some(scope.as_str()) {
            self.rows_scope = Some(scope);
            self.anchor = None;
        }
        self.rows_key = Some(key);
        if let Some(stale) = self.search_job.take() {
            stale.cancel.store(true, Ordering::Relaxed);
        }
        // A tag's place is a list of the items carrying its tags: it goes as
        // `library.search` takes the place (`tag:#<id>`, joined for a place of several,
        // [#1254]), so the footer's dots filter that place's list, each separately ([#1254]
        // review: an item must carry a tag of the place AND one the footer asks, not one
        // of either).
        let place = self.place.as_ref().map(Place::param);
        let flat = !self.search.trim().is_empty()
            || !self.tag_filter.is_empty()
            || matches!(self.place, Some(Place::Pinned | Place::Recent(_) | Place::Tag(_)));
        let rows = if flat {
            let search = suhina_session::prepare_search(
                projects,
                &self.search,
                self.category,
                place.as_deref(),
                &self.tag_filter,
                0,
            )
            .map_err(String::from)?;
            if search.files() > self.search_inline_files {
                let started = self.start_search(search);
                if started.is_err() {
                    // The next frame tries again.
                    self.rows_key = None;
                }
                return started;
            }
            flat_rows(search.run(&AtomicBool::new(false)))
        } else {
            self.tree_rows(projects)
        };
        self.set_rows(rows);
        Ok(())
    }

    /// Whether a search is still looking, so the window looks again for its answer.
    pub fn searching(&self) -> bool {
        self.search_job.is_some()
    }

    /// Looks through a large library on a thread of its own; the rows come when it answers.
    fn start_search(&mut self, search: suhina_session::PreparedSearch) -> Result<(), String> {
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, answer) = std::sync::mpsc::channel();
        let looking = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("browser search".into())
            .spawn(move || {
                let found = search.run(&looking);
                if !looking.load(Ordering::Relaxed) {
                    let _ = send.send(found);
                }
            })
            .map_err(|e| format!("could not start the search: {e}"))?;
        self.search_job = Some(SearchJob { cancel, answer });
        Ok(())
    }

    /// Shows what the running search found once it has answered; with `wait`, waits for that.
    fn take_search_answer(&mut self, wait: bool) {
        let Some(job) = &self.search_job else { return };
        let found = if wait { job.answer.recv().ok() } else { job.answer.try_recv().ok() };
        if let Some(found) = found {
            self.search_job = None;
            self.set_rows(flat_rows(found));
        }
    }

    fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        // What is no longer listed is no longer selected.
        let listed: HashSet<&str> = self.rows.iter().map(|r| r.item.key.as_str()).collect();
        // A rebuilt list may still hold the anchor's row (opening a folder keeps it); one that
        // does not must not stretch a Shift-click into an unrelated row. Match the row's node,
        // so one copy of an item listed twice never stands in for the other.
        if self.anchor.as_deref().is_some_and(|node| !self.rows.iter().any(|row| row.node() == node)) {
            self.anchor = None;
        }
        let before = self.selected.len();
        self.selected.retain(|s| listed.contains(s.key.as_str()));
        if before != self.selected.len() {
            self.selection_changed = true;
        }
    }

    fn tree_rows(&mut self, projects: &mut Projects) -> Vec<Row> {
        let mut rows = Vec::new();
        let category = self.category;
        match self.place.clone() {
            Some(Place::Folder(folder)) => {
                let node = folder.display().to_string();
                self.folder_rows(projects, &folder, &node, 0, &mut rows);
            }
            _ => {
                let user = user_presets(self.library.as_deref());
                let devices = matches!(category, Category::All | Category::Instruments | Category::Effects);
                if devices && category != Category::Effects {
                    self.device_rows("group:instruments", "Instruments", Role::Instrument, &user, &mut rows);
                }
                if devices && category != Category::Instruments {
                    self.device_rows("group:effects", "Effects", Role::Effect, &user, &mut rows);
                    self.device_rows("group:midi-effects", "MIDI Effects", Role::MidiEffect, &user, &mut rows);
                }
                if category == Category::Presets {
                    self.collection_rows(projects, &mut rows);
                }
                if matches!(category, Category::All | Category::Presets) {
                    self.preset_rows(
                        "group:my-presets",
                        "My presets",
                        &|id| user.get(id).is_some_and(|presets| !presets.is_empty()),
                        &|id, node, rows| user_rows_of(id, node, 2, &user, rows),
                        &mut rows,
                    );
                    self.imported_rows(&mut rows);
                    self.preset_rows(
                        "group:stock-presets",
                        "Stock presets",
                        &|id| stock_of(id).next().is_some(),
                        &|id, node, rows| stock_rows_of(id, node, 2, rows),
                        &mut rows,
                    );
                }
                // The Plug-ins category lists the instruments or the effects as one list; the
                // other categories keep the plug-ins in the tree under their vendors.
                if category == Category::Plugins {
                    self.plugin_rows_listed(projects, &mut rows);
                } else if matches!(category, Category::All | Category::Instruments | Category::Effects) {
                    self.plugin_rows_grouped(projects, &mut rows);
                }
                if !category.file_kinds().is_empty() {
                    let folders: Vec<PathBuf> =
                        projects.file_library_mut().folders().into_iter().map(|f| f.path).collect();
                    for folder in folders {
                        let name = folder
                            .file_name()
                            .map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
                        let key = folder.display().to_string();
                        let open = self.open.contains(&key);
                        let item = BrowserItem { key: key.clone(), name, kind: ItemKind::Folder, plugin: false };
                        rows.push(Row { item, depth: 0, opens: true, open, context: None, columns: None, node: None });
                        if open {
                            self.folder_rows(projects, &folder, &key, 1, &mut rows);
                        }
                    }
                }
            }
        }
        rows
    }

    /// Adds the heading `name` for the built-in devices of `role` and, when it is open, a row per
    /// device under it.
    fn device_rows(
        &self,
        node: &str,
        name: &str,
        role: Role,
        user: &HashMap<&str, Vec<(PathBuf, String)>>,
        rows: &mut Vec<Row>,
    ) {
        let open = self.open.contains(node);
        rows.push(Row {
            item: heading(node, name),
            depth: 0,
            opens: true,
            open,
            context: None,
            columns: None,
            node: None,
        });
        if !open {
            return;
        }
        let kind = match role {
            Role::Instrument => ItemKind::Instrument,
            Role::Effect => ItemKind::Effect,
            Role::MidiEffect => ItemKind::MidiEffect,
        };
        // A drum kit is a device group with a pad grid, not a registry entry: its row runs
        // `device.addDrumKit` on the track it lands on.
        if role == Role::Instrument {
            let item = BrowserItem {
                key: "device:drum-kit".into(),
                name: "Drum Kit".into(),
                kind: ItemKind::Instrument,
                plugin: false,
            };
            let has_presets = user.get("drum-kit").is_some_and(|presets| !presets.is_empty());
            let open = has_presets && self.open.contains(&item.key);
            let parent = item.key.clone();
            rows.push(Row { item, depth: 1, opens: has_presets, open, context: None, columns: None, node: None });
            if open {
                user_rows_of("drum-kit", &parent, 2, user, rows);
            }
        }
        for info in suhina_device_registry::DEVICES.iter().filter(|info| info.role == role) {
            let item =
                BrowserItem { key: format!("device:{}", info.id), name: info.name.to_string(), kind, plugin: false };
            // A device opens on its presets; the row itself stays the device at its defaults.
            let has_presets = stock_of(&info.id).next().is_some() || user.get(&*info.id).is_some_and(|v| !v.is_empty());
            let open = has_presets && self.open.contains(&item.key);
            let parent = item.key.clone();
            rows.push(Row { item, depth: 1, opens: has_presets, open, context: None, columns: None, node: None });
            if open {
                stock_rows_of(&info.id, &parent, 2, rows);
                user_rows_of(&info.id, &parent, 2, user, rows);
            }
        }
    }

    /// Adds the heading `name` for one kind of presets (the person's own, or the ones that ship with
    /// Suhina) and, when it is open, a heading per device that `has` any and, under an open one, the
    /// rows `list` adds. With no presets there is no heading.
    fn preset_rows(
        &self,
        node: &str,
        name: &str,
        has: &dyn Fn(&str) -> bool,
        list: &dyn Fn(&str, &str, &mut Vec<Row>),
        rows: &mut Vec<Row>,
    ) {
        // A drum kit is a device group, not a registry entry, and has presets all the same.
        let devices: Vec<(&str, &str)> = std::iter::once(("drum-kit", "Drum Kit"))
            .chain(suhina_device_registry::DEVICES.iter().map(|info| (&*info.id, &*info.name)))
            .filter(|(id, _)| has(id))
            .collect();
        if devices.is_empty() {
            return;
        }
        let headed = |node: &str, name: &str, depth: usize, open: bool| Row {
            item: heading(node, name),
            depth,
            opens: true,
            open,
            context: None,
            columns: None,
            node: None,
        };
        let open = self.open.contains(node);
        rows.push(headed(node, name, 0, open));
        if !open {
            return;
        }
        for (id, name) in devices {
            let node = child_node(node, id);
            let open = self.open.contains(&node);
            rows.push(headed(&node, name, 1, open));
            if open {
                list(id, &node, rows);
            }
        }
    }

    /// The plug-ins the category asks for (in the Plug-ins category, the instruments or the
    /// effects its switch chose), with their type. Plug-ins switched off are not among them.
    fn listed_plugins(&self, projects: &mut Projects) -> Vec<(BrowserItem, String, PluginColumns)> {
        let view = projects.file_library_mut().plugins_view();
        let env = projects.plugin_env();
        let wanted = |instrument: bool| match self.category {
            Category::Instruments => instrument,
            Category::Effects => !instrument,
            Category::Plugins => instrument == (view == suhina_library::store::PluginsView::Instruments),
            _ => true,
        };
        env.catalog
            .listed_plugins()
            .filter_map(|(plugin, name)| {
                let instrument = plugin.is_instrument();
                if !wanted(instrument) {
                    return None;
                }
                let kind = if instrument { ItemKind::Instrument } else { ItemKind::Effect };
                let item = BrowserItem { key: format!("plugin:{}", plugin.spec()), name, kind, plugin: true };
                Some((item, plugin.vendor.clone(), PluginColumns { format: plugin.format() }))
            })
            .collect()
    }

    fn plugin_row(item: BrowserItem, depth: usize, columns: Option<PluginColumns>) -> Row {
        Row { item, depth, opens: false, open: false, context: None, columns, node: None }
    }

    fn plugin_rows_grouped(&self, projects: &mut Projects, rows: &mut Vec<Row>) {
        let mut vendors: Vec<(String, Vec<BrowserItem>)> = Vec::new();
        for (item, vendor, _) in self.listed_plugins(projects) {
            let vendor =
                if vendor.trim().is_empty() { "Unknown vendor".to_string() } else { vendor.trim().to_string() };
            match vendors.iter_mut().find(|(v, _)| *v == vendor) {
                Some((_, list)) => list.push(item),
                None => vendors.push((vendor, vec![item])),
            }
        }
        vendors.sort_by(|a, b| {
            (a.0 == "Unknown vendor").cmp(&(b.0 == "Unknown vendor")).then(suhina_library::natural_cmp(&a.0, &b.0))
        });
        let node = "group:plugins";
        let open = self.open.contains(node);
        rows.push(Row {
            item: heading(node, "Plug-ins"),
            depth: 0,
            opens: true,
            open,
            context: None,
            columns: None,
            node: None,
        });
        if !open {
            return;
        }
        for (vendor, mut list) in vendors {
            let key = format!("vendor:{vendor}");
            let vendor_open = self.open.contains(&key);
            rows.push(Row {
                item: heading(&key, &vendor),
                depth: 1,
                opens: true,
                open: vendor_open,
                context: None,
                columns: None,
                node: None,
            });
            if vendor_open {
                list.sort_by(|a, b| suhina_library::plugin_name_cmp(&a.name, &b.name));
                for item in list {
                    rows.push(Self::plugin_row(item, 2, None));
                }
            }
        }
    }

    /// The Plug-ins category's list: one row per plug-in, no headings, sorted by the chosen
    /// column (name in natural order, or format), the name breaking ties.
    fn plugin_rows_listed(&self, projects: &mut Projects, rows: &mut Vec<Row>) {
        let mut list: Vec<(BrowserItem, PluginColumns)> =
            self.listed_plugins(projects).into_iter().map(|(item, _, columns)| (item, columns)).collect();
        let (column, descending) = self.plugin_sort;
        list.sort_by(|a, b| {
            let order = if column == 1 { a.1.format.cmp(b.1.format) } else { std::cmp::Ordering::Equal };
            order
                .then_with(|| suhina_library::plugin_name_cmp(&a.0.name, &b.0.name))
                .then_with(|| a.0.key.cmp(&b.0.key))
        });
        if descending {
            list.reverse();
        }
        for (item, columns) in list {
            rows.push(Self::plugin_row(item, 0, Some(columns)));
        }
    }

    /// Lists `folder`, whose node in the tree is `parent` ([`Row::node`]), and the folders open
    /// in it.
    fn folder_rows(&mut self, projects: &mut Projects, folder: &Path, parent: &str, depth: usize, rows: &mut Vec<Row>) {
        if depth > suhina_library::index::MAX_DEPTH {
            return;
        }
        let listing = match self.listings.get(folder) {
            Some(listing) => Arc::clone(listing),
            None => {
                let listing = Arc::new(
                    suhina_plugins::trace::timed("library folder listing", || projects.file_library_mut().list(folder))
                        .unwrap_or_default(),
                );
                self.listings.insert(folder.to_path_buf(), Arc::clone(&listing));
                listing
            }
        };
        let kinds = self.category.file_kinds();
        for entry in listing.iter() {
            let key = entry.path.display().to_string();
            let node = child_node(parent, &key);
            match entry.kind {
                None => {
                    // A folder the index shows holds nothing of the category is left out.
                    if self.category != Category::All
                        && projects.file_library_mut().holds(&entry.path, kinds) == Some(false)
                    {
                        continue;
                    }
                    let open = self.open.contains(&node);
                    let item = BrowserItem {
                        key: key.clone(),
                        name: entry.name.clone(),
                        kind: ItemKind::Folder,
                        plugin: false,
                    };
                    rows.push(Row {
                        item,
                        depth,
                        opens: true,
                        open,
                        context: None,
                        columns: None,
                        node: Some(node.clone()),
                    });
                    if open {
                        self.folder_rows(projects, &entry.path, &node, depth + 1, rows);
                    }
                }
                Some(kind) if kinds.contains(&kind) => {
                    let bank = kind == FileKind::Preset && self.preset_voices(&entry.path).len() > 1;
                    let open = bank && self.open.contains(&node);
                    let item = BrowserItem {
                        key: key.clone(),
                        name: entry.name.clone(),
                        kind: file_kind_item(kind),
                        plugin: false,
                    };
                    rows.push(Row {
                        item,
                        depth,
                        opens: bank,
                        open,
                        context: None,
                        columns: None,
                        node: Some(node.clone()),
                    });
                    if open {
                        for (voice, name) in self.preset_voices(&entry.path).iter() {
                            let item = BrowserItem {
                                key: format!("{key}#{voice}"),
                                name: format!("{voice}  {name}"),
                                kind: ItemKind::Preset,
                                plugin: false,
                            };
                            let node = child_node(&node, &item.key);
                            rows.push(Row {
                                item,
                                depth: depth + 1,
                                opens: false,
                                open: false,
                                context: None,
                                columns: None,
                                node: Some(node),
                            });
                        }
                    }
                }
                Some(_) => {}
            }
        }
    }

    /// The voices of a preset file (read once; at most 64 KiB).
    pub fn preset_voices(&mut self, path: &Path) -> Arc<Vec<(usize, String)>> {
        if let Some(voices) = self.voices.get(path) {
            return Arc::clone(voices);
        }
        let voices = std::fs::metadata(path)
            .ok()
            .filter(|m| m.len() <= suhina_device_registry::MAX_PRESET_BYTES as u64)
            .and_then(|_| std::fs::read(path).ok())
            .and_then(|data| suhina_device_registry::preset_voices(&data).ok())
            .unwrap_or_default();
        let voices = Arc::new(voices);
        self.voices.insert(path.to_path_buf(), Arc::clone(&voices));
        voices
    }

    /// What is known about a file; asks the reader for it when it is not known yet. `whole`
    /// asks for the decoded sample and its waveform too.
    pub fn info(&mut self, path: &Path, whole: bool) -> Option<&FileInfo> {
        let known =
            self.info.get(path).is_some_and(|i| !whole || i.data.is_some() || i.notes.is_some() || i.error.is_some());
        if !known && self.asked.insert((path.to_path_buf(), whole)) {
            let reader = self.reader.get_or_insert_with(Reader::start);
            if let Some(to) = &reader.to {
                let request =
                    if whole { Request::Whole(path.to_path_buf()) } else { Request::Header(path.to_path_buf()) };
                let _ = to.send(request);
            }
        }
        self.info.get(path)
    }

    /// Asks once for the tempo of the sample at `path` as a drop finds it (its metadata or name,
    /// else detected, at any length), when its header, read already, has none.
    pub fn detect_tempo(&mut self, path: &Path) {
        let wanted = self.info.get(path).is_some_and(|i| i.tempo.is_none() && i.error.is_none());
        if !wanted {
            return;
        }
        if self.tempo_asked.len() >= MAX_INFO {
            self.tempo_asked.clear();
        }
        if self.tempo_asked.insert(path.to_path_buf()) {
            let reader = self.reader.get_or_insert_with(Reader::start);
            if let Some(to) = &reader.to {
                let _ = to.send(Request::Tempo(path.to_path_buf()));
            }
        }
    }

    /// Takes in what the reader has read. Returns whether anything arrived.
    pub fn poll(&mut self) -> bool {
        let Some(from) = self.reader.as_ref().and_then(|r| r.from.as_ref()) else { return false };
        let mut any = false;
        while let Ok(answer) = from.try_recv() {
            any = true;
            self.asked.remove(&(answer.path.clone(), answer.whole));
            if self.info.len() >= MAX_INFO {
                self.info.clear();
            }
            // Decoded audio is kept only for the selected file and the one waiting to preview (the
            // sample map previews what the pointer is over, which is not selected).
            let selected = self.selected.iter().any(|s| s.path().as_deref() == Some(answer.path.as_path()));
            let waiting = self.pending_preview.as_ref().is_some_and(|(p, _)| *p == answer.path);
            let mut info = answer.info;
            if !selected && !waiting {
                forget_audio(&mut info);
            }
            match self.info.get_mut(&answer.path) {
                Some(known) if !answer.whole => {
                    known.seconds = known.seconds.or(info.seconds);
                    known.key = known.key.clone().or(info.key);
                    known.tempo = known.tempo.or(info.tempo);
                }
                _ => {
                    self.info.insert(answer.path, info);
                }
            }
        }
        any
    }

    /// Drops the decoded audio of files no longer selected.
    pub fn forget_unselected(&mut self) {
        let selected: HashSet<PathBuf> = self.selected.iter().filter_map(BrowserItem::path).collect();
        for (path, info) in &mut self.info {
            if !selected.contains(path) {
                forget_audio(info);
            }
        }
    }

    /// Asks for `path`'s waveform (decoding it in the background), for the sample map's hover;
    /// `None` until it is read.
    pub fn waveform(&mut self, path: &Path) -> Option<Arc<Peaks>> {
        self.info(path, true).and_then(|i| i.peaks.clone())
    }

    /// Asks for `path` to preview from `from` seconds once it is decoded.
    pub fn want_preview(&mut self, path: PathBuf, from: f64) {
        self.pending_preview = Some((path, from));
    }

    /// A preview whose sample is decoded now, taken once.
    pub fn take_ready_preview(&mut self) -> Option<(PathBuf, f64, Arc<AudioData>)> {
        let (path, from) = self.pending_preview.clone()?;
        let info = self.info.get(&path)?;
        if let Some(e) = &info.error {
            self.preview_error = Some(format!("{}: {e}", path.display()));
            self.pending_preview = None;
            return None;
        }
        let data = Arc::clone(info.data.as_ref()?);
        self.pending_preview = None;
        Some((path, from, data))
    }

    /// Why the last sample asked to preview could not be read, once.
    pub fn take_preview_error(&mut self) -> Option<String> {
        self.preview_error.take()
    }

    pub fn cancel_preview(&mut self) {
        self.pending_preview = None;
        self.previewing = None;
        self.preview_heard = false;
    }

    /// `key` was just sent to the preview voice to play.
    pub fn preview_started(&mut self, key: String) {
        self.previewing = Some(key);
        self.preview_heard = false;
    }

    /// What the preview voice says this frame: once it has been heard playing, a voice that is
    /// no longer playing has ended, and nothing previews. A voice not heard yet may still be
    /// about to start, so the control keeps showing Stop for it.
    /// `started` counts the previews the voice has begun: a new one since the last look means
    /// it played, even when it started and ended between two looks.
    pub fn observe_preview(&mut self, playing: bool, started: u64) {
        let begun = started > self.preview_seen;
        self.preview_seen = started;
        if playing || begun {
            self.preview_heard = self.previewing.is_some();
        }
        if !playing && self.preview_heard && !self.preview_pending() {
            self.previewing = None;
            self.preview_heard = false;
        }
    }

    /// Whether `key` previews now or waits to be read before it does: its control shows Stop,
    /// and a second click stops it rather than starting it again.
    pub fn preview_active_for(&self, key: &str) -> bool {
        self.previewing.as_deref() == Some(key)
            || self.pending_preview.as_ref().is_some_and(|(path, _)| path.display().to_string() == key)
    }

    /// Whether a sample waits to be decoded before it previews.
    pub fn preview_pending(&self) -> bool {
        self.pending_preview.is_some()
    }
}

/// Text for a length in seconds: `0:04.2`, `3:21`.
pub fn duration_text(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return String::new();
    }
    // Under a minute the text shows tenths: round to them first, so 59.97 s reads 1:00, not
    // 0:60.0. From a minute on it shows whole seconds, floored.
    if seconds < 60.0 {
        let tenths = (seconds * 10.0).round() / 10.0;
        if tenths < 60.0 {
            return format!("0:{tenths:04.1}");
        }
        return "1:00".into();
    }
    let minutes = (seconds / 60.0).floor();
    let rest = seconds - minutes * 60.0;
    format!("{}:{:02}", minutes as u64, rest.floor() as u64)
}

#[cfg(test)]
#[path = "browser_tests.rs"]
mod tests;
