// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Commands for the browser's library (`docs/spec/browser.md` › Commands, ADR 0012): the
//! folders, searching them with the built-in effects and instruments, and installed plug-ins, what a file is,
//! pins, recent items and color tags. They belong to Suhina, not to one project, so they run
//! on [`Projects`] like the `plugin.*` commands, and never change a project.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};
use suhina_device_api::Role;
use suhina_library::{FileKind, FileSearch, FolderContent, Group, Item, Library, Query};

use crate::commands::{Args, CommandKind, CommandSpec, Param, ParamType, optional, param};
use crate::devices::role_name;
use crate::preset_folders::{SHIPPED_FOLDER, USER_FOLDER};
use crate::{Agents, CommandError, PathKind, Policy, Projects, Session};

const FOLDER: Param = param("folder", ParamType::Path(PathKind::Folder), "a folder, as library.folders lists them");
const CONTENT_HELP: &str = "what the folder is kept for: all (every file, the default), samples (everything but presets) or presets (presets only, so a plug-in's own audio files stay out of the samples)";
const ITEM: Param = param(
    "item",
    ParamType::Path(PathKind::LibraryItem),
    "an item: a file's path, <bank>.syx#<voice>, device:<id> or plugin:<spec>, as library.search gives them",
);

pub(crate) const PRESET_AUTHOR: Param =
    optional("author", ParamType::Text, "who made the preset, at most 64 characters; an empty text takes it away");
pub(crate) const PRESET_ARTIST: Param =
    optional("artist", ParamType::Text, "a name shown in the author's place, at most 64 characters");
pub(crate) const PRESET_DESCRIPTION: Param = optional(
    "description",
    ParamType::Text,
    "what the preset is for and what to play through it, on one line of at most 500 characters",
);
pub(crate) const PRESET_TAGS: Param = optional(
    "tags",
    ParamType::Texts,
    "words the preset is found by, at most 8 of 32 characters; not the browser's color tags (library.tag)",
);

static LIBRARY_COMMANDS: &[CommandSpec<Projects>] = &[
    CommandSpec {
        id: "library.folders",
        label: "List the browser's folders with how each is kept up to date (watching, polling, scanning, missing, idle), what it is kept for (all, samples, presets) and how many files it holds",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: folders,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.addFolder",
        label: "Add a folder to the browser and index the samples, MIDI files, presets and projects in it, or only what the folder is kept for",
        params: &[FOLDER, optional("content", ParamType::Text, CONTENT_HELP)],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: add_folder,
        policy: Policy { agents: Agents::Denied("the user chooses the browser's folders"), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.setFolderContent",
        label: "Say what one of the browser's folders is kept for, and read it again: its other files leave the search and the sample map",
        params: &[FOLDER, param("content", ParamType::Text, CONTENT_HELP)],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: set_folder_content,
        policy: Policy { agents: Agents::Denied("the user chooses the browser's folders"), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.removeFolder",
        label: "Remove a folder from the browser (the files stay where they are)",
        params: &[FOLDER],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: remove_folder,
        policy: Policy { agents: Agents::Denied("the user chooses the browser's folders"), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.refresh",
        label: "Read a folder, or every folder, again",
        params: &[optional("folder", ParamType::Text, "a folder (default: every folder)")],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: refresh,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.list",
        label: "List what is directly in a folder: sub-folders first, then samples, MIDI files, presets and projects",
        params: &[param("folder", ParamType::Path(PathKind::Folder), "any folder")],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: list,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.search",
        label: "Search the folders' files, the built-in effects and instruments, and the installed plug-ins; every word must appear in an item's name or path, best matches first",
        params: &[
            optional("text", ParamType::Text, "the words to find (default: everything)"),
            optional(
                "category",
                ParamType::Text,
                "all (default), samples, midi, instruments, effects, presets or plugins",
            ),
            optional(
                "place",
                ParamType::Path(PathKind::Place),
                "pinned, recent:all, recent:<group> (projects, samples, midi, instruments, effects, plugins, presets), tag:<name> or tag:#<id> (the items carrying that tag; several joined by id, tag:#<id>+#<id>…), or a folder",
            ),
            optional("tags", ParamType::Texts, "only items carrying any of these tags"),
            optional("limit", ParamType::Integer, "at most this many (default and most 500)"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: search,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.info",
        label: "What an item is: a sample's length, rate, channels, tempo (and whether it was detected) and key; a MIDI file's tracks; a preset bank's voices; a device's or plug-in's role",
        params: &[ITEM],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: info,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.pinned",
        label: "List the pinned items, oldest first",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: pinned,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.pin",
        label: "Pin an item, so it is listed under Pinned",
        params: &[ITEM],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: pin,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.unpin",
        label: "Unpin an item",
        params: &[ITEM],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: unpin,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.recent",
        label: "List the items used lately, newest first, by group (projects, samples, midi, instruments, effects, plugins, presets)",
        params: &[optional("group", ParamType::Text, "one group (default: every group)")],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: recent,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.tags",
        label: "List the color tags (name, color), the items carrying them and the most tags there may be",
        params: &[],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: tags,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.setTag",
        label: "Add a color tag, or change a tag's color or name; or change the most tags there may be",
        params: &[
            optional(
                "id",
                ParamType::Text,
                "the tag to change, by its id (#<id>) or name; a name no tag has creates one, colored from the named colors ([#1254])",
            ),
            optional("name", ParamType::Text, "the tag (the id's form names it too)"),
            optional("color", ParamType::Text, "its color, #RRGGBB (new tags take a named color when it is left out)"),
            optional("rename", ParamType::Text, "a new name for it"),
            optional(
                "folder",
                ParamType::Text,
                "the tag folder a made tag lands in, by its id (#<id>) or name; the top when it is left out ([#1254] review)",
            ),
            optional("limit", ParamType::Integer, "the most tags there may be, from 1 to 1024 (default 64)"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: set_tag,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.removeTag",
        label: "Remove a color tag from the list and from every item",
        params: &[
            optional("id", ParamType::Text, "the tag, by its id (#<id>) or its name ([#1254])"),
            optional("name", ParamType::Text, "the tag"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: remove_tag,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.tag",
        label: "Set or clear a color tag on an item",
        params: &[
            ITEM,
            param("tag", ParamType::Text, "the tag, by its id (#<id>) or its name ([#1254])"),
            param("on", ParamType::Bool, "true sets it, false clears it"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: tag,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.addTagFolder",
        label: "Add a folder of tags, unique among its own level's names and named when the name is left out, under a folder or at the top",
        params: &[
            optional("name", ParamType::Text, "its name (the next free \"Folder\" when left out)"),
            optional(
                "parent",
                ParamType::Text,
                "the folder it goes under, by id (#<id>) or name, at the top when left out",
            ),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: add_tag_folder,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.renameTagFolder",
        label: "Rename a tag folder, unique among the folders of its own level",
        params: &[
            param("folder", ParamType::Text, "the folder, by id (#<id>) or name"),
            param("rename", ParamType::Text, "its new name"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: rename_tag_folder,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.removeTagFolder",
        label: "Remove a tag folder: its tags and folders move up to its parent, and the count of them comes with the answer",
        params: &[param("folder", ParamType::Text, "the folder, by id (#<id>) or name")],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: remove_tag_folder,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.setFolderOpen",
        label: "Set whether a tag folder of the browser shows open, remembered between runs",
        params: &[
            param("folder", ParamType::Text, "the folder, by id (#<id>) or name"),
            param("open", ParamType::Bool, "true opens it, false closes it"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: set_folder_open,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.moveTag",
        label: "Move a tag or a tag folder: to a folder (or to the top level), at a position of that level",
        params: &[
            param("id", ParamType::Text, "the tag or folder, by its id (#<id>) or name"),
            optional("folder", ParamType::Text, "the folder it goes under (the top level when left out)"),
            optional("position", ParamType::Integer, "at this position of the level (the end when left out)"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: move_tag,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.setSections",
        label: "Set the browser's sidebar sections in an order; whether each shows open is kept, and Folders stays last whatever is asked",
        params: &[optional("order", ParamType::Texts, "pinned, tags, library, in the order their titles show")],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: set_sections,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.setSectionOpen",
        label: "Set whether one of the browser's sidebar sections shows open",
        params: &[
            param("section", ParamType::Text, "pinned, tags or library"),
            param("open", ParamType::Bool, "true opens it, false collapses it"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: set_section_open,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.findFiles",
        label: "Find files by name (without regard to case), best first: in the browser's folders and the active project's folder, or by walking a folder; for missing files",
        params: &[
            param("names", ParamType::Texts, "file names, such as kick.wav; at most 4096"),
            optional(
                "folder",
                ParamType::Path(PathKind::Folder),
                "walk this folder instead (depth 32, at most 1 000 000 entries)",
            ),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Read),
        run: crate::relink::find_files,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "library.moveTo",
        label: "Move files into another folder: a name taken there gets a number (kick 2.wav), nothing is overwritten; the files' pins, recent places and tags go with them and the browser's index follows; a file an open project plays stays where it is",
        params: &[
            param(
                "items",
                ParamType::Path(PathKind::Files),
                "the files' paths, as library.search gives them; at most 4096",
            ),
            param("folder", ParamType::Path(PathKind::WriteFolder), "a folder that exists, to move them into"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: move_to,
        // Moves files on disk: kept from agents, as removing a file from where it was is not
        // something `confine` can undo.
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "library.copyTo",
        label: "Copy files into a folder, leaving the originals where they are: a name taken there gets a number (kick 2.wav), nothing is overwritten; files that are gone are listed as missing",
        params: &[
            param(
                "items",
                ParamType::Path(PathKind::Files),
                "the files' paths, as library.search gives them; at most 4096",
            ),
            param("folder", ParamType::Path(PathKind::WriteFolder), "a folder that exists, to copy them into"),
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: copy_to,
        // Copies files on disk: open to agents, below the roots `confine` keeps them in.
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "device.deletePreset",
        label: "Move a user preset from the library's Presets folder to the system's Trash, with the assets folder beside it; its pin, recent entries and color tags are removed and the browser forgets it, and a project that already holds its values keeps them",
        params: &[param(
            "preset",
            ParamType::Path(PathKind::LibraryItem),
            "a user preset's file path, as library.search gives it: Presets/<device>/User/<name>.<device id>.preset.suhina",
        )],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: delete_preset,
        policy: Policy {
            heard: false,
            agents: Agents::Denied("the user keeps their library's presets"),
            ..Policy::DEFAULT
        },
    },
    CommandSpec {
        id: "device.setPresetDetails",
        label: "Change what one of the user's own presets says about itself: its author, artist name, description and tags; what is left out stays, an empty text or list takes it away, and the sound is not touched. Presets that ship with Suhina are read only. The answer's before holds the earlier details",
        params: &[
            param(
                "preset",
                ParamType::Path(PathKind::LibraryItem),
                "a user preset's file path, as library.search gives it: Presets/<device>/User/<name>.<device id>.preset.suhina",
            ),
            PRESET_AUTHOR,
            PRESET_ARTIST,
            PRESET_DESCRIPTION,
            PRESET_TAGS,
        ],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: set_preset_details,
        policy: Policy {
            heard: false,
            agents: Agents::Denied("the user keeps their library's presets"),
            ..Policy::DEFAULT
        },
    },
    CommandSpec {
        id: "library.setPluginsView",
        label: "Choose which installed plug-ins the browser's Plug-ins category lists, kept for the next start: the instruments (the default) or the effects",
        params: &[param("view", ParamType::Text, "instruments (default) or effects")],
        kind: CommandKind::on(crate::commands::Target::Library, crate::commands::Effect::Change),
        run: set_plugins_view,
        policy: Policy { agents: Agents::NotWhenAttached(Agents::SETTINGS), ..Policy::DEFAULT },
    },
];

/// The library commands, as `command.list` shows them.
pub fn library_commands() -> &'static [CommandSpec<Projects>] {
    LIBRARY_COMMANDS
}

fn optional_text<'a>(params: &'a Value, name: &str) -> Result<Option<&'a str>, CommandError> {
    match Args::new(params).value(name) {
        None => Ok(None),
        Some(_) => Args::new(params).text(name).map(Some),
    }
}

fn folders(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    let library = projects.file_library_mut();
    library.poll();
    let list: Vec<Value> = library
        .folders()
        .into_iter()
        .map(|f| {
            json!({ "folder": f.path.display().to_string(), "state": f.state.name(), "content": f.content.name(),
                "files": f.files, "note": f.note })
        })
        .collect();
    Ok(json!({ "folders": list }))
}

fn add_folder(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let folder = Args::new(params).text("folder")?;
    let content = optional_text(params, "content")?.map(folder_content).transpose()?.unwrap_or_default();
    let added = projects.file_library_mut().add_folder_as(Path::new(folder), content).map_err(CommandError::new)?;
    Ok(json!({ "folder": added.display().to_string(), "content": content.name() }))
}

fn folder_content(text: &str) -> Result<FolderContent, CommandError> {
    FolderContent::parse(text)
        .ok_or_else(|| CommandError::new(format!("there is no folder content {text:?}: all, samples or presets")))
}

fn set_folder_content(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let content = folder_content(args.text("content")?)?;
    let folder = args.text("folder")?;
    let set = projects.file_library_mut().set_folder_content(Path::new(folder), content).map_err(CommandError::new)?;
    Ok(json!({ "folder": set.display().to_string(), "content": content.name() }))
}

fn remove_folder(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let folder = Args::new(params).text("folder")?;
    projects.file_library_mut().remove_folder(Path::new(folder)).map_err(CommandError::new)?;
    Ok(json!({ "removed": folder }))
}

fn refresh(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let folder = optional_text(params, "folder")?;
    projects.file_library_mut().refresh(folder.map(Path::new)).map_err(CommandError::new)?;
    Ok(json!({ "refreshing": folder.unwrap_or("every folder") }))
}

fn list(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let folder = Args::new(params).text("folder")?;
    let entries = projects.file_library_mut().list(Path::new(folder)).map_err(CommandError::new)?;
    let items: Vec<Value> = entries
        .into_iter()
        .map(|e| {
            json!({
                "item": e.path.display().to_string(),
                "name": e.name,
                "kind": e.kind.map_or("folder", FileKind::name),
                "size": e.size,
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// The browser's categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    All,
    Samples,
    Midi,
    Instruments,
    Effects,
    Presets,
    Plugins,
}

impl Category {
    pub const ALL: [Category; 7] =
        [Self::All, Self::Samples, Self::Midi, Self::Instruments, Self::Effects, Self::Presets, Self::Plugins];

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "all" => Self::All,
            "samples" => Self::Samples,
            "midi" => Self::Midi,
            "instruments" => Self::Instruments,
            "effects" => Self::Effects,
            "presets" => Self::Presets,
            "plugins" | "plug-ins" => Self::Plugins,
            _ => return None,
        })
    }

    /// The name on its filter button.
    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Samples => "Samples",
            Self::Midi => "MIDI",
            Self::Instruments => "Instruments",
            Self::Effects => "Effects",
            Self::Presets => "Presets",
            Self::Plugins => "Plug-ins",
        }
    }

    /// The kinds of file it shows (none for the device categories).
    pub fn file_kinds(self) -> &'static [FileKind] {
        match self {
            Self::All => &[
                FileKind::Sample,
                FileKind::Stems,
                FileKind::Midi,
                FileKind::Preset,
                FileKind::Project,
                FileKind::Effect,
                FileKind::PluginPreset,
            ],
            Self::Samples => &[FileKind::Sample, FileKind::Stems],
            Self::Midi => &[FileKind::Midi],
            Self::Presets => &[FileKind::Preset, FileKind::PluginPreset],
            Self::Effects => &[FileKind::Effect],
            Self::Instruments | Self::Plugins => &[],
        }
    }
}

/// A search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub item: Item,
    pub name: String,
    /// `sample`, `midi`, `preset`, `project`, `instrument`, `effect`, `audio_effect`, or `folder`
    /// (a pinned or tagged folder of the library, [#1254] review).
    pub kind: &'static str,
    /// For a plug-in: its format and vendor.
    pub detail: Option<String>,
    pub plugin: bool,
    /// For a plug-in: its format, which a list shows beside its name and filters by.
    pub format: Option<suhina_plugins::scan::PluginFormat>,
    /// For a file: the library folder it is in.
    pub folder: Option<PathBuf>,
}

impl Found {
    fn name_key(&self) -> (&str, bool) {
        if self.plugin { suhina_library::plugin_name_key(&self.name) } else { (&self.name, false) }
    }

    fn compare_name(&self, other: &Self) -> std::cmp::Ordering {
        let (a, mono_a) = self.name_key();
        let (b, mono_b) = other.name_key();
        suhina_library::natural_cmp(a, b).then(mono_a.cmp(&mono_b))
    }

    pub fn to_json(&self, library: &mut Library) -> Value {
        let key = self.item.key();
        // The tags the item carries (by id, [#1254]), named for a script's reading.
        let item_tags: Vec<Value> = library
            .item_tags(&key)
            .iter()
            .filter_map(|id| library.tag_name_of(*id).map(|name| json!({ "id": id, "name": name })))
            .collect();
        json!({
            "item": key,
            "name": self.name,
            "kind": self.kind,
            "plugin": self.plugin,
            "format": self.format.map(|f| f.name()),
            "detail": self.detail,
            "folder": self.folder.as_ref().map(|f| f.display().to_string()),
            "tags": item_tags,
        })
    }
}

fn file_kind_name(kind: FileKind) -> &'static str {
    if kind == FileKind::Effect { "audio_effect" } else { kind.name() }
}

/// What an item key is, for a search over pins or recent items, with the text a search looks
/// through besides its name: a file's path, or a plug-in's [`plugin_haystack`], found in the
/// same look-up of the catalog as the plug-in itself.
fn describe(projects: &mut Projects, item: Item) -> Option<(Found, String)> {
    // A folder of the library, a top one or a sub-folder its index holds: a pinned or tagged
    // folder lists as a folder ([#1254] review: a tagged folder was counted on its tag's row
    // and left out of the tag's place).
    if let Item::File(path) = &item
        && let Some(root) = projects.file_library_mut().folder_root_of(path)
    {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let haystack = path.display().to_string();
        let found = Found { name, kind: "folder", detail: None, plugin: false, format: None, folder: Some(root), item };
        return Some((found, haystack));
    }
    match &item {
        Item::File(path) | Item::Voice(path, _) => {
            let kind = item.file_kind()?;
            let mut name = path.file_name()?.to_string_lossy().into_owned();
            if let Item::Voice(_, voice) = &item {
                name = format!("{name} #{voice}");
            }
            let haystack = path.display().to_string();
            let kind = file_kind_name(kind);
            let found = Found { name, kind, detail: None, plugin: false, format: None, folder: None, item };
            Some((found, haystack))
        }
        Item::Device(id) => {
            if id == "drum-kit" {
                return Some((
                    Found {
                        name: "Drum Kit".into(),
                        kind: "instrument",
                        detail: None,
                        plugin: false,
                        format: None,
                        folder: None,
                        item,
                    },
                    "drum-kit".into(),
                ));
            }
            let info = suhina_device_registry::info(id)?;
            let kind = role_name(info.role);
            let name = info.name.to_string();
            Some((Found { name, kind, detail: None, plugin: false, format: None, folder: None, item }, String::new()))
        }
        Item::Plugin(spec) => {
            let env = projects.plugin_env();
            let plugin = env.catalog.for_insert(spec)?;
            let kind = if crate::is_instrument(plugin) { "instrument" } else { "effect" };
            let detail = Some(format!("{} {}", plugin.format(), plugin.vendor).trim().to_string());
            let format = Some(plugin.plugin_format());
            let haystack = plugin_haystack(plugin);
            Some((
                Found { name: env.catalog.shown_name(plugin), kind, detail, plugin: true, format, folder: None, item },
                haystack,
            ))
        }
        Item::Stock(key) => {
            let name = suhina_device_registry::stock_preset(key)?.preset.name.clone();
            Some((
                Found { name, kind: "preset", detail: None, plugin: false, format: None, folder: None, item },
                String::new(),
            ))
        }
    }
}

/// What a search looks through for a plug-in besides its name: its vendor, its format and the
/// name of its file. The name a plug-in reports can differ from the one its file and its
/// installer use (a short code, the vendor's own product name), and a search for either finds it.
fn plugin_haystack(plugin: &suhina_plugins::scan::PluginInfo) -> String {
    let file = plugin.path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default();
    format!("{} {} {file}", plugin.vendor, plugin.format())
}

fn fits(found: &Found, category: Category) -> bool {
    match category {
        Category::All => true,
        Category::Samples => matches!(found.kind, "sample" | "stems"),
        Category::Midi => found.kind == "midi",
        Category::Presets => found.kind == "preset",
        Category::Instruments => found.kind == "instrument",
        Category::Effects => matches!(found.kind, "effect" | "audio_effect" | "midi_effect"),
        Category::Plugins => found.plugin,
    }
}

/// The keys a place that is a list holds, in its order: `pinned`, `recent:all`, `recent:<group>`
/// or `tag:<name>`; `None` for every other place (a folder, or everything).
pub(crate) fn listed_keys(projects: &mut Projects, place: Option<&str>) -> Result<Option<Vec<String>>, CommandError> {
    Ok(match place {
        Some("pinned") => Some(projects.file_library_mut().pinned()),
        // Every group's recent items, each group in its own order, an item once (#711).
        Some("recent:all") => {
            let library = projects.file_library_mut();
            let mut keys: Vec<String> = Vec::new();
            for group in Group::ALL {
                for key in library.recent(group) {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
            Some(keys)
        }
        Some(p) if p.starts_with("recent:") => {
            let group = Group::parse(&p["recent:".len()..]).ok_or_else(|| format!("unknown recent group in {p:?}"))?;
            Some(projects.file_library_mut().recent(group))
        }
        Some(p) if p.starts_with("tag:") => {
            // A tag by its name, or by `tag:#<id>`, so a script keeps working after a rename
            // ([#1254](https://github.com/suhina-daw/suhina-daw/issues/1254)). A joined
            // `tag:#<id>+#<id>…` is a place of several: the ids only, because no two names
            // join into one param unambiguously, and every part names its tag — a part that
            // is not one of the library's ids refuses rather than quietly searching the rest
            // ([#1254] review). The joined shape is the selectors' alone (`#` over digits),
            // which no name may spell, so a name with `+` and `#` in it (`#notes+#rock`)
            // reads as the name it is ([#1254] review).
            let given = &p["tag:".len()..];
            let joined = given.contains('+') && suhina_library::store::name_is_id_form(given);
            let ids = if joined {
                let mut ids: Vec<u32> = Vec::new();
                for part in given.split('+') {
                    let id = suhina_library::store::id_of_selector(part)
                        .ok_or_else(|| format!("there is no tag {part:?}; library.tags lists them"))?;
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
                ids
            } else {
                vec![
                    resolve_tag_param(projects, given)
                        .ok_or_else(|| format!("there is no tag {given:?}; library.tags lists them"))?,
                ]
            };
            if let Some(id) = ids.iter().copied().find(|id| {
                let library = projects.file_library_mut();
                suhina_library::store::tag_by_id(&library.tags(), *id).is_none()
            }) {
                return Err(format!("there is no tag #{id}; library.tags lists them").into());
            }
            let library = projects.file_library_mut();
            // The union in the first tag's order, then each further tag's own items as its
            // own passes them ([#1254] review: a place of several lists each). The set keeps
            // the looks cheap: a hundred thousand claimed keys is no cause for a
            // nested-loop's parade ([#1254] review).
            let mut keys: Vec<String> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for id in ids {
                for key in library.items_tagged(id) {
                    if seen.insert(key.clone()) {
                        keys.push(key);
                    }
                }
            }
            Some(keys)
        }
        _ => None,
    })
}

/// Searches as `library.search` does; the window's results come from here too.
pub fn search_items(
    projects: &mut Projects,
    text: &str,
    category: Category,
    place: Option<&str>,
    tags: &[u32],
    limit: usize,
) -> Result<Vec<Found>, CommandError> {
    Ok(prepare_search(projects, text, category, place, tags, limit)?.run(&AtomicBool::new(false)))
}

/// A search with everything that needs the library looked up, and its files still to look
/// through, which [`PreparedSearch::run`] does on any thread.
pub struct PreparedSearch {
    /// A place that lists its items itself (pinned, recent): the answer, in its order.
    listed: Option<Vec<Found>>,
    ranked: Vec<(u8, Found)>,
    files: Option<FileSearch>,
    words: Vec<String>,
    limit: usize,
    /// The library, when its presets are among `ranked`: its folder may be one of the browser's
    /// too, and a preset is listed once.
    presets_of: Option<PathBuf>,
}

impl PreparedSearch {
    /// How many files it looks through.
    pub fn files(&self) -> usize {
        self.files.as_ref().map_or(0, FileSearch::files)
    }

    /// What was found, best first; nothing from the files once `cancel` is set.
    pub fn run(self, cancel: &AtomicBool) -> Vec<Found> {
        if let Some(listed) = self.listed {
            return listed;
        }
        let mut ranked = self.ranked;
        for file in self.files.iter().flat_map(|files| files.run(cancel)) {
            if self.presets_of.as_deref().is_some_and(|base| listed_as_preset(base, &file.path)) {
                continue;
            }
            let rank = suhina_library::rank(&self.words, file.name(), &file.rel).unwrap_or(3);
            ranked.push((
                rank,
                Found {
                    name: file.name().to_string(),
                    kind: file_kind_name(file.kind),
                    detail: None,
                    plugin: false,
                    format: None,
                    folder: Some(file.folder.clone()),
                    item: Item::File(file.path),
                },
            ));
        }
        ranked.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.name_key().0.len().cmp(&b.1.name_key().0.len()))
                .then_with(|| a.1.compare_name(&b.1))
        });
        ranked.truncate(self.limit);
        ranked.into_iter().map(|(_, f)| f).collect()
    }
}

/// Whether the file at `path` is a preset the search lists without the browser's folders: one of
/// the person's own, or the copy of one that ships with Suhina.
fn listed_as_preset(base: &Path, path: &Path) -> bool {
    let presets = base.join("Presets");
    let Ok(rel) = path.strip_prefix(&presets) else { return false };
    user_preset(base, path).is_ok()
        || suhina_device_registry::stock_preset_files()
            .any(|(device, name, _)| rel == Path::new(device).join(SHIPPED_FOLDER).join(name))
}

/// A user preset the library carries: `Presets/<device>/User/<name>.<device id>.preset.suhina` for
/// a device the registry knows, or `Presets/drum-kit/User/<name>.drum-kit.preset.suhina` for a drum
/// kit ([docs/spec/drum-kit.md] › Presets). One saved before the `User` folder that could not move
/// into it lies directly in the device's folder and is the user's all the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPreset {
    /// The device the folder and the file's suffix name.
    pub device: &'static str,
    pub path: PathBuf,
    /// The name before the suffix, trimmed, as the browser lists it.
    pub name: String,
    /// The `<name>.assets` folder beside the preset, which a collected Instrument preset's
    /// assets live in.
    pub assets: PathBuf,
}

/// Reads the path of a user preset in the library at `base`: a plain `.preset.suhina` file
/// under `Presets/<device>/User/` whose name and device id match a device the registry knows, or a
/// drum kit preset under `Presets/drum-kit/User/`. A file in `Presets/<device>/Suhina/`, which came
/// with Suhina, and anything else — a stock key, a `.syx` bank or
/// voice, a file outside `Presets`, another kind of file, or a path carrying `..` — is refused.
pub fn user_preset(base: &Path, path: &Path) -> Result<UserPreset, String> {
    if path.components().any(|component| matches!(component, Component::ParentDir)) {
        return Err(format!("{}: a preset path cannot carry ..", path.display()));
    }
    let presets = base.join("Presets");
    let rel = path
        .strip_prefix(&presets)
        .map_err(|_| format!("{} is outside the library's Presets folder", path.display()))?;
    let mut parts = rel.components();
    // `<device>/User/<file>`, or `<device>/<file>` for one saved before the User folder that could
    // not move into it.
    let (device, file, in_user) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Component::Normal(device)), Some(Component::Normal(folder)), Some(Component::Normal(file)), None)
            if folder == USER_FOLDER =>
        {
            (device, file, true)
        }
        (Some(Component::Normal(_)), Some(Component::Normal(folder)), Some(Component::Normal(_)), None)
            if folder == SHIPPED_FOLDER =>
        {
            return Err(format!("{} came with Suhina: it is not one of your own presets", path.display()));
        }
        (Some(Component::Normal(device)), Some(Component::Normal(file)), None, None) => (device, file, false),
        _ => return Err(format!("{} is not a preset in the library's Presets folder", path.display())),
    };
    let device = device.to_str().ok_or_else(|| format!("{}: the device folder is not text", path.display()))?;
    let (id, label): (&'static str, &'static str) = if device == "drum-kit" {
        ("drum-kit", "Drum Kit")
    } else {
        let info = suhina_device_registry::info(device)
            .ok_or_else(|| format!("{device:?} is not a device this version knows"))?;
        (info.id.as_ref(), info.name.as_ref())
    };
    let file = file.to_str().ok_or_else(|| format!("{}: the preset's name is not text", path.display()))?;
    let suffix = format!(".{id}.preset.suhina");
    let stem = file.strip_suffix(&suffix).ok_or_else(|| format!("{file:?} is not a preset of {label}"))?;
    let name = stem.trim();
    if name.is_empty() {
        return Err(format!("{file:?} is not a preset of {label}: it has no name"));
    }
    // A link or a folder named like a preset is not a preset file to delete, and a linked
    // device folder could lead outside the library's Presets folder.
    let device_folder = presets.join(device);
    let user = in_user.then(|| device_folder.join(USER_FOLDER));
    for folder in [presets, device_folder].into_iter().chain(user) {
        let meta = std::fs::symlink_metadata(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        if !meta.file_type().is_dir() {
            return Err(format!("{} is not a folder in the library's Presets folder", folder.display()));
        }
    }
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a preset file", path.display()));
    }
    let assets = path.with_file_name(format!("{stem}.assets"));
    Ok(UserPreset { device: id, path: path.to_path_buf(), name: name.to_owned(), assets })
}

/// The library's own presets ([ADR 0036] › 5): for every device the registry knows, the
/// `*.preset.suhina` files of its `Presets/<device id>/User/` folder — the folder
/// `device.savePreset` writes — and a drum kit's `Presets/drum-kit/` presets, each `(device
/// id, path, stem before the suffix, trimmed)`, sorted by file name without case. One walk
/// for the browser's tree and the search both, so a change to the naming cannot leave the
/// two reading differently ([ADR 0036] › 5, the review). Empty when the library carries no
/// Presets folder.
pub fn user_presets(base: &Path) -> Vec<(&'static str, PathBuf, String)> {
    let Ok(devices) = std::fs::read_dir(base.join("Presets")) else { return Vec::new() };
    let mut out = Vec::new();
    for device in devices.flatten().filter(|d| d.path().is_dir()) {
        let folder = device.file_name().to_string_lossy().into_owned();
        // A drum kit is a device group, not a registry device; its presets live under the same
        // kind of folder, with their own suffix.
        let id: &'static str = if folder == "drum-kit" {
            "drum-kit"
        } else {
            let Some(info) = suhina_device_registry::info(&folder) else { continue };
            info.id.as_ref()
        };
        let mut files: Vec<std::fs::DirEntry> = [device.path().join(USER_FOLDER), device.path()]
            .iter()
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flat_map(|listed| listed.flatten())
            .collect();
        files.sort_by_key(|file| file.file_name().to_string_lossy().to_lowercase());
        for file in files {
            let Ok(preset) = user_preset(base, &file.path()) else { continue };
            if preset.device == id {
                out.push((preset.device, preset.path, preset.name));
            }
        }
    }
    out
}

/// Moves paths to the Trash; the system's own, or a stand-in in tests.
pub(crate) enum PresetTrash {
    /// A test stand-in that moves whole paths and refuses as a whole (no rollback handle).
    Simple(fn(&[PathBuf]) -> Result<(), String>),
    /// A test stand-in that returns the handle to put moved paths back.
    #[cfg(test)]
    Restorable(fn(&[PathBuf]) -> Result<Trashed, String>),
}

/// What a successful move to the Trash can put back if a later step fails.
pub(crate) struct Trashed {
    undo: Option<Box<dyn FnOnce() -> Result<(), String>>>,
}

impl Trashed {
    fn new(undo: impl FnOnce() -> Result<(), String> + 'static) -> Self {
        Self { undo: Some(Box::new(undo)) }
    }

    pub(crate) fn none() -> Self {
        Self { undo: None }
    }

    /// Puts the moved paths back where they were, used when metadata cleanup fails after it.
    pub(crate) fn put_back(mut self) -> Result<(), String> {
        match self.undo.take() {
            Some(undo) => undo(),
            None => Ok(()),
        }
    }
}

fn put_back_all<T>(moved: Vec<T>, mut restore: impl FnMut(T) -> Result<(), String>) -> Result<(), String> {
    let mut errors = Vec::new();
    for token in moved.into_iter().rev() {
        if let Err(error) = restore(token) {
            errors.push(error);
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
}

/// Moves every path to the Trash, putting back the ones already moved if a later one fails, so
/// a failure leaves the whole set where it was. On success returns the tokens for a later
/// rollback. `restore` is given the token `trash` returned.
fn trash_with_rollback<T>(
    paths: &[PathBuf],
    mut trash: impl FnMut(&Path) -> Result<T, String>,
    mut restore: impl FnMut(T) -> Result<(), String>,
) -> Result<Vec<T>, String> {
    let mut moved = Vec::new();
    for path in paths {
        match trash(path) {
            Ok(token) => moved.push(token),
            Err(error) => {
                return Err(match put_back_all(moved, &mut restore) {
                    Ok(()) => error,
                    Err(restore) => {
                        format!("{error}; could not put back what had moved to the Trash: {restore}")
                    }
                });
            }
        }
    }
    Ok(moved)
}

/// Moves `paths` to the system's Trash (Recycle Bin on Windows, the freedesktop trash on Linux).
/// On macOS through the system's file manager call, as removing a theme does
/// (`apps/suhina/src/theme_files.rs`).
#[cfg(target_os = "macos")]
pub(crate) fn system_trash(paths: &[PathBuf]) -> Result<Trashed, String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let moved = trash_with_rollback(
        paths,
        |path| {
            let text = path.to_str().ok_or_else(|| format!("{}: the path is not valid UTF-8", path.display()))?;
            let name = NSString::from_str(text);
            let url = NSURL::fileURLWithPath(&name);
            let mut trashed = None;
            NSFileManager::defaultManager()
                .trashItemAtURL_resultingItemURL_error(&url, Some(&mut trashed))
                .map_err(|error| format!("{} could not be moved to the Trash: {error}", path.display()))?;
            let trashed = trashed.ok_or_else(|| {
                format!("{} could not be moved to the Trash: the Trash did not name the moved item", path.display())
            })?;
            Ok((url, trashed))
        },
        |(original, trashed)| {
            NSFileManager::defaultManager()
                .moveItemAtURL_toURL_error(&trashed, &original)
                .map_err(|error| error.to_string())
        },
    )?;
    Ok(Trashed::new(move || {
        let manager = NSFileManager::defaultManager();
        put_back_all(moved, |(original, trashed)| {
            manager.moveItemAtURL_toURL_error(&trashed, &original).map_err(|error| error.to_string())
        })
    }))
}

#[cfg(any(
    target_os = "windows",
    all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android"))
))]
fn trash_key(path: &Path) -> Result<(PathBuf, std::ffi::OsString), String> {
    let parent = path.parent().ok_or_else(|| format!("{} has no parent folder", path.display()))?;
    let name = path.file_name().ok_or_else(|| format!("{} has no name", path.display()))?;
    let parent = parent.canonicalize().map_err(|error| format!("{}: {error}", parent.display()))?;
    Ok((parent, name.to_os_string()))
}

#[cfg(any(
    target_os = "windows",
    all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android"))
))]
fn same_parent(original: &Path, canonical: &Path) -> bool {
    std::fs::canonicalize(original).map_or_else(|_| original == canonical, |original| original == canonical)
}

#[cfg(any(
    target_os = "windows",
    all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android"))
))]
fn restore_trash_key(
    key: (PathBuf, std::ffi::OsString),
    before: &std::collections::HashSet<std::ffi::OsString>,
) -> Result<(), String> {
    let (canonical_parent, name) = key;
    let items = trash::os_limited::list().map_err(|error| error.to_string())?;
    let item = items
        .into_iter()
        .find(|item| {
            !before.contains(&item.id)
                && item.name.as_os_str() == name.as_os_str()
                && same_parent(&item.original_parent, &canonical_parent)
        })
        .ok_or_else(|| format!("{} was not found in the Trash", canonical_parent.join(name.as_os_str()).display()))?;
    restore_trash_item(item)
}

#[cfg(target_os = "windows")]
fn restore_trash_item(item: trash::TrashItem) -> Result<(), String> {
    trash::os_limited::restore_all([item]).map_err(|error| error.to_string())
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))]
fn restore_trash_item(item: trash::TrashItem) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;

    let info = PathBuf::from(item.id.clone());
    let trash_root =
        info.parent().and_then(Path::parent).ok_or_else(|| format!("{}: not a Trash info file", info.display()))?;
    let file_name = info.file_stem().ok_or_else(|| format!("{}: no Trash file name", info.display()))?;
    let trashed = trash_root.join("files").join(file_name);
    let canonical_parent = item.original_parent.clone();
    std::fs::create_dir_all(&canonical_parent).map_err(|error| format!("{}: {error}", canonical_parent.display()))?;
    let same_fs = match (std::fs::symlink_metadata(&trashed), std::fs::metadata(&canonical_parent)) {
        (Ok(trashed), Ok(parent)) => trashed.dev() == parent.dev(),
        (Err(error), _) => return Err(format!("{}: {error}", trashed.display())),
        (_, Err(error)) => return Err(format!("{}: {error}", canonical_parent.display())),
    };
    if same_fs {
        return trash::os_limited::restore_all([item]).map_err(|error| error.to_string());
    }
    let original = item.original_path();
    if std::fs::symlink_metadata(&original).is_ok() {
        return Err(format!("{} already exists", original.display()));
    }
    let staging = restore_staging_path(&canonical_parent);
    let result = (|| -> Result<(), String> {
        copy_restored_tree(&trashed, &staging)?;
        std::fs::rename(&staging, &original).map_err(|error| format!("{}: {error}", original.display()))?;
        remove_trash_source(&trashed)?;
        std::fs::remove_file(&info).map_err(|error| format!("{}: {error}", info.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = remove_trash_source(&staging);
    }
    result
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))]
fn restore_staging_path(parent: &Path) -> PathBuf {
    for attempt in 0..1000 {
        let path = parent.join(format!(".suhina-restore-{}-{attempt}", std::process::id()));
        if std::fs::symlink_metadata(&path).is_err() {
            return path;
        }
    }
    parent.join(format!(".suhina-restore-{}", std::process::id()))
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))]
fn copy_restored_tree(from: &Path, to: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(from).map_err(|error| format!("{}: {error}", from.display()))?;
    let kind = meta.file_type();
    if kind.is_symlink() {
        let target = std::fs::read_link(from).map_err(|error| format!("{}: {error}", from.display()))?;
        return std::os::unix::fs::symlink(&target, to).map_err(|error| format!("{}: {error}", to.display()));
    }
    if kind.is_dir() {
        std::fs::create_dir(to).map_err(|error| format!("{}: {error}", to.display()))?;
        let entries = std::fs::read_dir(from).map_err(|error| format!("{}: {error}", from.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", from.display()))?;
            copy_restored_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        std::fs::set_permissions(to, meta.permissions()).map_err(|error| format!("{}: {error}", to.display()))?;
        return Ok(());
    }
    if kind.is_file() {
        std::fs::copy(from, to).map_err(|error| format!("{}: {error}", to.display()))?;
        std::fs::set_permissions(to, meta.permissions()).map_err(|error| format!("{}: {error}", to.display()))?;
        return Ok(());
    }
    Err(format!("{}: an unknown kind of file cannot be restored", from.display()))
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))]
fn remove_trash_source(path: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if meta.is_dir() {
        std::fs::remove_dir_all(path).map_err(|error| format!("{}: {error}", path.display()))
    } else {
        std::fs::remove_file(path).map_err(|error| format!("{}: {error}", path.display()))
    }
}

/// Moves `paths` to the system's Trash (Recycle Bin on Windows, the freedesktop trash on Linux),
/// putting back what moved if a later path fails, and returning a handle that can put them back
/// if metadata cleanup fails later.
#[cfg(not(target_os = "macos"))]
pub(crate) fn system_trash(paths: &[PathBuf]) -> Result<Trashed, String> {
    let context = trash::TrashContext::default();
    #[cfg(any(
        target_os = "windows",
        all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android"))
    ))]
    {
        let before: std::collections::HashSet<_> =
            trash::os_limited::list().map_err(|error| error.to_string())?.into_iter().map(|item| item.id).collect();
        let moved = {
            let restore_before = &before;
            trash_with_rollback(
                paths,
                |path| {
                    let key = trash_key(path)?;
                    context
                        .delete(path)
                        .map_err(|error| format!("{} could not be moved to the Trash: {error}", path.display()))?;
                    Ok(key)
                },
                |key| restore_trash_key(key, restore_before),
            )?
        };
        Ok(Trashed::new(move || put_back_all(moved, |key| restore_trash_key(key, &before))))
    }
    #[cfg(not(any(
        target_os = "windows",
        all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android"))
    )))]
    {
        context.delete_all(paths.iter()).map_err(|error| error.to_string())?;
        Ok(Trashed::none())
    }
}

/// `device.deletePreset`: a user preset the library carries goes to the system's Trash, with
/// the sibling `<name>.assets/` folder a collected Instrument preset keeps its source in; the
/// browser forgets its pin, recent places and tags. Stock presets and preset files in other
/// folders stay ([ADR 0036] › 5, [#1870]).
fn delete_preset(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let key = Args::new(params).text("preset")?;
    let item = Item::parse(key).ok_or("preset must be a library item's path")?;
    let path = match item {
        Item::File(path) => path,
        Item::Voice(..) => return Err("a preset bank voice cannot be deleted; name its preset file".into()),
        Item::Stock(_) => return Err("stock presets ship with Suhina and cannot be deleted".into()),
        Item::Device(_) | Item::Plugin(_) => return Err("only a user preset file can be deleted".into()),
    };
    let base = projects.library_base().ok_or("the library's folder is not set")?.to_path_buf();
    let preset = user_preset(&base, &path).map_err(CommandError::new)?;
    let preset_path = preset.path.display().to_string();
    let mut paths = vec![preset.path.clone()];
    let assets = std::fs::symlink_metadata(&preset.assets).ok().filter(|meta| meta.file_type().is_dir()).map(|_| {
        paths.push(preset.assets.clone());
        preset.assets.display().to_string()
    });
    let undo = projects.trash_preset_paths(&paths).map_err(CommandError::new)?;
    if let Err(message) = projects.file_library_mut().forget(&preset.path) {
        return match undo.put_back() {
            Ok(()) => Err(message.into()),
            Err(restore) => Err(format!("{message}; could not put the preset back from the Trash: {restore}").into()),
        };
    }
    projects.forget_preset_steps(&preset.path);
    let library = projects.file_library_mut();
    let roots: Vec<PathBuf> =
        library.folders().into_iter().map(|folder| folder.path).filter(|root| preset.path.starts_with(root)).collect();
    for root in roots {
        library.refresh(Some(&root)).map_err(CommandError::new)?;
    }
    Ok(json!({
        "preset": preset_path,
        "name": preset.name,
        "device": preset.device,
        "assets": assets,
    }))
}

/// What a search in a list (pinned, recent, a color tag) looks through besides the item's name: its
/// path, and for a preset what it says about itself, as the search of everything does.
fn path_and_details(projects: &mut Projects, found: &Found, path: String, words: &[String]) -> String {
    // With nothing searched for, no file is read.
    if words.is_empty() {
        return path;
    }
    match &found.item {
        Item::Stock(key) => match suhina_device_registry::stock_preset(key) {
            Some(stock) => format!("{path} {}", stock.details.search_text()),
            None => path,
        },
        Item::File(file) if path.ends_with(".preset.suhina") => {
            format!("{path} {}", projects.preset_details(file).search_text())
        }
        _ => path,
    }
}

/// [`search_items`] up to where it looks through the files.
pub fn prepare_search(
    projects: &mut Projects,
    text: &str,
    category: Category,
    place: Option<&str>,
    tags: &[u32],
    limit: usize,
) -> Result<PreparedSearch, CommandError> {
    let limit = if limit == 0 { suhina_library::MAX_RESULTS } else { limit.min(suhina_library::MAX_RESULTS) };
    let words = suhina_library::words(text);
    let tagged =
        |library: &mut Library, key: &str| tags.is_empty() || library.item_tags(key).iter().any(|t| tags.contains(t));
    // A tag's place lists its items named first, whatever kind they are; a pin's place keeps
    // the pins' order, a recent group the recency.
    let sorted_by_name = place.is_some_and(|p| p.starts_with("tag:"));
    if let Some(keys) = listed_keys(projects, place)? {
        let mut out = Vec::new();
        for key in keys {
            let Some(item) = Item::parse(&key) else { continue };
            let Some((found, path)) = describe(projects, item) else { continue };
            if fits(&found, category)
                && suhina_library::rank(&words, &found.name, &path_and_details(projects, &found, path, &words))
                    .is_some()
                && tagged(projects.file_library_mut(), &key)
            {
                out.push(found);
            }
            // A place that does not sort before the cut can stop at it: the order is the
            // keys' own, so the first `limit` that fit are the answer ([#1250] review). A
            // tag's place sorts first, and a cut before the sort would rank `/a/Zebra`
            // over `/z/Apple` (#1196).
            if !sorted_by_name && out.len() >= limit {
                break;
            }
        }
        // A place that sorts by name sorts before the limit: a cut in key order would
        // rank `/a/Zebra` over `/z/Apple` (#1196).
        if sorted_by_name {
            out.sort_by(Found::compare_name);
        }
        out.truncate(limit);
        return Ok(PreparedSearch {
            listed: Some(out),
            ranked: Vec::new(),
            files: None,
            words,
            limit,
            presets_of: None,
        });
    }
    let within = place.map(PathBuf::from);
    let presets_of = projects.library_base().filter(|_| within.is_none()).map(Path::to_path_buf);
    let mut ranked: Vec<(u8, Found)> = Vec::new();
    // Built-in effects and instruments, and plug-ins, unless a folder is the place.
    if within.is_none() {
        // A drum kit is a device group, not a registry entry: it has a synthetic item so the
        // search and quick-add find the row the browser's tree shows.
        let drum_kit = Found {
            item: Item::Device("drum-kit".into()),
            name: "Drum Kit".into(),
            kind: "instrument",
            detail: None,
            plugin: false,
            format: None,
            folder: None,
        };
        if let Some(rank) = suhina_library::rank(&words, "Drum Kit", "drum-kit")
            && fits(&drum_kit, category)
            && tagged(projects.file_library_mut(), &drum_kit.item.key())
        {
            ranked.push((rank, drum_kit));
        }
        for info in suhina_device_registry::DEVICES {
            let kind = role_name(info.role);
            let found = Found {
                item: Item::Device(info.id.to_string()),
                name: info.name.to_string(),
                kind,
                detail: None,
                plugin: false,
                format: None,
                folder: None,
            };
            if let Some(rank) = suhina_library::rank(&words, &info.name, &info.id)
                && fits(&found, category)
                && tagged(projects.file_library_mut(), &found.item.key())
            {
                ranked.push((rank, found));
            }
        }
        // The library's own presets (`device.savePreset` wrote them) find a search like the
        // stock ones do, so search and quick-add find what the browser's tree lists
        // ([ADR 0036] › 5): the shared walk reads the Presets folder once for both
        // ([ADR 0036] › 5, the review), so a change to the naming cannot leave the tree and
        // the search disagreeing.
        let mut twins: Vec<&'static str> = Vec::new();
        if let Some(base) = projects.library_base().map(Path::to_path_buf) {
            for (device, path, stem) in user_presets(&base) {
                // The path is no name a person gave it: a search for "user" would find them all.
                let twin = projects.browser.preset_details.twin(&path);
                let haystack = format!("{device} {}", projects.preset_details(&path).search_text());
                let found = Found {
                    item: Item::File(path),
                    name: stem,
                    kind: "preset",
                    detail: None,
                    plugin: false,
                    format: None,
                    folder: None,
                };
                if let Some(rank) = suhina_library::rank(&words, &found.name, &haystack)
                    && fits(&found, category)
                    && tagged(projects.file_library_mut(), &found.item.key())
                {
                    twins.extend(twin);
                    ranked.push((rank, found));
                }
            }
        }
        // One the person has as their own too, the same name and sound, is listed once: theirs.
        for stock in suhina_device_registry::stock_presets().iter().filter(|stock| !twins.contains(&stock.key)) {
            let found = Found {
                item: Item::Stock(stock.key.to_string()),
                name: stock.preset.name.clone(),
                kind: "preset",
                detail: None,
                plugin: false,
                format: None,
                folder: None,
            };
            if let Some(rank) = suhina_library::rank(&words, &stock.preset.name, &stock.details.search_text())
                && fits(&found, category)
                && tagged(projects.file_library_mut(), &found.item.key())
            {
                ranked.push((rank, found));
            }
        }
        let env = projects.plugin_env();
        for (plugin, name) in env.catalog.listed_plugins() {
            let kind = if crate::is_instrument(plugin) { "instrument" } else { "effect" };
            let found = Found {
                item: Item::Plugin(plugin.spec()),
                name,
                kind,
                detail: Some(format!("{} {}", plugin.format(), plugin.vendor).trim().to_string()),
                plugin: true,
                format: Some(plugin.plugin_format()),
                folder: None,
            };
            if let Some(rank) =
                suhina_library::rank(&words, &plugin.name, &format!("{} {}", found.name, plugin_haystack(plugin)))
                && fits(&found, category)
                && tagged(projects.file_library_mut(), &found.item.key())
            {
                ranked.push((rank, found));
            }
        }
    }
    let kinds = category.file_kinds();
    let files = (!kinds.is_empty()).then(|| {
        let query = Query { text: text.to_string(), kinds: kinds.to_vec(), within, tags: tags.to_vec(), limit };
        let library = projects.file_library_mut();
        library.poll();
        library.prepare_search(&query)
    });
    Ok(PreparedSearch { listed: None, ranked, files, words, limit, presets_of })
}

fn search(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let words = match Args::new(params).value("text") {
        None => "",
        Some(v) => v.as_str().ok_or("text must be a text")?,
    };
    let category = match optional_text(params, "category")? {
        None => Category::All,
        Some(c) => {
            Category::parse(c).ok_or("category must be all, samples, midi, instruments, effects, presets or plugins")?
        }
    };
    let place = optional_text(params, "place")?;
    let tags: Vec<u32> = match Args::new(params).value("tags") {
        None => Vec::new(),
        Some(v) => v
            .as_array()
            .ok_or("tags must be a list of tag names or ids")?
            .iter()
            .map(|t| match t {
                // A tag by its name, or by `#<id>` ([#1254]).
                Value::String(given) => resolve_tag_param(projects, given)
                    .ok_or_else(|| format!("there is no tag {given:?}; library.tags lists them")),
                Value::Number(n) => {
                    resolve_tag_param(projects, &format!("#{}", n)).ok_or_else(|| format!("there is no tag {};", n))
                }
                _ => Err("tags must be a list of tag names or ids".into()),
            })
            .collect::<Result<_, _>>()?,
    };
    let limit = match Args::new(params).value("limit") {
        None => 0,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n >= 1)
            .ok_or("limit must be a whole number from 1")?,
    };
    let found = search_items(projects, words, category, place, &tags, limit)?;
    let library = projects.file_library_mut();
    let items: Vec<Value> = found.iter().map(|f| f.to_json(library)).collect();
    Ok(json!({ "items": items }))
}

fn info(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let key = Args::new(params).text("item")?;
    let item = Item::parse(key).ok_or("item must be a path or an item key")?;
    let tags = projects.file_library_mut().item_tags(&item.key());

    let mut out = match &item {
        Item::Device(id) => {
            if id == "drum-kit" {
                json!({ "kind": "instrument", "name": "Drum Kit" })
            } else {
                let info = suhina_device_registry::info(id)
                    .ok_or_else(|| format!("no built-in effect or instrument {id:?}"))?;
                json!({ "kind": role_name(info.role), "name": info.name })
            }
        }
        Item::Plugin(spec) => {
            let env = projects.plugin_env();
            let plugin = env
                .catalog
                .plugins()
                .find(|p| p.spec() == *spec || p.name == *spec)
                .ok_or_else(|| format!("no plug-in {spec:?} in the catalog"))?;
            json!({
                "kind": if crate::is_instrument(plugin) { "instrument" } else { "effect" },
                "name": plugin.name, "vendor": plugin.vendor, "format": plugin.format(), "version": plugin.version,
            })
        }
        Item::Stock(key) => {
            let stock = suhina_device_registry::stock_preset(key).ok_or_else(|| format!("no stock preset {key:?}"))?;
            let mut out = json!({ "kind": "preset", "name": stock.preset.name, "device": stock.preset.device });
            put_details(&mut out, &stock.details);
            out
        }
        Item::File(path) | Item::Voice(path, _) => file_info(path, &item)?,
    };
    out["item"] = json!(item.key());
    out["tags"] = json!(tags);
    Ok(out)
}

/// Puts what a preset says about itself into `library.info`'s answer. `tags` there are the
/// browser's color tags, so the preset's own are `preset_tags`.
fn put_details(out: &mut Value, details: &suhina_device_registry::PresetDetails) {
    out["author"] = json!(details.author);
    out["artist"] = json!(details.artist);
    out["description"] = json!(details.description);
    out["preset_tags"] = json!(details.tags);
}

/// After `device.savePreset`: the files are read again, and an author the save gave is the one the
/// next new preset gets.
pub(crate) fn preset_written(projects: &mut Projects, saved: &Value, params: &Value) {
    projects.browser.preset_details.clear();
    let replaced = projects.sessions_mut().find_map(|session| session.replaced_preset.take());
    if let Some((path, old)) = replaced
        && saved["preset"].as_str().is_some_and(|saved| Path::new(saved) == path)
        && let Ok(new) = suhina_fs::read_plain(&path, suhina_project_file::MAX_GROUP_PRESET_BYTES)
    {
        projects.follow_new_sound(&path, &old, &new);
    }
    if Args::new(params).has("author")
        && let Some(path) = saved["preset"].as_str()
    {
        let author = projects.preset_details(Path::new(path)).author.clone();
        // Remembering is a help, not the save: a browser.json that cannot be written loses only it.
        let _ = projects.file_library_mut().set_preset_author(&author);
    }
}

/// `device.setPresetDetails` ([ADR 0014] › Amendment: preset version 4): what one of the person's
/// own presets says about itself, and nothing else in its file. The answer holds the details it had
/// (`before`), so a caller can put them back with the same command.
fn set_preset_details(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let key = Args::new(params).text("preset")?;
    let path = match Item::parse(key).ok_or("preset must be a library item's path")? {
        Item::File(path) => path,
        Item::Stock(_) => return Err("a preset that ships with Suhina is read only".into()),
        _ => return Err("only one of your own preset files can be changed".into()),
    };
    if !["author", "artist", "description", "tags"].iter().any(|field| Args::new(params).has(field)) {
        return Err("give at least one of author, artist, description and tags".into());
    }
    let base = projects.library_base().ok_or("the library's folder is not set")?.to_path_buf();
    let preset = user_preset(&base, &path).map_err(CommandError::new)?;
    let before = crate::preset_folders::preset_file_details(&path).map_err(CommandError::new)?;
    let details = crate::preset_folders::given_details(params, before.clone())?;
    if details != before {
        let max = suhina_project_file::MAX_GROUP_PRESET_BYTES;
        let data = suhina_fs::read_plain(&path, max).map_err(|e| e.message(&path, max))?;
        let bytes = crate::preset_folders::with_details(&data, &details).map_err(CommandError::new)?;
        // Taken back with `preset.undo`, as every change to what presets say is.
        projects.change_preset(&path, &before, &details, (data, bytes))?;
        if details.author != before.author {
            let _ = projects.file_library_mut().set_preset_author(&details.author);
        }
    }
    let mut out = crate::preset_folders::details_json(&details);
    out["preset"] = json!(preset.path.display().to_string());
    out["name"] = json!(preset.name);
    out["device"] = json!(preset.device);
    out["before"] = crate::preset_folders::details_json(&before);
    Ok(out)
}

/// Samples longer than this are not analysed for their tempo.
const DETECT_SECONDS: f64 = 60.0;

/// What `library.info` says about a file; the window's preview strip shows the same.
pub fn file_info(path: &Path, item: &Item) -> Result<Value, CommandError> {
    let kind = item.file_kind().ok_or_else(|| format!("{}: not a file the browser lists", path.display()))?;
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = json!({ "kind": file_kind_name(kind), "name": name, "size": size });
    match kind {
        FileKind::Sample | FileKind::Stems => {
            let info = suhina_media::info::sample_info(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut tempo = info.tempo;
            if tempo.is_none() && info.duration_seconds.is_some_and(|d| d <= DETECT_SECONDS) {
                tempo = suhina_media::decode_file(path).ok().and_then(|data| {
                    suhina_media::tempo::detect(&data)
                        .map(|bpm| suhina_media::info::Tempo { bpm, source: suhina_media::info::TempoSource::Detected })
                });
            }
            out["seconds"] = json!(info.duration_seconds);
            out["sample_rate"] = json!(info.sample_rate);
            out["channels"] = json!(info.channels);
            out["bpm"] = json!(tempo.map(|t| t.bpm));
            out["bpm_from"] = json!(tempo.map(|t| t.source.name()));
            out["key"] = json!(info.key);
            if kind == FileKind::Stems {
                let stems = suhina_media::stems::read_info(path).map_err(|e| format!("{}: {e}", path.display()))?;
                out["stems"] = json!(stems
                    .stems
                    .iter()
                    .map(|s| json!({ "name": s.name, "color": s.color.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")) }))
                    .collect::<Vec<_>>());
                out["mastering"] = json!(
                    suhina_media::stems::mastering_devices(&stems)
                        .iter()
                        .map(|d| json!({ "device": d.id, "enabled": d.enabled }))
                        .collect::<Vec<_>>()
                );
            }
        }
        FileKind::Midi => {
            let midi = suhina_media::midi::read_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let tracks: Vec<Value> = midi
                .tracks
                .iter()
                .map(|t| json!({ "name": t.name, "notes": t.notes.len(), "beats": t.end() }))
                .collect();
            out["bpm"] = json!(midi.tempo_bpm);
            out["tracks"] = json!(tracks);
        }
        FileKind::Preset => {
            // Read at most the group-preset cap plus one byte, so an oversized file is refused
            // by `read_group_preset` without being loaded whole.
            let mut data = Vec::new();
            std::fs::File::open(path)
                .and_then(|file| {
                    file.take((suhina_project_file::MAX_GROUP_PRESET_BYTES as u64) + 1).read_to_end(&mut data)
                })
                .map_err(|e| format!("{}: {e}", path.display()))?;
            // A drum kit preset is a group preset, not the device format `preset_voices`
            // reads; its metadata is the kit itself.
            if let Some(kit) =
                suhina_project_file::read_group_preset(&data).map_err(|e| format!("{}: {e}", path.display()))?
            {
                out["device"] = json!("drum-kit");
                out["voices"] = json!([]);
                out["kit"] = json!(kit.name);
                put_details(&mut out, &crate::preset_folders::preset_file_details(path).map_err(CommandError::new)?);
                return Ok(out);
            }
            let voices =
                suhina_device_registry::preset_voices(&data).map_err(|e| format!("{}: {e}", path.display()))?;
            let preset = suhina_device_registry::preset(&data, 1).map_err(|e| format!("{}: {e}", path.display()))?;
            out["device"] = json!(preset.device);
            out["voices"] =
                json!(voices.iter().map(|(n, name)| json!({ "voice": n, "name": name })).collect::<Vec<_>>());
            put_details(&mut out, &suhina_device_registry::preset_details(&data).unwrap_or_default());
            if let Item::Voice(_, voice) = item {
                out["voice"] = json!(voice);
            }
        }
        FileKind::PluginPreset if suhina_plugins::preset_file::own(path).is_some() => {
            // Identify the target by extension without decoding the preset during a listing.
            let own = suhina_plugins::preset_file::own(path);
            out["format"] = json!("own");
            out["shape"] = json!("preset");
            out["plugin"] = json!(own.map(|own| own.vst3));
            out["plugin_name"] = json!(own.map(|own| own.plugin));
        }
        FileKind::PluginPreset => {
            use std::io::Read as _;
            let mut head = Vec::new();
            std::fs::File::open(path)
                .and_then(|file| file.take(suhina_plugins::preset_file::HEAD as u64).read_to_end(&mut head))
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let preset = suhina_plugins::preset_file::describe(&head)
                .ok_or_else(|| format!("{}: not a VST2 program or bank or a VST3 preset", path.display()))?;
            out["format"] = json!(preset.format);
            out["shape"] = json!(preset.shape);
            out["plugin"] = json!(preset.plugin);
            out["programs"] = json!(preset.programs);
        }
        FileKind::Project => {}
        FileKind::Effect => {
            let graph =
                suhina_device_sdk::DeviceGraph::read_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            out["id"] = json!(graph.id);
            out["role"] = json!("audio_effect");
        }
    }
    Ok(out)
}

fn pinned(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({ "items": projects.file_library_mut().pinned() }))
}

fn pin(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let key = Args::new(params).text("item")?;
    let item = Item::parse(key).ok_or("item must be a path or an item key")?;
    let pinned = projects.file_library_mut().pin(&item.key()).map_err(CommandError::new)?;
    Ok(json!({ "item": item.key(), "pinned": true, "changed": pinned }))
}

/// The most files one `library.copyTo` copies.
const MAX_COPIES: usize = 4096;
/// The most numbered names tried for one file before it is given up.
const MAX_COPY_NAMES: u32 = 9999;

/// `library.copyTo` (#865): each file into `folder` under its own name, or the first numbered
/// one free there. A copy is made with a file that must not exist yet, so nothing in the folder
/// is ever overwritten, even by a file that appeared meanwhile.
fn copy_to(_projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let folder = PathBuf::from(Args::new(params).text("folder")?);
    if !folder.is_dir() {
        return Err(format!("{} is not a folder that exists", folder.display()).into());
    }
    let items =
        Args::new(params).value("items").and_then(Value::as_array).ok_or("items must be a list of file paths")?;
    if items.is_empty() || items.len() > MAX_COPIES {
        return Err(format!("items must list from 1 to {MAX_COPIES} files").into());
    }
    let (mut copied, mut missing, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for item in items {
        let from = PathBuf::from(item.as_str().ok_or("items must be a list of file paths")?);
        if !from.is_file() {
            missing.push(from.display().to_string());
            continue;
        }
        match copy_into(&from, &folder) {
            Ok(to) => copied.push(json!({ "from": from.display().to_string(), "to": to.display().to_string() })),
            Err(e) => failed.push(json!({ "file": from.display().to_string(), "error": e })),
        }
    }
    Ok(json!({ "folder": folder.display().to_string(), "copied": copied, "missing": missing, "failed": failed }))
}

/// `library.moveTo` (#943): each file into `folder` under its own name, or the first numbered
/// one free there, as `library.copyTo` names them. A file already in that folder, one gone, or one
/// an open project plays is left where it is and listed.
fn move_to(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let folder = PathBuf::from(Args::new(params).text("folder")?);
    if !folder.is_dir() {
        return Err(format!("{} is not a folder that exists", folder.display()).into());
    }
    let items =
        Args::new(params).value("items").and_then(Value::as_array).ok_or("items must be a list of file paths")?;
    if items.is_empty() || items.len() > MAX_COPIES {
        return Err(format!("items must list from 1 to {MAX_COPIES} files").into());
    }
    let in_use: Vec<PathBuf> =
        projects.ids().into_iter().filter_map(|id| projects.get(id)).flat_map(Session::loaded_audio_paths).collect();
    let (mut moved, mut missing, mut kept, mut failed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for item in items {
        let from = PathBuf::from(item.as_str().ok_or("items must be a list of file paths")?);
        if !from.is_file() {
            missing.push(from.display().to_string());
            continue;
        }
        let here = from.parent().is_some_and(|p| same_place(p, &folder));
        if here || in_use.iter().any(|p| same_place(p, &from)) {
            kept.push(from.display().to_string());
            continue;
        }
        match move_into(&from, &folder) {
            Ok(to) => {
                projects.file_library_mut().relocate(&from, &to).map_err(CommandError::new)?;
                moved.push(json!({ "from": from.display().to_string(), "to": to.display().to_string() }));
            }
            Err(e) => failed.push(json!({ "file": from.display().to_string(), "error": e })),
        }
    }
    Ok(json!({
        "folder": folder.display().to_string(),
        "moved": moved,
        "missing": missing,
        "kept": kept,
        "failed": failed,
    }))
}

/// Whether two paths name the same file or folder, as the system resolves them.
fn same_place(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Moves `from` into `folder` under the first of its name, `name 2`, … not taken: renamed when
/// both are on one drive, else copied and the original removed once the copy is whole.
fn move_into(from: &Path, folder: &Path) -> Result<PathBuf, String> {
    let stem = from.file_stem().map(|s| s.to_string_lossy().into_owned()).ok_or("the file has no name")?;
    let extension = from.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let free = (1..=MAX_COPY_NAMES)
        .map(|n| if n == 1 { format!("{stem}{extension}") } else { format!("{stem} {n}{extension}") })
        .map(|name| folder.join(name))
        .find(|to| !to.exists())
        .ok_or_else(|| format!("no free name for {stem}{extension} in {}", folder.display()))?;
    if std::fs::rename(from, &free).is_ok() {
        return Ok(free);
    }
    let to = copy_into(from, folder)?;
    if let Err(e) = std::fs::remove_file(from) {
        let _ = std::fs::remove_file(&to);
        return Err(e.to_string());
    }
    Ok(to)
}

/// Copies `from` into `folder` under the first of its name, `name 2`, `name 3`, … not taken.
fn copy_into(from: &Path, folder: &Path) -> Result<PathBuf, String> {
    let stem = from.file_stem().map(|s| s.to_string_lossy().into_owned()).ok_or("the file has no name")?;
    let extension = from.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut source = std::fs::File::open(from).map_err(|e| e.to_string())?;
    for n in 1..=MAX_COPY_NAMES {
        let name = if n == 1 { format!("{stem}{extension}") } else { format!("{stem} {n}{extension}") };
        let to = folder.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(mut target) => {
                if let Err(e) = std::io::copy(&mut source, &mut target) {
                    drop(target);
                    let _ = std::fs::remove_file(&to);
                    return Err(e.to_string());
                }
                return Ok(to);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!("no free name for {stem}{extension} in {}", folder.display()))
}

fn set_plugins_view(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).text("view")?;
    let view = suhina_library::store::PluginsView::parse(name)
        .ok_or_else(|| CommandError::new("view must be instruments or effects".into()))?;
    projects.file_library_mut().set_plugins_view(view).map_err(CommandError::new)?;
    Ok(json!({ "view": view.name() }))
}

fn unpin(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let key = Args::new(params).text("item")?;
    let item = Item::parse(key).ok_or("item must be a path or an item key")?;
    let changed = projects.file_library_mut().unpin(&item.key()).map_err(CommandError::new)?;
    Ok(json!({ "item": item.key(), "pinned": false, "changed": changed }))
}

fn recent(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let library = projects.file_library_mut();
    match optional_text(params, "group")? {
        Some(name) => {
            let group = Group::parse(name)
                .ok_or("group must be projects, samples, midi, instruments, effects, plugins or presets")?;
            Ok(json!({ group.name(): library.recent(group) }))
        }
        None => {
            let mut out = serde_json::Map::new();
            for group in Group::ALL {
                out.insert(group.name().to_string(), json!(library.recent(group)));
            }
            Ok(Value::Object(out))
        }
    }
}

fn tags(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    // The tags and folders, each with its id, in the order the section shows ([#1254]).
    let library = projects.file_library_mut();
    let forest = library.tags();
    let list: Vec<Value> = collect_tag_json(&forest, None);
    let folders: Vec<Value> = suhina_library::store::folders_iter(&forest)
        .map(|f| {
            json!({
                "id": f.id, "name": f.name, "open": f.open,
                "parent": suhina_library::store::find_entry_parent(&forest, f.id).and_then(|(p, _)| p),
            })
        })
        .collect();
    let tagged: serde_json::Map<String, Value> = library.tagged().into_iter().map(|(k, v)| (k, json!(v))).collect();
    let sections = library.sections();
    Ok(json!({ "tags": list, "folders": folders, "tagged": tagged, "limit": library.tag_limit(),
        "sections": sections.iter().map(|s| json!({ "kind": s.kind.name(), "open": s.open })).collect::<Vec<_>>() }))
}

/// The tags of the forest in the order shown, each with the folder it sits in: a level's
/// folders' tags ahead of its own tags, as the sidebar's rows go ([#1254] › Tag folders).
fn collect_tag_json(tree: &[suhina_library::TagEntry], parent: Option<u32>) -> Vec<Value> {
    let mut out = Vec::new();
    for entry in tree {
        if let suhina_library::TagEntry::Folder { folder, tags } = entry {
            out.extend(collect_tag_json(tags, Some(folder.id)));
        }
    }
    for entry in tree {
        if let suhina_library::TagEntry::Tag(tag) = entry {
            out.push(json!({
                "id": tag.id, "name": tag.name, "color": tag.color, "folder": parent,
            }));
        }
    }
    out
}

fn set_tag(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    // What the command asks is agreed before anything runs: the limit's form, and the
    // folder a make lands in ([#1254] review). The limit goes in before the tag's own
    // work, so a raise makes past the library's own wall — `{"name":"Extra","limit":65}`
    // at the 64 tags makes, where the old limit refused both. A tag work that fails
    // rolls that limit back, so the one command lands whole or refuses whole ([#1254]
    // review: a make behind a lowered limit is refused with nothing half in).
    let limit = Args::new(params).value("limit").filter(|v| !v.is_null());
    let parsed_limit = match &limit {
        Some(limit) => match limit.as_u64().and_then(|n| usize::try_from(n).ok()) {
            Some(n) if (1..=suhina_library::MAX_TAG_LIMIT).contains(&n) => Some(n),
            _ => return Err("the tag limit is from 1 to 1024".into()),
        },
        None => None,
    };
    let folder = match optional_text(params, "folder")? {
        Some(given) => Some(resolve_folder_param(projects, given).map_err(CommandError::new)?),
        None => None,
    };
    let mut raised = None;
    if let Some(max) = parsed_limit {
        let old = projects.file_library_mut().tag_limit();
        if old != max {
            projects.file_library_mut().set_tag_limit(max).map_err(CommandError::new)?;
            raised = Some(old);
        }
    }
    let work = |projects: &mut Projects| -> Result<Value, CommandError> {
        // The limit applied before this runs is its own turn: the nothing form refuses
        // when no limit and no tag came with it ([#1254] review).
        let mut done = parsed_limit.is_some();
        match tag_param(projects, params)? {
            // A tag by its id or name, changed, or created from the named colors when the name
            // is not one yet ([#1254]):
            Some(SetTagGiven::Tag((id, rename))) => {
                if folder.is_some() {
                    // A tag the library has takes no `folder`: where it goes is
                    // `library.moveTag`'s ([#1254] review).
                    return Err("a tag the library has takes no folder; give its moves to library.moveTag".into());
                }
                if let Some(renamed) = rename {
                    projects.file_library_mut().rename_tag(id, &renamed).map_err(CommandError::new)?;
                }
                if let Some(color) = optional_text(params, "color")? {
                    projects.file_library_mut().set_tag_color(id, Some(color)).map_err(CommandError::new)?;
                }
                done = true;
            }
            // A name the `id` carried that no tag has: made from the store's make, which holds
            // the same turn for `rename` and lands in the `folder` when one is asked ([#1254]
            // review).
            Some(SetTagGiven::Name(name)) => {
                projects
                    .file_library_mut()
                    .set_tag(&name, optional_text(params, "color")?, optional_text(params, "rename")?, folder)
                    .map_err(CommandError::new)?;
                done = true;
            }
            // The `name` param is the id-keep's own: read as soon as no id gave, so a limit and
            // a make can come in the one command ([#1254] review: the word forms keep their own
            // work beside the limit's).
            None => {
                if let Some(name) = optional_text(params, "name")? {
                    projects
                        .file_library_mut()
                        .set_tag(name, optional_text(params, "color")?, optional_text(params, "rename")?, folder)
                        .map_err(CommandError::new)?;
                    done = true;
                }
            }
        }
        if !done {
            return Err("give a tag's id or name, a tag folder's, or a limit".into());
        }
        tags(projects, &Value::Null)
    };
    match work(projects) {
        Ok(reply) => Ok(reply),
        Err(e) => {
            if let Some(old) = raised {
                let _ = projects.file_library_mut().set_tag_limit(old);
            }
            Err(e)
        }
    }
}

/// A `set_tag`'s `id` names a tag the library has, with its rename untouched, or a name
/// nothing has — created from rather than looked up ([#1254] review: the help keeps its
/// promise; a `#<id>` that is not one stays an error).
enum SetTagGiven {
    Tag((u32, Option<String>)),
    Name(String),
}

fn tag_param(projects: &mut Projects, params: &Value) -> Result<Option<SetTagGiven>, CommandError> {
    let rename = Args::new(params).value("rename").and_then(Value::as_str).map(str::to_string);
    match Args::new(params).value("id") {
        // An id's own, by number or `#<id>` ([#1254]: the UIs send the text form). A name
        // nothing has makes one instead; an id's own form that is not one refuses.
        Some(Value::String(given)) => {
            if let Some(id) = resolve_tag_param(projects, given) {
                return Ok(Some(SetTagGiven::Tag((id, rename))));
            }
            // The id's own shape (`#` over digits and nothing else, [#1254] review) that
            // is not one of the library's stays an error; other leading-# forms are
            // names, made and reached as names.
            if suhina_library::store::name_is_id_form(given) {
                return Err(format!("there is no tag {given:?}; library.tags lists them").into());
            }
            Ok(Some(SetTagGiven::Name(given.to_string())))
        }
        Some(given) => {
            let id = given.as_u64().ok_or("id must be a whole number")?;
            let id = u32::try_from(id).map_err(|_| "id must be a whole number")?;
            Ok(Some(SetTagGiven::Tag((id, rename))))
        }
        None => Ok(None),
    }
}

fn remove_tag(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let given: String = match Args::new(params).value("id").filter(|v| !v.is_null()) {
        Some(v) => v.as_str().map(|s| s.to_string()).ok_or_else(|| "id must be a tag's id or name".to_string())?,
        None => Args::new(params).text("name")?.to_string(),
    };
    let id = resolve_tag_param(projects, &given)
        .ok_or_else(|| format!("there is no tag {given:?}; library.tags lists them"))?;
    projects.file_library_mut().remove_tag(id).map_err(CommandError::new)?;
    Ok(json!({ "removed": given }))
}

fn tag(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let key = Args::new(params).text("item")?;
    let item = Item::parse(key).ok_or("item must be a path or an item key")?;
    let given = Args::new(params).text("tag")?;
    let on = Args::new(params).bool("on")?;
    let id = resolve_tag_param(projects, given)
        .ok_or_else(|| format!("there is no tag {given:?}; library.tags lists them"))?;
    let library = projects.file_library_mut();
    library.tag(&item.key(), id, on).map_err(CommandError::new)?;
    let tags = library.item_tags(&item.key());
    Ok(json!({ "item": item.key(), "tags": tags }))
}

/// The tag a `tag`-sounding param names: `#<id>` for the id's own, else the name (names are
/// unique, [#1254](https://github.com/suhina-daw/suhina-daw/issues/1254)). The id's form is
/// `#` over ASCII digits and nothing else, the shape no name may spell ([#1254] review:
/// `#+1` parsed as the id 1 and reached Red instead of the tag named so); any other text,
/// leading-# or not, is a name.
pub(crate) fn resolve_tag_param(projects: &mut Projects, given: &str) -> Option<u32> {
    if suhina_library::store::name_is_id_form(given) {
        let id = suhina_library::store::id_of_selector(given)?;
        let library = projects.file_library_mut();
        suhina_library::store::tag_by_id(&library.tags(), id).map(|_| id)
    } else {
        projects.file_library_mut().tag_id_of(given)
    }
}

/// Records what a successful command added to a project among the recent items
/// (`docs/spec/browser.md` › Sidebar).
pub(crate) fn record_use(library: &mut Library, recent: crate::Recent, params: &Value, result: &Value) {
    let mut record = |group: Group, item: String| {
        let _ = library.record(group, &item);
    };
    let device = |record: &mut dyn FnMut(Group, String), id: &str| {
        if id == "drum-kit" {
            record(Group::Instruments, "device:drum-kit".to_string());
        } else if let Some(info) = suhina_device_registry::info(id) {
            let group = if info.role == Role::Instrument { Group::Instruments } else { Group::Effects };
            record(group, format!("device:{id}"));
        }
    };
    let preset = |record: &mut dyn FnMut(Group, String), params: &Value| {
        if let Some(path) = Args::new(params).raw_str("preset") {
            let path = crate::files::absolute(Path::new(path)).display().to_string();
            let voice = Args::new(params).value("voice").and_then(Value::as_u64).unwrap_or(1);
            record(Group::Presets, if voice > 1 { format!("{path}#{voice}") } else { path });
        }
    };
    match recent {
        crate::Recent::Files => {
            let skipped: Vec<&str> = result["skipped"]
                .as_array()
                .map(|s| s.iter().filter_map(|x| x["path"].as_str()).collect())
                .unwrap_or_default();
            for path in params["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).rev() {
                if skipped.contains(&path) {
                    continue;
                }
                let absolute = crate::files::absolute(Path::new(path));
                let group = match suhina_media::info::kind_of(&absolute) {
                    Some(FileKind::Sample | FileKind::Stems) => Group::Samples,
                    Some(FileKind::Midi) => Group::Midi,
                    _ => continue,
                };
                record(group, absolute.display().to_string());
            }
        }
        crate::Recent::Device => {
            if let Some(key) = Args::new(params).raw_str("stock") {
                record(Group::Presets, format!("stock:{key}"));
            } else if let Some(path) = Args::new(params).raw_str("sd").or_else(|| Args::new(params).raw_str("faust")) {
                let absolute = crate::files::absolute(Path::new(path));
                let group = if result["device"]["instrument"].as_bool() == Some(true) {
                    Group::Instruments
                } else {
                    Group::Effects
                };
                record(group, absolute.display().to_string());
            } else if Args::new(params).has("preset") {
                preset(&mut record, params);
            } else if let Some(id) =
                Args::new(params).value("id").or_else(|| Args::new(params).value("device")).and_then(Value::as_str)
            {
                if id == "drum-kit" || suhina_device_registry::info(id).is_some() {
                    device(&mut record, id);
                } else if id == Args::new(params).raw_str("device").unwrap_or("") {
                    record(Group::Plugins, format!("plugin:{id}"));
                }
            }
        }
        crate::Recent::Kit => {
            record(Group::Instruments, "device:drum-kit".to_string());
        }
        crate::Recent::SdFile => {
            if let Some(path) = Args::new(params).raw_str("path") {
                let absolute = crate::files::absolute(Path::new(path));
                let group =
                    if result["instrument"].as_bool() == Some(true) { Group::Instruments } else { Group::Effects };
                record(group, absolute.display().to_string());
            }
        }
        crate::Recent::Plugin => {
            if let Some(name) = Args::new(params).raw_str("plugin") {
                record(Group::Plugins, format!("plugin:{name}"));
            }
        }
    }
}
/// The folder a folder-sounding param names: `#<id>` for the id's own, else the name
/// ([#1254](https://github.com/suhina-daw/suhina-daw/issues/1254) review: folder params know
/// folders only, so a tag of the same name does not shadow the folder). A name that more
/// than one folder has is refused: the forest order would pick one of them, and a
/// reordering would change which ([#1254] review), the id's own says which. The id's form is
/// the selectors' shape alone (`#` over ASCII digits); a folder named `#notes` or `#` is
/// reached by its name ([#1254] review). The paths' errors are the callers'.
pub(crate) fn resolve_folder_param(projects: &mut Projects, given: &str) -> Result<u32, String> {
    if suhina_library::store::name_is_id_form(given) {
        let id = suhina_library::store::id_of_selector(given)
            .ok_or_else(|| format!("there is no tag folder {given:?}; library.tags lists the folders"))?;
        let library = projects.file_library_mut();
        if suhina_library::store::folder_by_id(&library.tags(), id).is_some() {
            Ok(id)
        } else {
            Err(format!("there is no tag folder {given:?}; library.tags lists the folders"))
        }
    } else {
        let library = projects.file_library_mut();
        let matches: Vec<u32> =
            suhina_library::store::folders_iter(&library.tags()).filter(|f| f.name == given).map(|f| f.id).collect();
        match matches.as_slice() {
            [id] => Ok(*id),
            [] => Err(format!("there is no tag folder {given:?}; library.tags lists the folders")),
            more => Err(format!("there are {} tag folders named {given:?}; name it by its id (#<id>)", more.len())),
        }
    }
}

/// `library.addTagFolder` ([#1254](https://github.com/suhina-daw/suhina-daw/issues/1254)):
/// a folder of tags, unique among its own level's names, named when not asked.
pub(crate) fn add_tag_folder(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let parent = match optional_text(params, "parent")? {
        Some(given) => Some(resolve_folder_param(projects, given).map_err(CommandError::new)?),
        None => None,
    };
    let id = projects
        .file_library_mut()
        .add_tag_folder(optional_text(params, "name")?, parent)
        .map_err(CommandError::new)?;
    Ok(json!({ "folder": id }))
}

/// `library.renameTagFolder` ([#1254]: the name is unique among its own level).
pub(crate) fn rename_tag_folder(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let given = Args::new(params).text("folder")?;
    let id = resolve_folder_param(projects, given).map_err(CommandError::new)?;
    let renamed = Args::new(params).text("rename")?;
    projects.file_library_mut().rename_tag_folder(id, renamed).map_err(CommandError::new)?;
    Ok(json!({ "folder": id, "renamed": renamed }))
}

/// `library.removeTagFolder` ([#1254]: its tags and folders move up to its parent).
pub(crate) fn remove_tag_folder(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let given = Args::new(params).text("folder")?;
    let id = resolve_folder_param(projects, given).map_err(CommandError::new)?;
    let up = projects.file_library_mut().remove_tag_folder(id).map_err(CommandError::new)?;
    Ok(json!({ "removed": given, "up": up }))
}

/// `library.setFolderOpen` ([#1254]: each folder remembers whether it shows open).
pub(crate) fn set_folder_open(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let given = Args::new(params).text("folder")?;
    let id = resolve_folder_param(projects, given).map_err(CommandError::new)?;
    let open = Args::new(params).bool("open")?;
    projects.file_library_mut().set_tag_folder_open(id, open).map_err(CommandError::new)?;
    Ok(json!({ "folder": id, "open": open }))
}

/// `library.moveTag` ([#1254]): a tag or a tag folder moves under `folder` — the top
/// level when left out — at `position` of that level, clamped to its length.
pub(crate) fn move_tag(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let given = Args::new(params).text("id")?;
    // The id's own: the tag's own first, then the folder's — an ambiguous folder name
    // still refuses ([#1254] review).
    let id = match resolve_tag_param(projects, given) {
        Some(id) => id,
        None => resolve_folder_param(projects, given).map_err(CommandError::new)?,
    };
    let parent = match optional_text(params, "folder")? {
        Some(given) => Some(resolve_folder_param(projects, given).map_err(CommandError::new)?),
        None => None,
    };
    let position = match Args::new(params).value("position") {
        None => usize::MAX,
        Some(v) => v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("position must be a whole number")?,
    };
    projects.file_library_mut().move_tag_node(id, parent, position).map_err(CommandError::new)?;
    Ok(json!({ "moved": given, "folder": parent }))
}

/// `library.setSections` ([#1254] › Sidebar sections): the three movable sections in
/// the order given, each whether it shows open — as it already showed, so a collapse
/// survives a reordering ([#1254] review); a section left out of the command keeps what it
/// had, and Folders stays last whatever is asked.
pub(crate) fn set_sections(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let mut order: Vec<suhina_library::Section> = Vec::new();
    let current = projects.file_library_mut().sections();
    if let Some(list) = Args::new(params).value("order").and_then(Value::as_array) {
        for kind in list {
            let Some(kind) = kind.as_str().and_then(suhina_library::SectionKind::parse) else {
                return Err("order is the sections by name (pinned, tags, library), each once".into());
            };
            if order.iter().any(|s| s.kind == kind) {
                return Err("order is the sections by name (pinned, tags, library), each once".into());
            }
            order.push(
                current
                    .iter()
                    .find(|s| s.kind == kind)
                    .copied()
                    .unwrap_or(suhina_library::Section { kind, open: true }),
            );
        }
    }
    // Sections left out keep the order and the open state they had.
    for was in &current {
        if !order.iter().any(|s| s.kind == was.kind) {
            order.push(*was);
        }
    }
    projects.file_library_mut().set_sections(order).map_err(CommandError::new)?;
    tags(projects, &Value::Null)
}

/// `library.setSectionOpen` ([#1254] › Sidebar sections): whether a section shows open.
pub(crate) fn set_section_open(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let kind = optional_text(params, "section")?
        .and_then(suhina_library::SectionKind::parse)
        .ok_or("section is pinned, tags or library")?;
    let open = Args::new(params).bool("open")?;
    projects.file_library_mut().set_section_open(kind, open).map_err(CommandError::new)?;
    Ok(json!({ "section": kind.name(), "open": open }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Trash stand-in that moves files to a sibling `.fake-trash` folder and returns the
    /// handle to move them back.
    fn fake_restorable_trash(paths: &[PathBuf]) -> Result<Trashed, String> {
        let parent = paths.first().and_then(|path| path.parent()).ok_or("there are no paths to trash")?.to_path_buf();
        let stash = parent.join(".fake-trash");
        std::fs::create_dir_all(&stash).map_err(|error| error.to_string())?;
        let mut moved = Vec::new();
        for path in paths {
            let name = path.file_name().ok_or("a path has no name")?;
            let to = stash.join(name);
            std::fs::rename(path, &to).map_err(|error| error.to_string())?;
            moved.push((path.clone(), to));
        }
        Ok(Trashed::new(move || {
            for (from, to) in moved.into_iter().rev() {
                std::fs::rename(&to, &from).map_err(|error| error.to_string())?;
            }
            let _ = std::fs::remove_dir(&stash);
            Ok(())
        }))
    }

    /// If clearing the library's records fails after the Trash move, the preset and its assets
    /// go back and the records stay so the deletion can be retried.
    #[test]
    fn a_failed_library_save_puts_the_preset_and_assets_back() {
        let dir = std::env::temp_dir().join(format!("suhina-delete-preset-save-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let preset_folder = dir.join("Presets/utility");
        let preset = preset_folder.join("Check.utility.preset.suhina");
        let assets = preset_folder.join("Check.assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(&preset, b"preset").unwrap();
        std::fs::write(assets.join("source.wav"), b"source").unwrap();
        let settings = dir.join("settings");
        let mut projects = Projects::new();
        projects.set_file_library(Library::new(Some(settings.clone())));
        projects.set_library_base(dir.clone());
        projects.browser.preset_trash = Some(PresetTrash::Restorable(fake_restorable_trash));
        let key = preset.display().to_string();
        projects.execute("library.pin", &json!({ "item": &key })).unwrap();
        let blocked = settings.join("browser.json.saving");
        std::fs::create_dir_all(&blocked).unwrap();
        let error = projects.execute("device.deletePreset", &json!({ "preset": &key })).unwrap_err();
        assert!(error.message().contains("could not save"), "{}", error.message());
        assert_eq!(std::fs::read(&preset).unwrap(), b"preset", "the preset is back where it was");
        assert_eq!(std::fs::read(assets.join("source.wav")).unwrap(), b"source", "the assets stay");
        assert!(!preset_folder.join(".fake-trash").exists(), "the Trash kept nothing of it");
        assert!(projects.file_library_mut().pinned().contains(&key), "the pin stays for the retry");
        std::fs::remove_dir(&blocked).unwrap();
        projects.execute("device.deletePreset", &json!({ "preset": &key })).unwrap();
        assert!(!preset.exists() && !assets.exists());
        assert!(projects.file_library_mut().pinned().is_empty(), "the retry clears the pin");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_trash_puts_back_what_already_moved() {
        let dir = std::env::temp_dir().join(format!("suhina-trash-rollback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let live = dir.join("live");
        let trash = dir.join("trash");
        std::fs::create_dir_all(&live).unwrap();
        std::fs::create_dir_all(&trash).unwrap();
        let first = live.join("First.utility.preset.suhina");
        let second = live.join("First.assets");
        std::fs::write(&first, b"preset").unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("source.wav"), b"source").unwrap();

        let result = trash_with_rollback(
            &[first.clone(), second.clone()],
            |path| {
                if *path == second {
                    return Err("the Trash refused the assets folder".into());
                }
                let to = trash.join(path.file_name().ok_or("the path has no name")?);
                std::fs::rename(path, &to).map_err(|error| error.to_string())?;
                Ok((path.to_path_buf(), to))
            },
            |(from, to)| std::fs::rename(to, from).map_err(|error| error.to_string()),
        );
        let error = result.unwrap_err();
        assert!(error.contains("the Trash refused the assets folder"), "{error}");
        assert_eq!(std::fs::read(&first).unwrap(), b"preset", "the preset is back where it was");
        assert_eq!(std::fs::read(second.join("source.wav")).unwrap(), b"source", "the assets stay");
        assert!(std::fs::read_dir(&trash).unwrap().next().is_none(), "the Trash kept nothing of it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
