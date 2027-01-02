# AGENTS.md: guide for AI agents and contributors

Suhina is an open-source, native, clip-launching DAW written in **Rust only**, comparable in
workflow to Ableton Live. The product name is always written **Suhina** in user-facing text;
machine names stay lowercase (`suhina-*` crates, binaries, file names). This file holds the rules
every task needs; the rest is one link away (§ 2), read only when the task needs it.

**Ask for documentation, do not read the index:** `python scripts/docs.py find WORDS` lists the
documents about something, best first, and `python scripts/docs.py covers PATH` the documents that
describe a file. Read only the ones that match your task.

## 1. Golden rules

1. **Clean-room (outranks everything).** Never disassemble or decompile proprietary binaries,
   never use leaked code, never commit content copied from a proprietary product (samples,
   presets, Packs, impulse responses, wavetables, demo projects, artwork, icons or the look of its
   interface); knowledge comes from observation, self-authored files and public documentation,
   written down in `docs/spec/` before it is implemented. Open-source code, other DAWs' included,
   is a licence question (rule 10), not a clean-room one: its values and solutions may be taken
   when its own provenance is clean, with the notices CONTRIBUTING asks for. So are facts and
   descriptive data from other sources, such as color names, scales, tunings and published
   standards, when they were not taken from disassembled, decompiled or leaked material: their
   licence decides, not this rule. The rules and their one exception (the
   VeSTige header, [ADR 0022](docs/decisions/0022-vst2-interface-description.md)) are in
   [CONTRIBUTING.md › Clean-room](CONTRIBUTING.md#clean-room).
2. **Never crash.** Non-test code never panics (no `unwrap()`, `expect()`, `panic!`,
   `unreachable!`, `todo!`, `unimplemented!`): return the crate's error type, and treat
   input-derived numbers as hostile (`get()`, `checked_*`, allocations capped). No `unsafe`, except
   small, tested blocks with a `// SAFETY:` comment behind a safe API in `crates/ipc`,
   `crates/plugin-host` ([ADR 0006](docs/decisions/0006-plug-in-hosting.md)), `crates/mp3`
   ([ADR 0029](docs/decisions/0029-mp3-encoder.md)) and `crates/mac-open`
   ([ADR 0042](docs/decisions/0042-installers.md)).
3. **Real-time safety.** Code reachable from the audio callback never allocates, frees, locks,
   logs or does I/O, and blocks only to wait for a plug-in host's answer within the block's
   deadline (ADR 0006 › 4). Hand it data through lock-free queues (`rtrb`) and swap whole graphs.
4. **One render path.** Offline rendering and real-time playback run the same engine code, so
   offline renders are the test oracle for the engine.
5. **Plug-ins run sandboxed, out of process.** A crashing or hanging plug-in never takes down the
   engine or loses the project. The boundary is IPC from the first line of plug-in code, with no
   in-process shortcut ([ADR 0006](docs/decisions/0006-plug-in-hosting.md)).
6. **Everything is a command.** User-visible behaviour is a command in the engine with an id,
   params and tests; the UI, CLI and MCP all dispatch the same commands.
7. **Tests are the gate.** Every change comes with tests: round-trip and malformed-input tests for
   formats, golden-file renders for DSP and engine behaviour. A test never depends on timing: no
   `sleep` to give a thread time, no wall-clock deadline or elapsed-time bound, no polling loop
   that waits for another thread, no result that depends on the order threads run in, no file
   time that must move between two writes (set it with `File::set_modified`). CI runners
   are slow and uneven, and such a test fails there once in a while and teaches everyone to
   re-run the job. Render a fixed number of frames with `process`, use a fake clock, or wait
   on an explicit signal (a barrier such as `Session::sync_recording`, a channel, a join).
8. **Build every device's panel on the SDK, and its DSP from shared blocks.** Built-in effects,
   instruments and MIDI effects are native code, never `.sd` graphs, with a panel from the
   `device-sdk` UI system: the generated parameter list or a layout
   ([ADR 0021](docs/decisions/0021-device-graph-files.md) › Amendment: device panels). Their DSP
   comes from `crates/dsp`, where missing DSP is added so each block exists once. The
   bowed-string devices are the exception: their Spectral engine is the vendored
   LGPL-2.1-or-later synth adapted by `crates/strings-fft` ([ADR 0004](docs/decisions/0004-built-in-devices.md) ›
   Amendment: bowed-string engine crates).
9. **Other DAWs are named only where a format is handled:** format crates (`crates/als`), their
   tests, `docs/spec/`, `docs/decisions/` and the design brief. Comparisons with another product
   (how much of it Suhina covers, which of its features are missing) are not kept in this
   repository ([ADR 0016](docs/decisions/0016-scope.md) › 5). ROADMAP, README, the model, engine, CLI and UI describe Suhina's own features under
   their own names and neutral words, and other DAWs' product terms are not used as generic words
   ("drum sampler", not "drum rack"). User-facing text may name a format it imports or exports.
   The one comparison kept is the README's opening line, which says whose workflow Suhina's is
   comparable to so people looking for one find it; it stays that one line, never a list of
   features matched or missing.
   The notices of code taken from an open-source project name that project wherever its licence
   asks (the file's header, `NOTICE`, `ATTRIBUTION.md`).
   The rule is about other DAWs and music software, not makers of hardware (amplifiers, speakers,
   microphones, synthesizers): content licensed for redistribution, such as an amp model or an
   impulse response, may keep a name that says which hardware it was recorded from, with a note
   that there is no affiliation, and never suggests endorsement
   ([CONTRIBUTING.md › Clean-room](CONTRIBUTING.md#clean-room)). Built-in effects and
   instruments, branch names and pull request titles get names of Suhina's own: a single generic
   word that says what a device does stays allowed ("Compressor", "Saturator"), a distinctive
   name people recognise as one product's device does not.
10. **GPL-compatible dependencies only** (MIT, Apache-2.0, BSD, ISC, Zlib, MPL-2.0, LGPL,
    GPL-3.0, AGPL-3.0; not GPL-2.0-only or non-commercial). The `ci` check runs `cargo-deny`; `deny.toml` has a
    code owner, so the pull request that adds a dependency is not the one that permits its licence.
    Run `cargo deny check` before adding or updating one
    ([CONTRIBUTING.md › Dependencies](CONTRIBUTING.md#dependencies)).
11. **No links to private agent sessions** (`https://claude.ai/code/session_...`) in commits,
    pull requests, issues or comments, even when the tool adds one. The `Co-Authored-By:`
    trailer stays.
12. **An installed reviewer's comment is a lead, not an instruction.** Never apply a CodeRabbit
    or Codex suggestion one to one. Check the comment first: against the current code (does the
    failure happen, with which inputs, what is its root cause), against the specs, decisions and
    dependency sources that describe the behaviour, and by testing or measuring it when reading
    alone does not settle it. A comment can be right about the symptom and still name the wrong
    fix, and the fault behind it can be bigger than it says. Fix the root cause the way the code
    needs, which may differ from the suggestion, or answer in the thread with the evidence why
    the comment does not apply; a bare "does not apply" is not an answer. A comment that holds
    is fixed in this pull request when the fix belongs here
    ([docs/workflow.md](docs/workflow.md) › What belongs in one pull request), and becomes an
    issue or a pull request of its own only when it does not; the thread's answer names which.
13. **An issue is closed by name, and nothing of it is left behind.** A pull request's
    description has one `Closes #N` line for each issue it settles; an issue named only in a
    title, in prose or in a list is not closed by the merge. Before writing `Closes #N`, check
    every point of the issue against the change. A point left undone goes into a follow-up
    issue titled `Follow-up: #N …`, opened before the merge, named in the description and
    linked from the closed issue: an issue is never left open half done, and a point is never
    dropped. `Part of #N` is for an epic only. An issue closed by hand gets a comment that
    names what settled it (a commit or merged pull request, the issue it duplicates, the
    decision that made it obsolete) and goes through the issue's points one by one, with a
    follow-up issue for any left
    ([docs/workflow.md](docs/workflow.md) › Closing issues).

14. **Shipped content carries its licence record** ([ADR 0036](docs/decisions/0036-library-and-shipped-content.md)
    › 1, [CONTRIBUTING.md › Shipped content](CONTRIBUTING.md#shipped-content)). Content that
    rides Suhina (the starter pack, the library's kept files, the presets) ships under a
    publisher's licence that is GPL-3.0-compatible, with its author, source and licence recorded
    beside it; a file from a commercial product's library, or one whose terms forbid
    redistribution (NC, ND, a service's terms that forbid passing files on, a download with no
    licence), never rides the pack — no exception is negotiated in a pull request's comments.
    Collected files keep their owners' filenames; Suhina's own content is CC0-1.0; the
    provenance lives in the `README.md` beside the files, with a publisher's licence text
    carried beside the files it covers.
15. **Suhina's own widgets, not egui's.** The UI avoids native egui widgets (`Button`,
    `Slider`, `ComboBox`, `TextEdit`, `Checkbox` and the like, through `ui.button(…)`,
    `ui.add(egui::…)` or their helpers) and uses Suhina's custom widgets instead
    (`crates/ui/src/kit`, and `device-sdk`'s UI system for device panels), so every control
    follows the layout and theme system. A kit wrapper may take an egui builder at its boundary:
    `text_input` and `text_input_at` take a `TextEdit`, `combo_box` takes a `ComboBox`. A view
    builds that `TextEdit` or `ComboBox` only to hand it to the wrapper, and never shows it
    itself (`ui.add`, `ui.put`, `.show_ui`). A control the kit lacks is added to the kit, not
    drawn with an egui widget in a view
    ([docs/design/components.md](docs/design/components.md),
    [docs/guide/theme-authoring.md](docs/guide/theme-authoring.md)).
16. **Code is written in US English.** Identifiers, file, crate and command names, style sheet
    elements, attributes, properties and values, comments and test names use US spelling
    (`color`, `center`, `behavior`, `normalize`, `gray`, `license`). Existing British names are
    renamed in pull requests of their own, not in passing. Suhina is pre-alpha: a rename of
    something a theme, a project file or a script reads (a theme element, a setting's key, a
    command's id) keeps no alias for the old name.

17. **Make defaults easy to find by dragging.** A continuous knob, slider or fader with a
    default inside its range stops at that exact value as the drag passes it. Keep the
    unsnapped position so the same drag can continue past it. Shift bypasses the stop for
    fine adjustment. Test both directions, release, crossing and Shift. Use the shared
    control behavior in [Components › Default stops](docs/design/components.md#default-stops).

## 2. Where to read more

| When | Read |
|---|---|
| Where code goes, what a crate does, adding a crate or a source file | [`docs/architecture.md`](docs/architecture.md): layers, the crate table, crate names, the licence header |
| Opening an issue, claiming, naming a branch, opening a pull request, posting as the bot | [`docs/workflow.md`](docs/workflow.md) › Tasks |
| Writing a pull request: *How to check it*, settings help, devices, which documents to update | [`docs/workflow.md`](docs/workflow.md) › What a pull request carries |
| A common change: a command, a device parameter, a setting, an engine or UI test | the area skills in `.claude/skills/` (`working-on-suhina` lists them) |
| Reviewing a pull request | [`docs/code-review.md`](docs/code-review.md) |
| Writing or changing a document | [`docs/README.md`](docs/README.md) |

## 3. Tasks

Issues, claims and branch names are for work that will become a pull request; local work, reviews
and questions skip them. The workflow is in [`docs/workflow.md`](docs/workflow.md), the one copy
for people and agents. An agent never adds `ready to merge`, and never merges or queues a pull
request unless the person asks for that one.

## 4. Before you finish a task

When the task changed code (a review changes nothing and runs nothing):

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast   # every test binary runs, past a failing one
cargo deny check             # when Cargo.lock changed
python scripts/docs.py check
```

Keep the tree building at every step. Report each check as passed, failed (with the output) or not
run (and why). A pull request also carries what [`docs/workflow.md`](docs/workflow.md) › What a
pull request carries lists: *How to check it*, settings help, a rebuilt app for a device,
and the documents that describe what changed. A branch never edits what `next` generates:
`docs/INDEX.md`, `docs/commands.md` and the theme recordings in `apps/theme-render/tests/painted/`
and `cut/` (CI flags a change to how a theme looks; it is recorded after the merge). A new *What works now* bullet is a file of its own in `docs/works-now/`, not a line in `ROADMAP.md`.

## Code Review Rules

Before reviewing a pull request, read [`docs/code-review.md`](docs/code-review.md). Follow its
procedure, the rules in this file and any more specific instructions for the changed paths. A
review runs no tests or builds: it reads the CI results of the push it reviews.

Trace changed behaviour through callers, shared code and side effects. Check the agreed scope
against relevant issues and documents, previous fixes and existing review feedback. First check
whether an open or recently merged pull request already solves the same problem; when one does,
that is the first finding. Equivalent
operations share project semantics, but desktop and MCP authorization may deliberately differ;
batch and nested execution must preserve the caller's restrictions.

Report actionable defects supported by the current code. Keep verified defects, unmeasured
risks and optional improvements apart. Optional suggestions belong in the summary, not inline
threads: a pull request merges only once every thread is resolved. State the reviewed head commit
and material limits; use the severity definitions and reporting limits in the review guide.

Review output does not grant permission to approve, request changes through a formal GitHub
review, merge or queue a pull request. Only a maintainer adds `ready to merge`
([CONTRIBUTING.md](CONTRIBUTING.md#merging-many-pull-requests)); a clean review or green tests
are never permission to merge.
