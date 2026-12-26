# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""The installers (docs/releasing.md › Installers, docs/decisions/0042-installers.md) keep their
names, their app id and their files in step across the workflow, the scripts and the updater."""

import fnmatch
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP_ID = "io.github.suhina_daw.Suhina"
PLATFORMS = ("linux-x86_64", "windows-x86_64", "macos-universal")


def read(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8")


def expected_files(name: str) -> list[str]:
    """The files release_packages_check.sh expects for `name`, read from its `expected` list."""
    script = read("scripts/release_packages_check.sh")
    listed = re.search(r"(?ms)^expected=\((.*?)^\)", script).group(1)
    files = re.findall(r'^\s*"([^"]+)"', listed, re.M)
    return [f.replace("${name}", name).replace("$name", name) for f in files]


class InstallerNames(unittest.TestCase):
    def test_no_installer_begins_like_a_package(self):
        # A build from before the installers picks its package by `suhina-nightly-<platform>.`.
        files = [f for f in expected_files("nightly") if not f.endswith(".sha256")]
        self.assertEqual(len(files), 8, files)
        for platform in PLATFORMS:
            matching = [f for f in files if f.startswith(f"suhina-nightly-{platform}.")]
            self.assertEqual(len(matching), 1, (platform, matching))
            self.assertRegex(matching[0], r"\.(zip|tar\.gz)$")

    def test_the_updater_asks_for_the_files_the_release_publishes(self):
        files = expected_files("nightly")
        source = read("crates/update/src/github.rs")
        self.assertIn('"Suhina-nightly-x86_64.AppImage".to_string()', source)
        self.assertIn("Suhina-nightly-x86_64.AppImage", files)
        self.assertIn('format!("suhina-nightly-{platform}.zip")', source)
        self.assertIn('format!("suhina-nightly-{platform}.tar.gz")', source)

    def test_the_workflow_and_scripts_make_the_files_the_check_expects(self):
        workflow = read(".github/workflows/release.yml")
        linux = read("scripts/linux_packages.sh")
        self.assertIn('"/DOutputBaseName=$env:PACKAGE-setup"', workflow)
        self.assertIn('image="dist/Suhina-$NAME-macos-universal.dmg"', workflow)
        self.assertIn('"$out/suhina_${name}_amd64.deb"', linux)
        self.assertIn('"$out/Suhina-$name-x86_64.AppImage"', linux)
        self.assertIn('"$out/Suhina-$name-x86_64.flatpak"', linux)
        # The publishing jobs wait for Linux's installers too.
        self.assertIn("needs: [version, build, linux-installers]", workflow)
        self.assertEqual(workflow.count("needs: [version, build, linux-installers]"), 2)


class AppId(unittest.TestCase):
    def test_one_app_id_names_the_desktop_entry_the_metadata_the_type_and_the_flatpak(self):
        linux = ROOT / "packaging/linux"
        for suffix in (".desktop", ".metainfo.xml", ".xml"):
            self.assertTrue((linux / f"{APP_ID}{suffix}").is_file(), suffix)
        self.assertIn(f"id: {APP_ID}\n", read(f"packaging/flatpak/{APP_ID}.yml"))
        desktop = read(f"packaging/linux/{APP_ID}.desktop")
        self.assertIn(f"Icon={APP_ID}\n", desktop)
        self.assertIn(f"StartupWMClass={APP_ID}\n", desktop)
        self.assertIn("MimeType=application/x-suhina-project;\n", desktop)
        self.assertIn(f"<id>{APP_ID}</id>", read(f"packaging/linux/{APP_ID}.metainfo.xml"))
        self.assertIn(f'<icon name="{APP_ID}"/>', read(f"packaging/linux/{APP_ID}.xml"))
        self.assertIn(f'const LINUX_APP_ID: &str = "{APP_ID}";', read("apps/suhina/src/main.rs"))
        self.assertIn(f"id={APP_ID}\n", read("scripts/linux_packages.sh"))


class Icons(unittest.TestCase):
    def test_every_size_the_linux_packages_install_is_made(self):
        linux = read("scripts/linux_packages.sh")
        sizes = re.search(r"for size in ([0-9 ]+); do", linux).group(1).split()
        for size in sizes:
            self.assertTrue((ROOT / f"assets/brand/icons/suhina-{size}.png").is_file(), size)

    def test_windows_has_its_icon(self):
        icon = (ROOT / "assets/brand/suhina.ico").read_bytes()
        # An icon file: reserved 0, type 1, and the seven sizes make_icons.py writes.
        self.assertEqual(icon[:4], b"\x00\x00\x01\x00")
        self.assertEqual(int.from_bytes(icon[4:6], "little"), 7)
        self.assertIn("assets/brand/suhina.ico", read("apps/suhina/build.rs").replace("../../", ""))


class WindowsInstaller(unittest.TestCase):
    def test_it_installs_where_the_mode_puts_programs_and_names_no_version(self):
        script = read("packaging/windows/suhina.iss")
        self.assertIn("DefaultDirName={autopf}\\Suhina\n", script)
        # No version in the uninstall entry: an update from inside Suhina would leave it stale.
        self.assertNotRegex(script, r"(?m)^AppVersion=")

    def test_it_removes_what_the_updater_leaves(self):
        script = read("packaging/windows/suhina.iss")
        staging = re.search(r'pub const STAGING: &str = "([^"]+)";', read("crates/update/src/install.rs")).group(1)
        self.assertIn(f'Name: "{{app}}\\{staging}"', script)
        patterns = re.findall(r'(?m)^Type: files; Name: "\{app\}\\([^"]+)"', script)

        def removed(name):
            return any(fnmatch.fnmatchcase(name.lower(), p.lower()) for p in patterns)

        # Every file a Windows package holds, and the copies the updater moves aside.
        names = windows_package_files()
        self.assertIn("suhina.exe", names)
        self.assertIn("LICENSE-viola-ex-machina-synth.txt", names)
        self.assertIn("LICENSE-signalsmith.txt", names)
        for name in names:
            self.assertTrue(removed(name), name)
            self.assertTrue(removed(name + ".old"), name + ".old")
            self.assertTrue(removed(name + ".old2"), name + ".old2")
        # A file of the person's own in the install folder stays.
        for name in ("notes.txt", "my plug-in.exe", "Todo.md", "backup.old"):
            self.assertFalse(removed(name), name)

    def test_it_asks_who_to_install_for_and_defaults_to_the_current_user(self):
        script = read("packaging/windows/suhina.iss")
        self.assertIn("PrivilegesRequired=lowest\n", script)
        self.assertIn("PrivilegesRequiredOverridesAllowed=dialog\n", script)
        # The file type and the uninstall entry follow the mode: never a fixed root.
        self.assertNotRegex(script, r"(?m)^Root: HK(CU|LM);")

    def test_the_updater_runs_the_setup_with_switches_the_setup_knows(self):
        script = read("packaging/windows/suhina.iss")
        source = read("crates/update/src/setup.rs")
        switches = re.search(r"pub const SWITCHES: \[&str; \d+\] = \[([^\]]+)\];", source).group(1)
        switches = re.findall(r'"([^"]+)"', switches)
        self.assertEqual(switches, ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/ALLUSERS", "/RELAUNCH=1"])
        # The setup starts Suhina again for the parameter the updater passes, as the person.
        self.assertIn("ExpandConstant('{param:RELAUNCH|0}') = '1'", script)
        self.assertRegex(script, r'(?m)^Filename: "\{app\}\\suhina\.exe"; Flags: nowait runasoriginaluser; Check: RelaunchAsked$')
        # The uninstaller's name is how the updater knows an installed Suhina.
        self.assertIn('pub const UNINSTALLER: &str = "unins000.exe";', source)
        self.assertIn("unins000.exe", read(".github/workflows/release.yml"))
        # The nightly's setup has the name the updater asks for.
        self.assertIn('format!("suhina-nightly-{platform}-setup.exe")', read("crates/update/src/github.rs"))
        self.assertIn('/DOutputBaseName=$env:PACKAGE-setup"', read(".github/workflows/release.yml"))

    def test_the_file_type_opens_suhina_with_the_file(self):
        script = read("packaging/windows/suhina.iss")
        self.assertIn('ValueData: """{app}\\suhina.exe"" ""%1"""', script)
        self.assertIn('ValueData: """{app}\\suhina.exe"",0"', script)


def windows_package_files():
    """The files release.yml's "Collect the package" step puts in a Windows package, read from the
    workflow, so a file added there is checked against the uninstaller without editing this list."""
    workflow = read(".github/workflows/release.yml")
    names = dict(re.findall(r"(?m)^  ([A-Z]+): (suhina[a-z-]*)$", workflow))
    step = workflow.split("- name: Collect the package", 1)[1].split("- name:", 1)[0]
    windows = step.split("Windows)", 1)[1].split(";;", 1)[0]
    loop = re.search(r'for bin in ((?:"\$[A-Z]+" ?)+); do', windows).group(1)
    files = {names[var] + ".exe" for var in re.findall(r"\$([A-Z]+)", loop)}
    files |= {names[var] + suffix for var, suffix in re.findall(r'"dist/\$PACKAGE/\$([A-Z]+)([^"$]+)"', windows)}
    common = step.split("esac", 1)[1]
    for sources in re.findall(r'(?m)^\s*cp ((?:\S+ )+)"dist/\$PACKAGE/"$', common):
        files |= {source.rsplit("/", 1)[-1] for source in sources.split()}
    for destination in re.findall(r'(?m)^\s*cp \S+ "dist/\$PACKAGE/([^"]+)"$', common):
        files.add(destination)
    return sorted(files)


class PackagingLicenses(unittest.TestCase):
    def test_packages_and_installers_carry_the_vendored_fft_license(self):
        for path in (
            ".github/workflows/test-build.yml",
            ".github/workflows/release.yml",
            "scripts/macos_dmg.sh",
            "scripts/linux_packages.sh",
            "docs/releasing.md",
        ):
            self.assertIn("LICENSE-viola-ex-machina-synth.txt", read(path), path)


class SystemPackages(unittest.TestCase):
    def test_the_deb_and_the_flatpak_say_who_updates_them_and_the_appimage_does_not(self):
        linux = read("scripts/linux_packages.sh")
        marker = re.search(r'pub const PACKAGE_MANAGER: &str = "([^"]+)";', read("crates/update/src/install.rs")).group(1)
        self.assertIn(f'echo deb > "$deb/usr/lib/suhina/{marker}"', linux)
        self.assertIn(f'echo Flatpak > "$flat/files/usr/lib/suhina/{marker}"', linux)
        self.assertEqual(linux.count(f"/{marker}\""), 2)


if __name__ == "__main__":
    unittest.main()
