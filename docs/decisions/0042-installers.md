---
description: Installers for every platform - an Inno Setup installer on Windows for the user or for all users, a disk image on macOS, a deb, an AppImage and a Flatpak on Linux - the .suhina file type with Suhina's icon, a small crate allowed unsafe for macOS's open-documents event, and how the updater treats each install
read_when: installer, setup.exe, Inno Setup, MSI, disk image, dmg, deb, AppImage, Flatpak, Flathub, app id, desktop entry, metainfo, file association, .suhina file type, file icon, open with Suhina, Finder open documents, Apple event, mac-open, package-manager file, uninstall, per-user install, all users, Program Files, install folder, administrator, UAC, update through the setup
type: decision
status: proposed
built: partly
last_verified: 2026-12-27
covers:
  - packaging/windows/suhina.iss
  - packaging/linux/io.github.suhina_daw.Suhina.desktop
  - packaging/linux/io.github.suhina_daw.Suhina.metainfo.xml
  - packaging/linux/io.github.suhina_daw.Suhina.xml
  - packaging/flatpak/io.github.suhina_daw.Suhina.yml
  - scripts/linux_packages.sh
  - scripts/macos_dmg.sh
  - scripts/macos_app.sh
  - scripts/make_icons.py
  - crates/mac-open/src/lib.rs
  - crates/update/src/lib.rs
  - crates/update/src/github.rs
  - crates/update/src/install.rs
  - .github/workflows/release.yml
---

# 0042: Installers

- **Date:** 2026-12-10
- **Amends:** [AGENTS.md](../../AGENTS.md) rule 2 (the crates allowed `unsafe`)

## Context

Suhina ships as archives: a zip on Windows, `.tar.gz` on Linux and macOS
([releasing.md › Packages](../releasing.md#packages)). Unpacking one is all it takes to run Suhina,
but nothing puts it in the start menu or the list of installed programs, nothing removes it, and a
`.suhina` project is a file of an unknown type with no icon. ROADMAP M8 lists installers.

Two things already in Suhina shape them. The updater puts a new build **in the folder the running
program is in** ([updates spec](../spec/updates.md) › Installing in place), so an installer that
puts Suhina where the user cannot write breaks it. And `suhina <file>` opens a project, handing it
to a Suhina already running ([ADR 0028](0028-mcp-in-the-running-app.md)), so a file type only has
to start `suhina` with the file.

## Decision

1. **Every platform gets installers beside its package.** The release and the nightly publish,
   besides the archives:

   | File | Platform |
   |---|---|
   | `suhina-<name>-windows-x86_64-setup.exe` | Windows installer |
   | `Suhina-<name>-macos-universal.dmg` | macOS disk image |
   | `suhina_<name>_amd64.deb` | Debian and Ubuntu |
   | `Suhina-<name>-x86_64.AppImage` | any Linux, one file |
   | `Suhina-<name>-x86_64.flatpak` | Flatpak bundle |

   No installer's name begins like a package's (`suhina-<name>-<platform>.`): builds from before
   the installers pick their update by that beginning alone, and would take an installer. Each
   installer is built from the package folder, installed and checked in the release workflow
   before it is published, with its SHA-256 beside it. The archives stay. Every archive and
   installer carries the LGPL-2.1-or-later text for the vendored FFT synth in `NOTICE` beside
   the other license files.

2. **Windows: Inno Setup, for the current user or for all users, in a folder of the person's
   choice.** The installer asks who to install for. *For me only*, the default, installs into
   `%LOCALAPPDATA%\Programs\Suhina` with no administrator rights, where the updater puts a new
   build in place. *For all users* installs into `Program Files\Suhina` after Windows asks for an
   administrator. Either way the folder can be changed. The updater goes by the folder, not by
   the mode: where Suhina can write, it replaces the programs itself; where an installed Suhina
   cannot, it downloads the nightly's setup, checks it against GitHub's digest, holds the file
   open so nothing can change it, and starts it as Suhina closes. Windows asks for an
   administrator, the setup replaces the programs in the same folder and starts Suhina again as
   the person who ran it. A setup with no digest is not run, and test builds, which come as
   packages, are not offered to such an install. The installer adds a start menu entry (a
   desktop shortcut on request), the uninstall entry, `suhina` to the Run dialog, and the
   `.suhina` file type (a checked box) under the user's or the machine's `Software\Classes`: the
   type `Suhina.Project`, *Suhina Project*, with Suhina's icon from `suhina.exe`, opened with
   `suhina.exe "%1"`. The uninstall entry carries no
   version, since an update from inside Suhina would leave it naming the old one. The uninstaller
   also removes what the updater leaves (files moved aside, an unfinished download, programs a
   newer build added), by the names a Suhina package holds only, so a file of the person's own in
   the folder stays. `suhina.exe` carries Suhina's icon (`assets/brand/suhina.ico`, made by
   `scripts/make_icons.py` from `suhina-icon.png`). Inno Setup's licence is permissive and
   GPL-compatible; its commercial licences are a request, not a condition. The setup is
   in English and Finnish.

3. **macOS: a disk image holding `Suhina.app` and a link to Applications**, compressed and
   verified, the app keeping its ad hoc signature. The bundle declares the `.suhina` type
   (`io.github.suhina-daw.suhina.project`, conforming to `public.data`) with Suhina's icon and
   opens it as its owner, so Finder shows `.suhina` files with Suhina's icon and opens them with
   Suhina.

4. **macOS's open-documents event is received by `crates/mac-open`, a crate allowed `unsafe`.**
   Finder starts an app bundle without arguments and sends the files as an Apple event, at launch
   and while it runs, and winit passes that event to no one. The crate puts a handler in place when
   the app says it will finish launching (AppKit's own handler is in place by then, and the
   launch's files arrive after), queues the files and wakes the window, which opens each in a tab
   as it opens a later start's project. The Objective-C calls cannot be checked by the compiler, so
   the crate is the fourth allowed `unsafe`, under the same terms as the others: small blocks, each
   with a `// SAFETY:` comment, behind a safe API (`install`, `take`), with the workspace lints
   otherwise unchanged. On Windows and Linux it does nothing.

5. **Linux: a deb, an AppImage and a Flatpak with one app id, `io.github.suhina_daw.Suhina`.**
   All three hold the same tree: the four programs side by side in `lib/suhina`, `suhina` and
   `suhina-cli` linked into `bin`, a desktop entry, AppStream metadata, the `.suhina` type
   (`application/x-suhina-project`, with Suhina's icon) and the icon in every hicolor size. On
   Linux the window's app id is the same id, so desktops match the window to its entry; eframe's
   storage stays where it was. The deb depends on glibc 2.35 and the ALSA library under either of
   its names, as the package's binaries do. The AppImage starts the CLI when started through a link
   named `suhina-cli`. The Flatpak runs on the Freedesktop runtime and opens the display, the GPU,
   the sound cards and MIDI ports, PulseAudio, the network (plug-in licences), the home folder
   (projects, samples and the user's plug-ins) and the computer's own system folders read only,
   whose plug-in folders the scan reads under `/run/host`. It is published as a bundle; Flathub
   needs a manifest that builds from source, which is another step.

6. **Each install is updated the way it was installed.** The deb and the Flatpak carry a
   `package-manager` file beside the programs naming their kind; Suhina's updater refuses to
   replace such an install and says to download the newer package and install it the same way,
   since no Suhina package repository exists for the system's updates to read. An AppImage updates
   itself: the updater downloads the nightly's AppImage, checks its digest and that it is an
   AppImage, and moves it over the one running in one rename; Restart now starts the AppImage.
   Test builds come as packages, so an AppImage does not take them. The updater picks the nightly's
   file by its exact name. The Windows installer and the disk image need nothing: the updater
   replaces their files where they are, as it replaces a package folder's.

7. **The tools that make the installers are pinned.** Inno Setup, appimagetool and the AppImage
   runtime are downloaded at a fixed version and checked against a SHA-256 kept in the workflow
   (GitHub's digest of the release asset when it was pinned); dpkg-deb, flatpak-builder and
   `hdiutil` come with the runners. A new version is a change of the version and the checksum
   together.

## Consequences

- Installing Suhina is the platform's usual way: a setup, a drag to Applications, `apt install`,
  `flatpak install` or a file to run, and every install but the AppImage can be removed the same
  way.
- A `.suhina` project shows Suhina's icon and opens Suhina, wherever the setup, the disk image,
  the deb or the Flatpak put it. The AppImage carries its desktop entry and type inside and
  installs nothing on the computer, and an install from an archive has neither; the app offering
  to register the type itself is [#607](https://github.com/suhina-daw/suhina-daw/issues/607).
- The installers are not signed: SmartScreen and Gatekeeper warn as they do for the archives,
  until signing comes ([#627](https://github.com/suhina-daw/suhina-daw/issues/627) for Windows, [#800](https://github.com/suhina-daw/suhina-daw/issues/800) for macOS).
- A release build takes longer: the Linux installers are a job of their own, and the Flatpak's
  runtime is downloaded each time.

## Alternatives

- **MSI (WiX).** The format managed installs expect, but Windows Installer repairs a product
  whose files changed back to the ones it installed, undoing an in-app update; per-user MSIs are
  awkward, and WiX's custom actions are under a licence that is not GPL-compatible.
- **Installing on Windows only for the current user.** The first form of this decision: one
  mode, so the updater could always write. People expect to choose Program Files or a folder of
  their own, and an update through the setup serves those folders.
- **Letting Suhina write to an install in Program Files** (looser permissions on the folder, or
  a service that updates it). Any program of the user's could then replace Suhina's programs;
  an elevation prompt for each update is the price of the protected folder.
- **NSIS.** Comparable to Inno Setup; Inno Setup's per-user mode, file types and uninstall entry
  take less script.
- **An installer written in Rust.** Shortcuts, file types and an uninstall entry need Windows APIs
  the project would then own, for no gain over a tool made for it.
- **On macOS, registering the type for its icon only.** Finder would then open projects with
  Suhina without passing the file, which is worse than not registering.
- **Telling a system package by its folder (`/usr`).** A file the package itself carries says so
  without guessing.

## Sources

- Inno Setup's documentation and licence: <https://jrsoftware.org/ishelp/>,
  <https://jrsoftware.org/files/is/license.txt>
- Apple: *How Cocoa Applications Handle Apple Events*; `NSAppleEventManager`,
  `CFBundleDocumentTypes`, `UTExportedTypeDeclarations`
- freedesktop.org: Desktop Entry, Shared MIME-info and AppStream specifications
- AppImage: <https://docs.appimage.org/>; Flatpak: <https://docs.flatpak.org/>
