# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Tests for nightly_macos.py: python3 -m unittest discover -s scripts -p 'test_*.py'"""

import hashlib
import json
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

import nightly_macos as nm
import nightly_notes as nn

ROOT = Path(__file__).resolve().parent.parent
REPO = "suhina-daw/suhina-daw"
RUN = "51811410848"
RANGE = "<!-- nightly-range: 058e2b3..c923239 -->"
OTHER_RANGE = "<!-- nightly-range: c923239..7a23446 -->"
NOTES = "### New since the previous nightly\n\n- Export: a fix"
SITE = f"https://github.com/{REPO}"


def job(name, conclusion="success", job_id=1, runner="GitHub Actions 1", steps=("Build",)):
    return {
        "id": job_id,
        "name": name,
        "conclusion": conclusion,
        "runner_name": runner,
        "steps": [{"name": s} for s in steps],
    }


def macos(what, job_id=9):
    if what == nm.BUILT:
        return job(nm.JOB, job_id=job_id)
    if what == nm.FAILED:
        return job(nm.JOB, "failure", job_id=job_id)
    # What GitHub's API said of the nightlies of December 23 to 25, 2026.
    return job(nm.JOB, "cancelled", job_id=job_id, runner="", steps=())


def jobs(what, windows="success", job_id=9):
    return [
        job("version"),
        job("build (linux-x86_64)"),
        job("build (windows-x86_64)", windows),
        macos(what, job_id),
        job("build (linux installers)"),
    ]


def release(tag, release_id, with_macos=False, body=""):
    names = ["suhina-nightly-linux-x86_64.tar.gz", "suhina-nightly-windows-x86_64.zip"]
    if with_macos:
        names += [nm.PACKAGE, "Suhina-nightly-macos-universal.dmg"]
    return {"tag_name": tag, "id": release_id, "body": body, "assets": [{"name": n} for n in names]}


class State(unittest.TestCase):
    def test_each_end_of_the_macos_build(self):
        for what in nm.STATES:
            with self.subTest(what=what):
                self.assertEqual(nm.state(jobs(what)), what)

    def test_a_build_cancelled_after_it_got_a_machine_failed(self):
        self.assertEqual(nm.state([job(nm.JOB, "cancelled")]), nm.FAILED)

    def test_a_run_without_the_job_is_an_error(self):
        with self.assertRaises(ValueError):
            nm.state([job("version")])

    def test_the_job_and_the_package_are_named_as_the_workflow_names_them(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertIn("name: build (${{ matrix.name }})", workflow)
        self.assertIn("- name: macos-universal\n", workflow)
        check = (ROOT / "scripts/release_packages_check.sh").read_text(encoding="utf-8")
        self.assertIn('"suhina-$name-macos-universal.tar.gz"', check)


class Note(unittest.TestCase):
    def test_says_why_and_where_the_latest_macos_build_is(self):
        text = nm.note(nm.NO_MACHINE, REPO, RUN, "nightly-20261223")
        self.assertIn("GitHub had no free Mac", text)
        self.assertIn(f"[nightly-20261223]({SITE}/releases/tag/nightly-20261223)", text)
        failed = nm.note(nm.FAILED, REPO, RUN, None)
        self.assertIn(f"The macOS build failed ([its log]({SITE}/actions/runs/{RUN}))", failed)
        self.assertNotIn("latest nightly", failed)
        self.assertEqual(nm.note(nm.BUILT, REPO, RUN, "nightly-20261223"), "")

    def test_the_latest_with_macos_is_by_day_and_then_by_number(self):
        releases = [
            release("nightly", 1, True),
            release("nightly-20261225", 2),
            release("nightly-20261223", 3, True),
            release("nightly-20261223-10", 4, True),
            release("nightly-20261223-2", 5, True),
            release("v0.1.0", 6, True),
        ]
        self.assertEqual(nm.latest_with_macos(releases), "nightly-20261223-10")
        self.assertIsNone(nm.latest_with_macos(releases[:2]))


class FakeGitHub:
    """The releases and one Release run, whose macOS build ends as `ends` says, attempt by attempt."""

    def __init__(self, releases=(), ends=(), windows="success", conclusion="failure", newest=int(RUN)):
        self.releases = {r["tag_name"]: r for r in releases}
        self.ends = list(ends)
        self.windows = windows
        self.conclusion = conclusion
        self.newest = newest
        self.attempt = 1
        self.uploads = []
        self.rerun = []
        self.failures = 0
        # The PATCH requests, by release id, that GitHub refuses.
        self.refused = set()
        # The tags of the releases GitHub does not let be read.
        self.unread = set()
        # Called at each upload, for what others do meanwhile.
        self.meanwhile = lambda: None

    def __call__(self, args, stdin=None):
        if args[:2] == ["release", "upload"]:
            files = args[3 : args.index("--repo")]
            names = [Path(f).name for f in files]
            self.uploads.append((args[2], names))
            self.releases[args[2]]["assets"] += [{"name": n} for n in names]
            self.meanwhile()
            return ""
        path = next(a for a in args if a.startswith("repos/"))
        if path.endswith("/rerun"):
            self.rerun.append(int(path.split("/")[-2]))
            self.attempt += 1
            return "{}"
        if "PATCH" in args and int(path.rsplit("/", 1)[1]) in self.refused:
            raise RuntimeError("gh api -X: HTTP 502")
        if "PATCH" in args:
            for item in self.releases.values():
                if item["id"] == int(path.rsplit("/", 1)[1]):
                    item["body"] = json.loads(stdin)["body"]
            return "{}"
        if "/releases/tags/" in path:
            tag = path.rsplit("/", 1)[1]
            if tag in self.unread:
                raise RuntimeError("gh api repos: HTTP 502")
            if tag not in self.releases:
                raise RuntimeError("gh api repos: gh: Not Found (HTTP 404)")
            return json.dumps(self.releases[tag])
        if "/releases?" in path:
            return json.dumps(list(self.releases.values()))
        if "/workflows/release.yml/runs?" in path:
            return json.dumps({"workflow_runs": [{"id": self.newest}]})
        if "/jobs?" in path:
            what = self.ends[self.attempt - 1]
            return json.dumps({"jobs": jobs(what, self.windows, job_id=100 + self.attempt)})
        if path.endswith(f"/runs/{RUN}"):
            if self.failures:
                self.failures -= 1
                raise RuntimeError("gh api: HTTP 502")
            done = self.ends[self.attempt - 1] == nm.BUILT
            return json.dumps(
                {
                    "id": int(RUN),
                    "status": "completed",
                    "run_attempt": self.attempt,
                    "conclusion": "success" if done else self.conclusion,
                    "head_branch": "next",
                }
            )
        raise AssertionError(args)


def body(what, line=RANGE):
    paragraph = nm.note(what, REPO, RUN, "nightly-20261223")
    middle = f"{paragraph}\n\n" if paragraph else ""
    return f"**A development build.**\n\n{middle}The desktop app is `suhina`.\n\n{NOTES}\n\n{line}\n"


class Settle(unittest.TestCase):
    TAG = "nightly-20261225"

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dist = Path(folder.name)
        for name in ("suhina-nightly-linux-x86_64.tar.gz", nm.PACKAGE, f"{nm.PACKAGE}.sha256"):
            (self.dist / name).write_text("x", encoding="utf-8")

    def github(self, rolling_line=RANGE):
        posted = nn.mark_posted(nn.compose(body(nm.NO_MACHINE), NOTES))
        return FakeGitHub(
            [
                release("nightly", 1, body=body(nm.NO_MACHINE, rolling_line)),
                release(self.TAG, 2, body=posted),
                release("nightly-20261223", 3, True),
            ]
        )

    def test_a_late_build_is_added_and_the_paragraph_goes(self):
        gh = self.github()
        nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.BUILT)
        files = [nm.PACKAGE, f"{nm.PACKAGE}.sha256"]
        self.assertEqual(gh.uploads, [("nightly", files), (self.TAG, files)])
        self.assertEqual(gh.releases["nightly"]["body"], body(nm.BUILT))
        # The notes and their markers stay, so nothing is posted to Discord a second time.
        dated = gh.releases[self.TAG]["body"]
        self.assertEqual(dated, nn.mark_posted(nn.compose(body(nm.BUILT), NOTES)))

    def test_a_newer_rolling_nightly_is_left_alone(self):
        gh = self.github(OTHER_RANGE)
        nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.BUILT)
        self.assertEqual([tag for tag, _ in gh.uploads], [self.TAG])
        self.assertEqual(gh.releases["nightly"]["body"], body(nm.NO_MACHINE, OTHER_RANGE))

    def test_still_without_a_machine_nothing_changes(self):
        gh = self.github()
        before = json.dumps(gh.releases)
        done = nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.NO_MACHINE)
        self.assertEqual(done, [f"{self.TAG} stays as it is, without macOS"])
        self.assertEqual((json.dumps(gh.releases), gh.uploads), (before, []))

    def test_a_build_that_then_failed_changes_the_reason(self):
        gh = self.github()
        nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.FAILED)
        self.assertEqual(gh.releases["nightly"]["body"], body(nm.FAILED))
        self.assertEqual(gh.uploads, [])

    def test_a_missing_package_adds_nothing(self):
        (self.dist / nm.PACKAGE).unlink()
        gh = self.github()
        with self.assertRaises(ValueError):
            nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.BUILT)
        self.assertEqual(gh.uploads, [])

    def test_lacks_is_for_a_nightly_that_is_out_without_macos(self):
        gh = self.github()
        for tag, expected in ((self.TAG, "yes"), ("nightly-20261223", "no"), ("nightly-20261224", "no")):
            self.assertEqual(nm.lacks(gh, REPO, tag), expected)

    def test_a_question_github_did_not_answer_is_not_a_no(self):
        def broken(args, stdin=None):
            raise RuntimeError("gh api repos: HTTP 502")

        with self.assertRaises(RuntimeError):
            nm.lacks(broken, REPO, self.TAG)

    def test_stopping_halfway_is_finished_by_starting_again(self):
        for release_id in (1, 2):
            with self.subTest(release_id=release_id):
                gh = self.github()
                gh.refused = {release_id}
                with self.assertRaises(RuntimeError):
                    nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.BUILT)
                self.assertEqual(nm.lacks(gh, REPO, self.TAG), "yes")
                gh.refused = set()
                nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.BUILT)
                self.assertEqual(nm.lacks(gh, REPO, self.TAG), "no")
                self.assertEqual(gh.releases["nightly"]["body"], body(nm.BUILT))
                self.assertIn(nn.POSTED, gh.releases[self.TAG]["body"])

    def test_notes_published_during_the_upload_stay(self):
        gh = self.github()
        dated = gh.releases[self.TAG]
        dated["body"] = body(nm.NO_MACHINE)
        gh.meanwhile = lambda: dated.update(body=nn.mark_posted(nn.compose(dated["body"], NOTES)))
        nm.settle(gh, REPO, RUN, self.TAG, self.dist, nm.BUILT)
        self.assertEqual(dated["body"], nn.mark_posted(nn.compose(body(nm.BUILT), NOTES)))


class Retry(unittest.TestCase):
    def retry(self, gh):
        slept = []
        result = nm.retry(gh, REPO, RUN, slept.append)
        return result, slept

    def test_starts_the_macos_job_until_it_is_built(self):
        gh = FakeGitHub(ends=[nm.NO_MACHINE, nm.NO_MACHINE, nm.BUILT])
        result, slept = self.retry(gh)
        self.assertEqual(gh.rerun, [101, 102])
        self.assertIn("macOS built", result)
        self.assertEqual(slept, [nm.PAUSE, nm.PAUSE])

    def test_gives_up_after_its_last_attempt(self):
        gh = FakeGitHub(ends=[nm.NO_MACHINE] * (nm.ATTEMPTS + 1))
        self.retry(gh)
        self.assertEqual(len(gh.rerun), nm.ATTEMPTS)

    def test_what_is_not_started_again(self):
        for name, gh in {
            "a build that failed": FakeGitHub(ends=[nm.FAILED]),
            "another system's failure": FakeGitHub(ends=[nm.NO_MACHINE], windows="failure"),
            "a run someone cancelled": FakeGitHub(ends=[nm.NO_MACHINE], conclusion="cancelled"),
            "an older run": FakeGitHub(ends=[nm.NO_MACHINE], newest=int(RUN) + 1),
        }.items():
            with self.subTest(name):
                self.retry(gh)
                self.assertEqual(gh.rerun, [])

    def test_a_few_failed_questions_to_github_do_not_stop_it(self):
        gh = FakeGitHub(ends=[nm.NO_MACHINE, nm.BUILT])
        gh.failures = nm.POLL_FAILURES - 1
        self.retry(gh)
        self.assertEqual(gh.rerun, [101])
        gh = FakeGitHub(ends=[nm.NO_MACHINE, nm.BUILT])
        gh.failures = nm.POLL_FAILURES
        with self.assertRaises(RuntimeError):
            self.retry(gh)


class Discord(unittest.TestCase):
    def test_the_post_begins_with_why_macos_is_missing(self):
        sent = []
        gh = FakeGitHub([release("nightly-20261225", 2, body=body(nm.NO_MACHINE)), release("nightly", 1)])
        nn.publish("nightly-20261225", NOTES, REPO, "https://discord.test/hook", gh, lambda *a: sent.append(a[3]) or {"id": "9001"})
        text = sent[0]["embeds"][0]["description"]
        self.assertTrue(text.startswith("**No macOS build in this nightly.** GitHub had no free Mac"), text)
        self.assertIn("- Export: a fix", text)
        self.assertNotIn("<!--", text)
        self.assertIn(nn.MACOS_START, gh.releases["nightly-20261225"]["body"])

    def test_macos_added_during_the_post_stays_added(self):
        gh = FakeGitHub([release("nightly-20261225", 2, body=body(nm.NO_MACHINE)), release("nightly", 1)])
        dated = gh.releases["nightly-20261225"]

        def send(*_):
            dated["body"] = nn.MACOS_NOTE.sub("", dated["body"])
            return {"id": "9001"}

        nn.publish("nightly-20261225", NOTES, REPO, "https://discord.test/hook", gh, send)
        self.assertEqual(dated["body"], nn.mark_posted(nn.compose(body(nm.BUILT), NOTES)))

    def test_a_release_not_read_after_the_post_is_still_marked_posted(self):
        gh = FakeGitHub([release("nightly-20261225", 2, body=body(nm.NO_MACHINE)), release("nightly", 1)])

        def send(*_):
            gh.unread.add("nightly-20261225")
            return {"id": "9001"}

        done = nn.publish("nightly-20261225", NOTES, REPO, "https://discord.test/hook", gh, send)
        self.assertEqual(
            gh.releases["nightly-20261225"]["body"], nn.mark_posted(nn.compose(body(nm.NO_MACHINE), NOTES))
        )
        self.assertEqual(done[-1], "posted to Discord")

    def test_long_notes_make_room_for_it(self):
        first = nn.macos_note(body(nm.NO_MACHINE))
        long = f"{nn.HEADING}\n\n" + "\n".join("- " + "x" * 70 for _ in range(80))
        text = nn.description(long, first)
        self.assertLessEqual(len(text), nn.EMBED_LIMIT)
        self.assertTrue(text.startswith(first))
        self.assertTrue(text.endswith("\n…"))


class Workflow(unittest.TestCase):
    """What the publishing jobs of release.yml depend on."""

    def setUp(self):
        self.source = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")

    def condition(self, name):
        block = re.search(rf"(?ms)^  {name}:\n(.*?)(?=^  \S|\Z)", self.source).group(1)
        return re.search(r"(?m)^    if: (.*)$", block).group(1)

    def test_the_jobs_that_write_a_nightlys_notes_wait_for_each_other(self):
        notes = (ROOT / ".github/workflows/nightly-notes.yml").read_text(encoding="utf-8")
        for name, source, job in (("release.yml", self.source, "nightly"), ("nightly-notes.yml", notes, "publish")):
            with self.subTest(name):
                block = re.search(rf"(?ms)^  {job}:\n(.*?)(?=^  \S|\Z)", source).group(1)
                found = re.search(r"(?m)^    concurrency:\n((?:      .*\n)+)", block).group(1)
                self.assertEqual(
                    [line.strip() for line in found.splitlines()],
                    ["group: nightly", "cancel-in-progress: false", "queue: max"],
                )

    def test_a_release_still_needs_every_system(self):
        self.assertEqual(self.condition("release"), "github.ref_type == 'tag'")

    def test_main_does_not_follow_a_macos_build_that_broke(self):
        self.assertIn("needs.nightly.outputs.macos != 'failed'", self.condition("promote"))

    def test_the_package_check_lets_only_macos_be_missing(self):
        script = ROOT / "scripts/release_packages_check.sh"
        listed = re.search(r"(?ms)^expected=\((.*?)^\)", script.read_text(encoding="utf-8")).group(1)
        names = [n.replace("${name}", "nightly").replace("$name", "nightly") for n in re.findall(r'"([^"]+)"', listed)]

        def check(folder, *flags):
            return subprocess.run(
                ["bash", str(script), str(folder), "nightly", *flags], capture_output=True, text=True, check=False
            )

        with tempfile.TemporaryDirectory() as folder:
            for name in names:
                if "macos" not in name:
                    (Path(folder) / name).write_bytes(b"x")
                    record = f"{hashlib.sha256(b'x').hexdigest()}  {name}\n"
                    (Path(folder) / f"{name}.sha256").write_bytes(record.encode())
            partial = check(folder, "--without-macos")
            self.assertEqual(partial.returncode, 0, partial.stderr)
            self.assertEqual(len(partial.stdout.splitlines()), 12)
            strict = check(folder)
            self.assertEqual(strict.returncode, 1)
            self.assertIn("macos-universal", strict.stderr)
            (Path(folder) / "suhina-nightly-windows-x86_64.zip").unlink()
            self.assertEqual(check(folder, "--without-macos").returncode, 1)
            self.assertEqual(check(folder, "--other").returncode, 2)


if __name__ == "__main__":
    unittest.main()
