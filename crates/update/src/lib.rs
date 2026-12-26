// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Updates (`docs/spec/updates.md`): whether a newer build than the running one is out in the
//! update channel, and downloading it, checking it and putting it in place of the running one.
//! The work runs on a thread of its own; [`Updater::phase`] says where it is.
//!
//! In detail: Updates (spec (`docs/spec/updates.md`)): asks GitHub for the nightly release or the
//! test builds (`github`) through the system's `curl` (`net`, which also finds the GitHub CLI and
//! asks it for its token only when the user connects it), compares versions (`version`), downloads
//! a build on a thread of its own, checks its SHA-256 against GitHub's digest, unpacks it and moves
//! each file in place of the running one, the old ones renamed aside on Windows and deleted on the
//! next start (`install`). An install in a folder the user may not write to is updated through
//! Suhina's Windows setup instead (`setup`).

pub mod github;
pub mod install;
pub mod net;
pub mod setup;
pub mod version;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

pub use github::{Build, Nightly};
pub use version::BuildKind;

/// Where updates come from (Settings › Agents and updates › Updates › Channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    #[default]
    Nightly,
    /// Test builds of pull requests: only in developer mode.
    TestBuilds,
}

/// What the updater is doing, or found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    /// The channel's builds were read. `newer` is the one to offer without being asked for;
    /// `builds` are all the channel has (the nightly, or the test builds).
    Checked {
        newer: Option<Build>,
        builds: Vec<Build>,
    },
    /// The newest nightly, `version`, came out without a build for this system: there is nothing
    /// to install yet.
    NoPackage {
        version: String,
    },
    /// A check failed: no connection, or an answer that could not be read.
    CheckFailed(String),
    Downloading {
        build: Build,
        done: u64,
    },
    Installing(Build),
    /// The build is in place; it runs after a restart.
    Installed(Build),
    InstallFailed {
        build: Build,
        reason: String,
    },
}

#[derive(Default)]
struct Shared {
    phase: Mutex<Phase>,
    done: AtomicU64,
}

/// Checks for updates and installs them on a thread of its own.
#[derive(Clone, Default)]
pub struct Updater {
    shared: Arc<Shared>,
}

impl Updater {
    pub fn phase(&self) -> Phase {
        let phase = self.shared.phase.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match phase {
            Phase::Downloading { build, .. } => {
                Phase::Downloading { build, done: self.shared.done.load(Ordering::Relaxed) }
            }
            phase => phase,
        }
    }

    fn set(&self, phase: Phase) {
        *self.shared.phase.lock().unwrap_or_else(PoisonError::into_inner) = phase;
    }

    /// Whether a check, a download or an install is running.
    pub fn busy(&self) -> bool {
        matches!(self.phase(), Phase::Checking | Phase::Downloading { .. } | Phase::Installing(_))
    }

    /// Asks the channel for its builds and compares them with `current`, the running version;
    /// `done` is called when the answer is in (to repaint the window).
    pub fn check(&self, channel: Channel, current: &str, done: impl Fn() + Send + 'static) {
        if self.busy() {
            return;
        }
        self.set(Phase::Checking);
        let (updater, current) = (self.clone(), current.to_string());
        let spawned = std::thread::Builder::new().name("update check".into()).spawn(move || {
            updater.set(match check(channel, &current) {
                Ok(found) => found,
                Err(reason) => Phase::CheckFailed(reason),
            });
            done();
        });
        if let Err(e) = spawned {
            self.set(Phase::CheckFailed(format!("could not start the check: {e}")));
        }
    }

    /// Downloads `build`, checks it and puts it in place of the program in `dir`; `token` signs
    /// the download in (a test build), `repaint` is called as it goes.
    pub fn install(&self, build: Build, dir: PathBuf, token: Option<String>, repaint: impl Fn() + Send + 'static) {
        if self.busy() {
            return;
        }
        self.shared.done.store(0, Ordering::Relaxed);
        self.set(Phase::Downloading { build: build.clone(), done: 0 });
        let (updater, failed) = (self.clone(), build.clone());
        let spawned = std::thread::Builder::new().name("update install".into()).spawn(move || {
            let result = updater.download_and_replace(&build, &dir, token.as_deref(), &repaint);
            let _removed = std::fs::remove_dir_all(install::staging_folder(&dir));
            updater.set(match result {
                Ok(()) => Phase::Installed(build),
                Err(reason) => Phase::InstallFailed { build, reason },
            });
            repaint();
        });
        if let Err(e) = spawned {
            self.set(Phase::InstallFailed { build: failed, reason: format!("could not start the download: {e}") });
        }
    }

    fn download_and_replace(
        &self,
        build: &Build,
        dir: &Path,
        token: Option<&str>,
        repaint: &dyn Fn(),
    ) -> Result<(), String> {
        if build.needs_sign_in && token.is_none() {
            return Err("downloading a test build needs Suhina connected to your gh".to_string());
        }
        if setup::needed(dir) {
            return self.download_setup(build, dir, repaint);
        }
        // Staged beside the program, or beside its app bundle, so moving it in place is a rename on
        // one disk.
        let staging = install::staging_folder(dir);
        let _removed = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(|e| {
            format!("Suhina's folder {} cannot be written to: {e}", staging.parent().unwrap_or(dir).display())
        })?;
        let archive = staging.join("download");
        let unpacked = staging.join("unpacked");
        let token = if build.needs_sign_in { token } else { None };
        net::download(&build.url, token, &archive, &mut |done| {
            self.shared.done.store(done, Ordering::Relaxed);
            repaint();
        })?;
        self.set(Phase::Installing(build.clone()));
        repaint();
        if let Some(expected) = &build.sha256 {
            let got = install::sha256(&archive)?;
            if &got != expected {
                return Err(format!("the download's checksum is {got}, GitHub lists {expected}: not installed"));
            }
        }
        // An AppImage is one file, put in place of the one Suhina runs from.
        if let Some(image) = appimage() {
            return install::replace_appimage(&archive, &image);
        }
        std::fs::create_dir(&unpacked).map_err(|e| format!("could not unpack: {e}"))?;
        let program = install::unpack(&archive, &unpacked)?;
        install::put_in_place(&program, dir)
    }

    /// Downloads the nightly's setup for the install in `dir` and checks it; it runs when Suhina
    /// restarts ([`relaunch`]). The setup runs with an administrator's rights, so it is not kept
    /// without a checksum to hold it to, and the checked file is held open until it runs.
    fn download_setup(&self, build: &Build, dir: &Path, repaint: &dyn Fn()) -> Result<(), String> {
        if build.pr.is_some() || build.needs_sign_in {
            return Err(
                "test builds come as packages, and Suhina cannot write to the folder it is installed in".to_string()
            );
        }
        let expected = build.sha256.as_ref().ok_or("GitHub lists no checksum for the setup: not installed")?;
        let file = setup::download_path()?;
        net::download(&build.url, None, &file, &mut |done| {
            self.shared.done.store(done, Ordering::Relaxed);
            repaint();
        })?;
        self.set(Phase::Installing(build.clone()));
        repaint();
        let held = setup::hold(&file)?;
        let got = install::sha256(&file)?;
        if &got != expected {
            drop(held);
            setup::clean_up();
            return Err(format!("the download's checksum is {got}, GitHub lists {expected}: not installed"));
        }
        setup::wait_for_restart(file, dir.to_path_buf(), held);
        Ok(())
    }
}

/// Reads the channel's builds and picks the one newer than `current`: the phase the check ends in.
fn check(channel: Channel, current: &str) -> Result<Phase, String> {
    let platform = github::platform().ok_or("there are no packages for this platform")?;
    let source = source();
    match channel {
        Channel::Nightly => {
            let file = github::nightly_file(platform, source);
            Ok(nightly_phase(current, github::nightly(&net::get(github::NIGHTLY_URL, None)?, &file)?))
        }
        Channel::TestBuilds if source == github::Source::AppImage => {
            Err("test builds come as packages, not AppImages: unpack one to try test builds".to_string())
        }
        Channel::TestBuilds if source == github::Source::Setup => Err(
            "test builds come as packages, and Suhina cannot write to the folder it is installed in: unpack one to try test builds"
                .to_string(),
        ),
        Channel::TestBuilds => {
            let builds =
                github::test_builds(&net::get(github::ARTIFACTS_URL, None)?, platform, &version::core(current))?;
            Ok(Phase::Checked { newer: newer_test_build(current, &builds), builds })
        }
    }
}

/// What the nightly release means for `current`.
fn nightly_phase(current: &str, nightly: Nightly) -> Phase {
    match nightly {
        Nightly::Build(build) => {
            let newer = version::nightly_is_newer(current, &build.version).then(|| build.clone());
            Phase::Checked { newer, builds: vec![build] }
        }
        Nightly::NoPackage { version } => Phase::NoPackage { version },
    }
}

/// Which of the nightly's files updates the running Suhina.
fn source() -> github::Source {
    if appimage().is_some() {
        github::Source::AppImage
    } else if program_folder().is_ok_and(|dir| setup::needed(&dir)) {
        github::Source::Setup
    } else {
        github::Source::Package
    }
}

/// The newest build of the pull request the running test build is of, when it is of another
/// commit.
fn newer_test_build(current: &str, builds: &[Build]) -> Option<Build> {
    let BuildKind::TestBuild { pr, commit } = BuildKind::of(current) else { return None };
    let commit = commit?;
    builds.iter().find(|b| b.pr == Some(pr) && !b.commit.starts_with(&commit)).cloned()
}

/// The AppImage Suhina runs from, when it runs from one: the AppImage's runtime names it in
/// `APPIMAGE` and the folder it mounted it at in `APPDIR` (`docs/spec/updates.md` › Installing in
/// place). Every program a running AppImage starts inherits both, so they count only when this
/// program runs from inside that folder.
pub fn appimage() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let mount = PathBuf::from(std::env::var_os("APPDIR")?);
    let mount = mount.canonicalize().unwrap_or(mount);
    let exe = std::env::current_exe().ok()?;
    own_appimage(&image, &mount, &exe).filter(|image| image.is_file())
}

/// `image`, when the program at `exe` runs from inside `mount`, the folder the AppImage runtime
/// mounted it at; not when the variables came from another AppImage that started this program.
fn own_appimage(image: &Path, mount: &Path, exe: &Path) -> Option<PathBuf> {
    (image.is_absolute() && mount.is_absolute() && exe.starts_with(mount)).then(|| image.to_path_buf())
}

/// The folder an update puts the new build in: the running program's, or the AppImage's. An
/// error when the update is not Suhina's to make: a deb or a Flatpak, which was installed by hand
/// and is updated the same way (no Suhina package repository exists yet).
pub fn program_folder() -> Result<PathBuf, String> {
    if let Some(image) = appimage() {
        return image.parent().map(Path::to_path_buf).ok_or_else(|| "the AppImage has no folder".to_string());
    }
    let exe = std::env::current_exe().map_err(|e| format!("could not find the running program: {e}"))?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let dir = exe.parent().map(Path::to_path_buf).ok_or_else(|| "the running program has no folder".to_string())?;
    match install::package_manager(&dir) {
        Some(package) => Err(format!(
            "Suhina was installed from its {package} package: download the newer {package} package from the release page and install it the same way"
        )),
        None => Ok(dir),
    }
}

/// Deletes what an earlier update left beside the program; called once at start. Beside an
/// AppImage, only the unfinished download: the AppImage's folder holds the person's own files.
pub fn clean_up() {
    setup::clean_up();
    let Ok(dir) = program_folder() else { return };
    if appimage().is_some() {
        let _removed = std::fs::remove_dir_all(install::staging_folder(&dir));
    } else {
        install::clean_up(&dir);
    }
}

/// Starts the program again (the updated one), with the arguments this one had; called as the
/// window closes after Restart now. From an AppImage, the AppImage, which is the new one now.
/// When a downloaded setup waits ([`setup::waiting`]), the setup, which starts Suhina when done.
pub fn relaunch() -> Result<(), String> {
    if setup::start()? {
        return Ok(());
    }
    let exe = match appimage() {
        Some(image) => image,
        None => std::env::current_exe().map_err(|e| format!("could not find the running program: {e}"))?,
    };
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start Suhina again: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(pr: u32, commit: &str) -> Build {
        Build { pr: Some(pr), commit: commit.into(), needs_sign_in: true, ..Build::default() }
    }

    #[test]
    fn a_test_build_is_offered_its_pull_requests_newer_commit_only() {
        let builds = [build(672, "f35ecdd921c4"), build(663, "10d7891ddc5e")];
        assert_eq!(newer_test_build("0.0.1-pr.663+4d01080", &builds), Some(build(663, "10d7891ddc5e")));
        assert_eq!(newer_test_build("0.0.1-pr.663+10d7891", &builds), None);
        assert_eq!(newer_test_build("0.0.1-pr.700+10d7891", &builds), None);
        assert_eq!(newer_test_build("0.0.1-nightly.20261018+c176a33", &builds), None);
    }

    #[test]
    fn a_nightly_without_a_build_for_this_system_offers_nothing() {
        let version = "0.0.1-nightly.20261225+c923239".to_string();
        let current = "0.0.1-nightly.20261223+058e2b3";
        let missing = Nightly::NoPackage { version: version.clone() };
        assert_eq!(nightly_phase(current, missing), Phase::NoPackage { version: version.clone() });
        let build = Build { version, ..Build::default() };
        assert_eq!(
            nightly_phase(current, Nightly::Build(build.clone())),
            Phase::Checked { newer: Some(build.clone()), builds: vec![build.clone()] }
        );
        assert_eq!(
            nightly_phase(&build.version, Nightly::Build(build.clone())),
            Phase::Checked { newer: None, builds: vec![build.clone()] }
        );
    }

    #[test]
    fn an_appimage_counts_only_for_the_program_inside_it() {
        let root = std::env::temp_dir();
        let image = root.join("Apps/Suhina-nightly-x86_64.AppImage");
        let mount = root.join(".mount_SuhinaA1b2C3");
        let inside = mount.join("usr/lib/suhina/suhina");
        assert_eq!(own_appimage(&image, &mount, &inside), Some(image.clone()), "Suhina's own AppImage");
        // A deb's Suhina started from a terminal that itself runs as an AppImage inherits both.
        let other = root.join(".mount_TerminalX9y8Z7");
        let deb = root.join("usr/lib/suhina/suhina");
        assert_eq!(own_appimage(&image, &other, &deb), None, "an inherited APPIMAGE");
        assert_eq!(own_appimage(&image, &other, &inside), None, "another AppImage's folder");
        assert_eq!(own_appimage(Path::new("Suhina.AppImage"), &mount, &inside), None, "a relative image");
    }

    #[test]
    fn a_test_build_is_not_downloaded_without_a_sign_in() {
        let updater = Updater::default();
        let dir = std::env::temp_dir().join(format!("suhina-update-sign-in-{}", std::process::id()));
        let result = updater.download_and_replace(&build(663, "10d7891"), &dir, None, &|| {});
        assert!(result.is_err_and(|e| e.contains("gh")));
    }
}
