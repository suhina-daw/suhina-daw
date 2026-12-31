# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Run the preset submission's steps against a fake GitHub and a stand-in checker, never the network."""

import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest import mock

import pr_description
import preset_submission as ps

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github/workflows/preset-submission.yml").read_text(encoding="utf-8")
REPO = "owner/repo"
BASE = "b" * 40
ADMIN = {"id": ps.ADMIN_ID, "login": "suhina-admin[bot]", "type": "Bot"}


def preset(name="Soft Room", device="eq", **more):
    return json.dumps({"format": "suhina-preset", "device": device, "name": name, **more}, indent=2, ensure_ascii=False)


def comment(content, user=ADMIN, title="any.preset.suhina", edited=False):
    return {"user": user, "body": f"`{title}`\n\n```json\n{content}\n```", "created_at": "2026-12-30T10:00:00Z",
            "updated_at": "2026-12-30T11:00:00Z" if edited else "2026-12-30T10:00:00Z"}


class FakeGitHub:
    """Keeps an issue, branches and pull requests as the endpoints the script calls would."""

    def __init__(self, comments, body=None, user=ADMIN, state="open", labels=("presets", "from-web-form")):
        self.comments = list(comments)
        self.issue = {"user": user, "state": state, "labels": [{"name": label} for label in labels],
                      "body": f"Text.\n<!-- preset-submission: {len(self.comments)} -->" if body is None else body}
        self.trees, self.commits, self.branches, self.pulls, self.writes = {}, {}, {}, [], []
        self.fail = None

    def files_at(self, commit):
        """The files of the commit the script made, or of a branch, whose name stands for its tip."""
        return self.trees["tree"] if commit == "commit" else self.branches[commit]

    @staticmethod
    def blob(file):
        content = file["content"].encode()
        return hashlib.sha1(b"blob %d\0" % len(content) + content).hexdigest()

    def pages(self, path):
        assert path == "issues/7/comments", path
        return self.comments

    def call(self, path, body=None, method=None):
        if body is not None:
            self.writes.append(path)
        if path == self.fail:
            raise ps.ApiError(502, "down")
        if path == "issues/7":
            return self.issue
        if path.startswith("pulls?"):
            head = re.search(r"head=owner:([^&]+)", path)[1]
            return [p for p in self.pulls if p["head"] == head]
        if path.startswith("git/ref/heads/"):
            if path[14:] not in self.branches:
                raise ps.ApiError(404, "Not Found")
            return {"object": {"sha": path[14:]}}
        if path == f"git/commits/{BASE}":
            return {"tree": {"sha": "basetree"}}
        if path == "git/trees":
            assert body["base_tree"] == "basetree"
            self.trees["tree"] = body["tree"]
            return {"sha": "tree"}
        if path == "git/commits":
            assert body["parents"] == [BASE]
            self.commits["commit"] = body
            return {"sha": "commit"}
        if path == "git/refs":
            name = body["ref"].removeprefix("refs/heads/")
            if name in self.branches:
                raise ps.ApiError(422, "Reference already exists")
            self.branches[name] = self.trees[self.commits[body["sha"]]["tree"]]
            return {}
        if path.startswith("compare/"):
            return {"files": [{"filename": f["path"], "status": f.get("status", "added"), "sha": self.blob(f)}
                              for f in self.files_at(path.split("...")[1])]}
        if path.startswith("git/trees/") and path.endswith("?recursive=1"):
            return {"tree": [{"path": f["path"], "mode": f.get("mode", "100644"), "type": f.get("type", "blob"),
                              "sha": self.blob(f)} for f in self.files_at(path[10:-12]) if not f.get("left_out")]}
        if path == "pulls":
            self.pulls.append({**body, "number": 8, "html_url": "https://example.test/8"})
            return self.pulls[-1]
        if path == "issues/7/comments":
            self.comments.append({"user": {"id": 1}, **body})
            return {}
        raise AssertionError(path)


class Submission(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.folder = self.root / "submission"
        self.presets = self.root / "repository/presets"
        (self.presets / "eq").mkdir(parents=True)
        (self.presets / "eq/Bass Room.eq.preset.suhina").write_text("{}")
        self.printed = io.StringIO()
        redirect = contextlib.redirect_stdout(self.printed)
        redirect.__enter__()
        self.addCleanup(redirect.__exit__, None, None, None)

    def collect(self, hub):
        return ps.collect(hub, REPO, 7, self.folder, self.presets)

    def refusal(self, *comments, **issue):
        with self.assertRaises(ps.Refused) as caught:
            self.collect(FakeGitHub(comments, **issue))
        self.assertFalse(self.folder.exists(), "a refused submission leaves no file")
        return str(caught.exception)

    def publish(self, hub):
        ps.publish(hub, REPO, 7, ps.read_files(self.folder), BASE, "next")

    def test_a_submission_becomes_one_pull_request_with_the_files_as_sent(self):
        contents = [preset(description="Käy @someone\u00a0"), preset("Pad 2", "fm-synth")]
        hub = FakeGitHub([comment(c, title="../../evil @someone") for c in contents])
        self.assertTrue(self.collect(hub))
        self.publish(hub)
        self.assertEqual(hub.branches, {"feature/preset-submission-7": [
            {"path": path, "mode": "100644", "type": "blob", "content": content} for path, content in
            zip(["presets/eq/Soft Room.eq.preset.suhina", "presets/fm-synth/Pad 2.fm-synth.preset.suhina"], contents)]})
        [pull] = hub.pulls
        self.assertEqual((pull["head"], pull["base"]), ("feature/preset-submission-7", "next"))
        self.assertEqual(pull["title"], "Presets: add 2 presets from the web form (#7)")
        self.assertIn("Closes #7\n", pull["body"])
        template = pr_description.sections(pr_description.TEMPLATE.read_text(encoding="utf-8"))
        self.assertEqual(pr_description.missing(pull["body"], template), [])
        for text in (pull["body"], hub.commits["commit"]["message"], self.printed.getvalue()):
            self.assertNotIn("Soft Room", text)
            self.assertNotIn("someone", text)
        # Again, also after the pull request is closed: nothing more is written.
        writes = list(hub.writes)
        self.publish(hub)
        self.assertFalse(self.collect(hub))
        self.assertEqual(hub.writes, writes)

    def test_a_run_that_failed_goes_on_from_its_branch(self):
        hub = FakeGitHub([comment(preset())])
        self.collect(hub)
        hub.fail = "pulls"
        with self.assertRaises(ps.ApiError):
            self.publish(hub)
        self.assertEqual((len(hub.branches), hub.pulls), (1, []))
        hub.fail, hub.writes = None, []
        self.publish(hub)
        self.assertEqual((hub.writes, len(hub.pulls)), (["pulls"], 1))

    def test_a_branch_with_other_files_is_left_alone(self):
        self.collect(FakeGitHub([comment(preset())]))
        [(path, content)] = ps.read_files(self.folder).items()
        good = {"path": path, "content": content.decode()}
        for files in ([], [{**good, "content": "{}"}], [{**good, "status": "modified"}],
                      [{**good, "mode": "100755"}], [{**good, "mode": "120000"}], [{**good, "left_out": True}],
                      [good, {"path": "build.rs", "content": ""}]):
            hub = FakeGitHub([])
            hub.branches["feature/preset-submission-7"] = files
            with self.subTest(files=files), self.assertRaises(SystemExit):
                self.publish(hub)
            self.assertEqual(hub.writes, [])

    def test_only_an_open_submission_of_the_app_is_read(self):
        copy = {"id": 5, "login": "suhina-admin[bot]", "type": "Bot"}
        for change in ({"user": copy}, {"state": "closed"}, {"labels": ["presets"]}, {"labels": ["from-web-form"]}):
            with self.subTest(change=change):
                self.assertFalse(self.collect(FakeGitHub([comment(preset())], **change)))
        # A bug report from the website that someone labelled `presets`.
        self.assertFalse(self.collect(FakeGitHub([comment(preset(), user=copy)], body="A bug.")))
        # Other people's comments are not part of a submission.
        hub = FakeGitHub([comment(preset()), comment(preset("Other"), user=copy)],
                         body="<!-- preset-submission: 1 -->")
        self.assertTrue(self.collect(hub))
        self.assertEqual(list(ps.read_files(self.folder)), ["presets/eq/Soft Room.eq.preset.suhina"])

    def test_every_comment_must_be_there_unedited(self):
        one = comment(preset())
        self.assertIn("says 2 presets, and 1", self.refusal(one, body="<!-- preset-submission: 2 -->"))
        self.assertIn("does not say", self.refusal(one, body="Text"))
        self.assertIn("does not say", self.refusal(one, body="<!-- preset-submission: 1 -->" * 2))
        self.assertIn("1 to 20", self.refusal(body="<!-- preset-submission: 0 -->"))
        self.assertIn("1 to 20", self.refusal(*[comment(preset(f"P{n}")) for n in range(21)]))
        self.assertIn("preset 2: the comment was edited", self.refusal(one, comment(preset("B"), edited=True)))

    def test_a_comment_is_a_name_and_one_json_block(self):
        good = comment(preset())["body"]
        for body in ("", preset(), good.split("\n", 1)[1], good + "\nmore", good + "\n" + good,
                     good.replace("```json", "```"), good[:-3]):
            with self.subTest(body=body):
                self.assertIn("preset 1:", self.refusal({**comment(""), "body": body}))
        self.assertTrue(self.collect(FakeGitHub([{**comment(""), "body": good.replace("\n", "\r\n") + "\r\n"}])))
        [content] = ps.read_files(self.folder).values()
        self.assertEqual(content.decode(), preset())

    def test_a_file_keeps_its_bytes(self):
        # 60,000 bytes is the checker's limit, so not one may be added.
        for number, end in enumerate(("", "\n", "\n\n")):
            content = preset().ljust(60000 - len(end)) + end
            hub, self.folder = FakeGitHub([comment(content)]), self.root / str(number)
            self.collect(hub)
            self.publish(hub)
            [file] = hub.branches["feature/preset-submission-7"]
            self.assertEqual((len(file["content"]), file["content"]), (60000, content))

    def test_a_path_never_leaves_its_device_folder(self):
        for device in ("", "..", "../eq", "eq/..", "/eq", "EQ", "eq\n", "e q", "-eq", "$(id)", "a" * 65, None, 3, ["eq"]):
            with self.subTest(device=device):
                self.assertIn("device:", self.refusal(comment(preset(device=device))))
        for name in ("", " A", "A ", ".A", "A.", "..", "../A", "a/b", "a\\b", "a:b", "a*", "a?", 'a"', "a<b", "a|b",
                     "a\nb", "a\0b", "a\u202eb", "a\u200bb", "\ud800a", "con", "NUL.x", "COM\u00b9", "lpt\u00b3.x", "é", "a" * 250, None, 3):
            with self.subTest(name=name):
                # As the escape, since a lone surrogate has no UTF-8.
                self.assertIn("name:", self.refusal(comment(json.dumps({"device": "eq", "name": name}))))

    def test_a_name_that_only_starts_like_a_reserved_one_passes(self):
        for name in ("COM10", "Contour", "LPT", "Null.1"):
            self.assertEqual(ps.preset_path(preset(name))[0], f"eq/{name}.eq.preset.suhina")

    def test_what_is_not_a_preset_file(self):
        for content in ("", "[]", "{", '{"name": "A", "name": "B", "device": "eq"}', "[" * 60000, "9" * 5000):
            with self.subTest(content=content[:40]):
                self.assertIn("not a", self.refusal(comment(content)))
        self.assertIn("larger than 64 KiB", self.refusal(comment(preset(description="é" * 40000))))

    def test_a_taken_key_is_refused(self):
        for name in ("Bass Room", "bass-room", "BASS  ROOM!"):
            self.assertIn("eq/bass-room", self.refusal(comment(preset(name))))
        self.assertIn("preset 2: name:", self.refusal(comment(preset("A b")), comment(preset("a-B"))))
        # The same name for another device is another key.
        self.assertTrue(self.collect(FakeGitHub([comment(preset("Bass Room", "fm-synth"))])))

    def test_the_repository_s_own_presets_follow_the_rules(self):
        files = list((ROOT / "presets").glob("*/*.preset.suhina"))
        keys = ps.existing_keys(ROOT / "presets")
        self.assertIn("eq/mid-side-widening", keys)
        self.assertEqual(len(keys), len(files))
        for file in files:
            path, key = ps.preset_path(file.read_text(encoding="utf-8"))
            self.assertEqual(path, f"{file.parent.name}/{file.name}")
            self.assertIn(key, keys)

    def test_only_files_where_they_belong_are_published(self):
        self.collect(FakeGitHub([comment(preset())]))
        extra = self.folder / "presets/eq/Other.eq.preset.suhina"
        extra.write_text(preset("Another"))
        with self.assertRaises(SystemExit):
            ps.read_files(self.folder)
        extra.unlink()
        (self.folder / "presets/eq/Soft Room.eq.preset.suhina").unlink()
        with self.assertRaises(SystemExit):
            ps.read_files(self.folder)

    def run_main(self, *args, **env):
        out = self.root / "output"
        out.write_text("")
        with mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(out), **env}):
            ps.main(["preset_submission.py", *map(str, args)])
        return dict(re.findall(r"(\w+)<<(?:\w+)\n(.*?)\n[0-9a-f]{32}\n", out.read_text(encoding="utf-8"), re.DOTALL))

    @unittest.skipIf(os.name == "nt", "the stand-in checker is a script")
    def test_the_checker_decides(self):
        checker = self.root / "checker"
        checker.write_text(f"""#!{sys.executable}
import os, sys
assert sys.argv[1:] == ["preset", "check", "presets"] and os.path.isdir("presets/eq")
code = int(open({str(self.root / "exit")!r}).read())
if code != 101: print("presets/eq/Soft Room.eq.preset.suhina: tags: ::error::none")
print("::warning::usage", file=sys.stderr)
sys.exit(1 if code == 101 else code)
""")
        checker.chmod(0o755)
        self.collect(FakeGitHub([comment(preset())]))
        (self.root / "exit").write_text("0")
        self.assertEqual(self.run_main("check", self.folder, checker), {"result": "passed"})
        (self.root / "exit").write_text("1")
        self.assertEqual(self.run_main("check", self.folder, checker), {
            "result": "refused", "refusal": "presets/eq/Soft Room.eq.preset.suhina: tags: ::error::none"})
        for code in ("2", "101"):  # 101: exit 1 without a fault, a checker that broke.
            (self.root / "exit").write_text(code)
            with self.assertRaises(SystemExit) as stopped:
                self.run_main("check", self.folder, checker)
            self.assertNotIn("\n", str(stopped.exception))
        # Nothing submitted starts a line of the log, where it could be a command.
        self.assertNotRegex(self.printed.getvalue(), r"(?m)^\s*::")

    def test_the_report_is_plain_text_and_said_once(self):
        hub = FakeGitHub([])
        refusal = "a: name: @someone closes #1 ````\n```\n<img src=x>\u202e"
        for _ in range(2):
            ps.report(hub, 7, refusal, "https://example.test/run")
        [said] = hub.comments
        self.assertIn("`````text\na: name: @someone closes #1 ````\n```\n<img src=x>\N{REPLACEMENT CHARACTER}\n`````\n",
                      said["body"])
        ps.report(hub, 7, "", "https://example.test/run")
        self.assertIn("[the run](https://example.test/run) stopped", hub.comments[-1]["body"])
        ps.report(hub, 7, "x\n" * 50000, "")
        self.assertLess(len(hub.comments[-1]["body"]), 65536)


class Workflow(unittest.TestCase):
    def job(self, name):
        return re.split(r"(?m)^  \w+:\n", WORKFLOW.split(f"\n  {name}:\n", 1)[1])[0]

    def test_only_publishing_has_the_app_s_key(self):
        for name in ("check", "report"):
            self.assertNotRegex(self.job(name), r"secrets\.|environment:")
        self.assertNotIn("write", self.job("check"))
        # The step that reads the issue has the token; the build and the checker have none.
        self.assertEqual(self.job("check").count("github.token"), 1)
        self.assertNotIn("env:", self.job("check").split("Install ALSA", 1)[1])
        self.assertIn("    if: needs.check.outputs.result == 'passed'\n", self.job("publish"))
        self.assertEqual(re.findall(r"permission-\S+: \w+", self.job("publish")),
                         ["permission-contents: write", "permission-pull-requests: write"])
        self.assertNotIn("refusal", self.job("publish"))

    def test_a_run_that_stops_is_reported(self):
        # A job that is stopped, by hand or at its timeout, can count as cancelled.
        for job in ("check", "publish"):
            for result in ("failure", "cancelled"):
                self.assertIn(f"needs.{job}.result == '{result}'", self.job("report"))

    def test_no_expression_reaches_a_script(self):
        for line in re.findall(r"(?m)^\s*(?:- )?run: (.*)$", WORKFLOW):
            self.assertNotIn("${{", line)
            self.assertNotEqual(line, "|")
        self.assertNotRegex(WORKFLOW, r"issue\.(title|body)|comment\.")

    def test_actions_are_pinned_and_the_app_is_the_script_s(self):
        for action in re.findall(r"uses: (\S+)", WORKFLOW):
            self.assertRegex(action, r"^(\./\S+|\S+@[0-9a-f]{40})$")
        self.assertIn(f"github.event.issue.user.id == {ps.ADMIN_ID}\n", WORKFLOW)
        self.assertEqual(WORKFLOW.count("persist-credentials: false"), WORKFLOW.count("actions/checkout@"))


if __name__ == "__main__":
    unittest.main()
