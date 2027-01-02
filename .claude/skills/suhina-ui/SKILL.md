---
name: suhina-ui
description: How Suhina's UI code (`crates/ui`, egui) is written and tested - where each view and menu lives, labels as the test API, theme tokens, menus with text fields, what has been seen of egui and kittest, the window test fixtures, and the checklist for adding a setting. Use when changing a view, a menu, a dialog, the Settings window or the theme, or writing or fixing a UI test.
---

Nothing below `crates/ui` knows egui, and the UI never changes a project itself: it pushes an
`Action` for a command (the [`suhina-commands`](../suhina-commands/SKILL.md) skill). Before
finishing, the checks of [`working-on-suhina`](../working-on-suhina/SKILL.md) apply.

## Where things are

- *What is on screen, in code*, at the top of `crates/ui/src/lib.rs`: the function that draws
  each part of the window and the one that handles its result.
- The views live in `crates/ui/src/<view>/` (`app/`, `arrangement/`, `browser/`, `detail/`,
  `session/`, `settings/`; `interaction/` has menus, drops and the keymap, and what several
  views share: the grid menu, the toolbars' icon buttons, a key's name and how far a timeline
  scrolls; `kit/` the theme, widgets and motion), with a module file beside each folder
  (`app.rs`, `browser.rs`, ...). A helper two views use goes in `interaction/`, not in one
  view's module for the other to reach into.
- *The window's layout* is one CSS grid on `window` (`kit/native_css/window.rs`, its default in
  `crates/theme-package/src/user-agent.css`): `App::window_input` (`app/window_layout.rs`) says
  which regions are there and the content sizes the app knows, and each bar and panel is drawn in
  the rectangle the grid gives it, input included. There is no other layout path: a region the
  grid gives no rectangle is not drawn. A strip that resizes something is a `kit::divider`.

## The house style

- **Labels are the test and accessibility API.** An interactive thing sets
  `widget_info(|| WidgetInfo::labeled(...))` with a label as a user would say it ("Launch Walk on
  Bass (scene 2)"). Tests find it with `get_by_label`, so keep labels stable.
- **Theme colors are variables and base-sheet rules**, never a raw `Color32` for a semantic
  color. The color variables are registered in `crates/theme-package/src/core.css` with Suhina
  Studio's values, and the base sheet (`crates/theme-package/src/base.css`) gives them to the
  elements; a view reads its colors from its element (`crate::kit::element`), so a theme's
  variable or its own rule reaches what it paints.
- **A change to what the views paint is checked in the built-in themes.** `suhina-theme-render`'s
  `painted` test digests what each scene paints in seven built-in themes, one for each way a theme
  is made (`theme_tests!` lists them; `apps/theme-render/tests/painted/`, one file per theme, shared by every system:
  the scenes are drawn as on Linux wherever they run). A drawing that differs is flagged, not
  failed: the test prints it, and CI lists it in the job summary with a warning and a diff of
  each flagged scene's paint listing against the base commit. Moving a view onto
  elements must flag nothing; a change meant to alter a look says why in its pull request. **Never
  record the digests in a branch** (`SUHINA_BLESS=1`, or committing `tests/painted/` or
  `tests/cut/`): the default branch records them after the merge, and CI fails a pull request that
  edits them, since two that did conflicted. Compare listings with `SUHINA_PAINTED_DUMP=<folder>`
  before and after. Text that differs between
  systems reads the window's system from `crate::kit::platform::current()`, never `cfg!(target_os)`,
  or the recording holds on one system only.
- **What a theme styles is an element** of the registry (`suhina_theme_package::elements`):
  enter it with `kit::element` (`KNOB.id("send").response(&response).attr(Checked, on).enter()`)
  and read its style with `el.style()`, `el.color_or(..)`, `el.background_or(..)` and the other
  readers of `Entered`, or paint its box with `el.paint(&painter, rect)` and draw its contents
  in the returned `content` (its box less its border and padding, the content box: lay children
  out there, not in the rect you painted). Keep `el` alive while they are drawn: when it is
  dropped, what they painted in its layer is cut at its padding box if it hides its overflow
  (regions do), and its outline is painted. A size worked out from what an element holds adds
  `el.insets()`; a size the user drags is the whole box. A bar or panel whose background is
  painted another way (window corners, artwork) uses `el.paint_border` for the rest of its box.
  `kit::element::overflow_cuts()` counts shapes such a cut hid (debug builds), for window tests
  that check a view stays inside its regions (`padded_regions_hold_their_views_inside…`). Give its
  states (`.attr`), pointer states and variables to the builder, before `.enter()`: its style
  is worked out as it is entered. A shared painter takes the caller's `&Entered`; nothing reads
  "the innermost scope". A setting a theme gives (`appearance`, `track-height`) is a registered
  property in `suhina_style::property`, read from its element's style. A new element goes in the
  registry first.
- **Kit widgets, not egui's** (AGENTS.md golden rule 15): a button is `widgets::button`, a field
  `widgets::text_input`, a value `widgets::number_input`/`percent_slider`, a switch
  `widgets::lit_toggle`, words `widgets::text_in`, and a menu's rows `kit::menu` (`item` for a
  choice, `command` for an action with its icon from `menu::icons`, its key and grayed state,
  `entry` for a row that is a name and has no icon, `toggle` for a check box,
  `submenu` (`Entry::icon` first when it holds commands), `heading`, `hint`, `note`, `separator`, `slider`) inside the menu egui opens; a row
  that needs more (a grayed choice, a key beside a check box, a value at its right end, a name
  read out apart from its words, a compact row, a submenu a click inside keeps open) is built
  with `menu::Entry`. A `menu::slider` includes a text input labelled `<name> value`.
  Keep its popup open on inside clicks. Enter commits a number within range at the drag step.
  Use `menu::slider_with_parser` for other notation such as Rate's `1/8T`, and `menu::named_slider`
  when one menu holds several sliders with the same caption. Every menu is drawn this way, the menu bar's and a drop-down's list
  (`kit::widgets::combo_box`) included (`interaction/menus.rs` is the example). A menu's button
  is a `widgets::button_area` with a dropdown face, not egui's `menu_button`. A panel laid out in
  egui's flow (a column of rows, as the track color window) takes `kit::controls` (`button`, `check_box`, `options`,
  `disclosure`, `slider`, `heading`, `note`, `text`, `separator`); a view with a fixed geometry
  paints the same faces from `widgets` (`button_with_id`, `check_box`, `option_face`,
  `slider_face`) into its own rectangles. Both reuse the elements Settings and the dialogs use,
  so a theme needs no rule of the panel's own. A control the kit lacks is added to it.
- A dialog is `kit::dialog`: `dialog::enter("<name>")` (one `dialog` element, told apart by
  `name`; add a new name to the `dialog` element's description in `theme-package`), then
  `project_dialog::panel` with the size of its *contents*, which returns the content box (inside
  the sheet's padding, under the title row), and its buttons through `dialog::actions` (a
  `dialog-actions` row the sheet lays out; `Action::space()` splits it). Never add `PAD` around
  a dialog's contents: the padding is the theme's.
- A view in a system window of its own (Settings, the color window, the sample map) is made with
  `kit::own_window`: `builder` for its viewport (see-through, under the macOS title bar as the
  main window is), `base` for `window`'s background under it, and `Entered::paint_root` for the
  element that fills it (its background over the whole window, its padding; no border, corners,
  shadow or blur). Never fill such a window with a color of the view's own.
- `motion::mix`/`toward`/`pulse` for hovers and fills, `widgets::button_area` for clickable
  rects, `Status::Hint` for status-bar hints.
- **A menu with a text field** (a rename): egui's context menu closes on a click inside it, which
  closes the menu when the field or its button is clicked. Open it with
  `egui::Popup::context_menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)`,
  keep the draft in egui temp data (`get_temp`/`insert_temp`) and remove it when the menu is not
  open, so a reopen starts from the current name. Example: the clip and slot rename in
  `crates/ui/src/interaction/menus.rs` (`clip_menu`, `slot_menu`, #563).
- **A field the tests must find** gets a `widget_info` label like any other control. #563 also
  gave its menu fields an explicit `.id(...)`, which its draft in temp data is keyed by and
  which it reports the label needed there; most fields in the views have no id and are found
  fine. Add an id when the field needs a stable identity or a test cannot find it, not by
  default.

## egui and kittest: what has been seen (egui 0.36)

Each item names where it was seen. Check it still holds after an egui update and remove it when
it no longer does.

- `clicked()` is true on both clicks of a double-click, and `double_clicked()` on the second.
  By the time the double-click arrives, the first click's action has run. Where both are
  handled, make the single-click action one that the double-click replaces or that is harmless
  to repeat (a selection), not an edit.
- A text field in a context menu takes typed keys in kittest: open the menu with
  `click_secondary()`, click the field, select its text with Ctrl+A
  (`key_press_modifiers(Modifiers::COMMAND, Key::A)`), then `type_text(...)` and
  `key_press(Key::Enter)`. See `a_slots_context_menu_renames_its_clip` and
  `an_empty_rename_field_clears_the_clips_name` (`crates/ui/tests/window/session.rs` and `arrangement.rs`, #563).
- `drop_at` carries no modifiers. To hold one over a drop, send
  `harness.event(egui::Event::ModifiersChanged(mods))` before the drag and
  `ModifiersChanged(Modifiers::NONE)` after it, as `crates/ui/tests/browser.rs` and
  `automation_lanes.rs` do.
- `harness.run()` runs until nothing repaints and fails when something repaints every frame
  (the sample map's layout, a playing meter). Use `run_steps(n)` or `step()` there
  (`browser_preview.rs`).
- A drag: `hover_at`, `step`, `drag_at`, `step`, `hover_at(target)`, `step`, `drop_at(target)`,
  `run`. A double-click needs its two clicks inside egui's double-click window: see
  `double_click_at` in `crates/ui/tests/detail_devices.rs` and `window_with_step(app, 1.0 / 60.0)`
  in `window.rs`.
- `get_by_label_contains` matches a part of a label, so a new item whose label contains an old
  one's ("Duplicate" and "Duplicate ×4") breaks the tests that find the old one: prefer
  `get_by_label` with the whole label.
- Tests that need an audio device are `#[ignore]`d. A software `suhina_engine::Renderer`
  attached with `session.attach_player(Player::new(renderer.controller(), None))` needs no device.

## Test fixtures

- `crates/session/tests` and `crates/ui/tests` are one test binary each, `tests/main.rs`, with
  a module per file (`autotests = false`). A new test file gets a `mod name;` line there; the
  binary's `every_test_file_is_a_module` test fails until it does. Run one file's tests with
  `cargo test -p suhina-ui --test main window::`; the filter is a substring match, so that also
  runs `settings_window::` tests. Add `-- --skip settings_window::` to run `window.rs` alone.
- `crates/ui/tests/window.rs`: the whole window, one module per part of it in `window/`
  (`arrangement`, `session`, `mixer`, `detail`, `settings` ...). `window.rs` holds the shared
  `demo_app()` (the demo project), `window(app)`, `window_with_step(app, step)`.
- `crates/ui/tests/browser.rs`: `pack(&folder)` builds a library (drums, a loop, a MIDI file, a
  project), `wav()`, `midi()`, `row(name)` for a row's label.

## A setting

The rules are [`docs/spec/ui-settings.md`](../../../docs/spec/ui-settings.md) › Adding a setting
(page by task, at most seven in a group, one sentence of description, one control per kind of
choice). The places to touch:

1. **The value:** a field of `Settings` in `crates/ui/src/settings.rs`, with its default, saved
   in `settings.txt` under its key (a key never changes once released).
2. **The row:** one entry in `ROWS` in `crates/ui/src/settings/settings_rows.rs`, under its page
   and section, with its name, description, keys and control (`cx.on_off(r, |s| &mut s.field)` or
   `cx.choose(...)`). The tests in `settings_rows_tests.rs` check the machine-checkable rules.
3. **What reads it:** the view or the app, from `Settings`.
4. **The spec and the website help:** the table in `docs/spec/ui-settings.md`, then
   `docs/guide-data/settings-help.json`, `python scripts/settings_guide.py`, and its `--check`
   (`docs/workflow.md` › Built-in devices and settings).
