# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Run the PR workflow scripts against local Git history and mocked GitHub answers.

Run with `python -m unittest discover -s scripts -p 'test_pr_workflows.py'`.
Requires Git, Bash (Git for Windows on Windows), and Node.js; no network is used.
"""

import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

from claim_bot_test import job_script
from workflow_test_env import workflow_env

ROOT = Path(__file__).resolve().parent.parent
WORKFLOWS = ROOT / ".github" / "workflows"


class CiChangesTests(unittest.TestCase):
    def test_script_tests_only_print_simulated_annotations_on_failure(self):
        ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        args = ci.split("run: python3 -m unittest discover ", 1)[1].splitlines()[0]
        command = [sys.executable, "-m", "unittest", "discover", *shlex.split(args)]
        with tempfile.TemporaryDirectory() as folder:
            scripts = Path(folder) / "scripts"
            scripts.mkdir()
            (scripts / "test_annotations.py").write_text(
                "import unittest\n"
                "class Annotations(unittest.TestCase):\n"
                "    def test_pass(self):\n"
                "        print('::error::simulated')\n"
                "    def test_fail(self):\n"
                "        print('useful diagnostic')\n"
                "        self.fail('real failure')\n",
                encoding="utf-8",
            )
            result = subprocess.run(command, cwd=folder, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            output = result.stdout + result.stderr
            self.assertNotIn("::error::simulated", output)
            self.assertIn("useful diagnostic", output)
            self.assertIn("real failure", output)

    def test_only_older_copies_of_the_same_default_branch_cache_are_retired(self):
        ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        cleanup = ci.split("\n  cache-cleanup:\n", 1)[1].split("\n  # The render-path", 1)[0]
        self.assertIn("github.event_name == 'push' && github.ref_name == github.event.repository.default_branch", cleanup)
        self.assertNotIn("actions/checkout", cleanup)
        result = subprocess.run(
            ["node", "-e", CACHE_HARNESS], input=job_script(cleanup), env=workflow_env(),
            check=True, text=True, capture_output=True,
        )
        self.assertEqual(json.loads(result.stdout), [2, 10])

    def test_test_workflow_changes_run_the_full_suite(self):
        ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        changes = ci.split("\n  changes:\n", 1)[1].split("\n  docs:\n", 1)[0]
        script = job_script(changes.replace("run: |", "script: |"))
        # Give the real path filters the file list of a one-file pull request.
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder) / "outputs"
            for path, full in [
                (".github/workflows/ci.yml", "true"),
                (".github/workflows/ci-tests.yml", "true"),
                (".github/workflows/docs-generated.yml", "false"),
            ]:
                with self.subTest(path=path):
                    output.write_text("", encoding="utf-8")
                    subprocess.run(
                        ["bash", "-eo", "pipefail", "-c",
                         'git() { if [ "$1" = diff ]; then echo "$CHANGED"; fi; }\n' + script],
                        cwd=folder, check=True,
                        env=workflow_env(CHANGED=path, GITHUB_OUTPUT=str(output), BASE="base", PROMOTED="false"),
                    )
                    flags = dict(line.split("=") for line in output.read_text(encoding="utf-8").splitlines())
                    self.assertEqual(flags, dict(code=full, deny=full, pack=full, probe="false"))

    def test_partitions_run_whenever_the_test_archive_was_uploaded(self):
        tests = (WORKFLOWS / "ci-tests.yml").read_text(encoding="utf-8")
        build = tests.split("\n  build:\n", 1)[1].split("\n  bridge:\n", 1)[0]
        run = tests.split("\n  run:\n", 1)[1]
        # The output is the upload's, and the upload comes before every check that may fail after it.
        self.assertIn("      archive: ${{ steps.archive.outputs.artifact-id }}\n", build)
        upload = build.index("      - id: archive\n        uses: actions/upload-artifact@")
        for check in ("Documentation tests", "Native device export runtime", "Native CLAP and VST3 artifacts"):
            self.assertLess(upload, build.index(f"      - name: {check}"), check)
        # The job's condition is JavaScript too, so Node answers for each way the build job can end.
        # It may not ask for the bridge job: `needs` has none here, as on Linux.
        condition = " ".join(run.split("    if: >-\n", 1)[1].split("\n    name:", 1)[0].split())
        cases = [
            (False, "success", "123", True),
            (False, "failure", "123", True),  # a doc test or a device export check failed
            (False, "failure", "", False),  # the tests did not compile
            (False, "success", "", True),  # a successful build is never left untested
            (True, "failure", "123", False),
        ]
        result = subprocess.run(
            ["node", "-e", CONDITION_HARNESS], input=json.dumps([condition, [case[:3] for case in cases]]),
            env=workflow_env(), check=True, text=True, capture_output=True,
        )
        self.assertEqual(json.loads(result.stdout), [case[3] for case in cases])
        # Only the steps that need the 32-bit host wait for the job that builds it.
        bridge_steps = [line for line in run.splitlines() if "matrix.partition == strategy.job-total" in line]
        self.assertEqual(len(bridge_steps), 2)
        for line in bridge_steps:
            self.assertTrue(line.endswith("&& needs.bridge.result == 'success'"), line)


CONDITION_HARNESS = r"""
const [condition, cases] = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
console.log(JSON.stringify(cases.map(([stopped, result, archive]) => {
  const needs = { build: { result, outputs: { archive } } };
  return new Function("cancelled", "needs", `return (${condition});`)(() => stopped, needs);
})));
"""


CACHE_HARNESS = r"""
const script = require("node:fs").readFileSync(0, "utf8");
const AsyncFunction = Object.getPrototypeOf(async function(){}).constructor;
const context = { ref: "refs/heads/next", repo: { owner: "owner", repo: "repo" } };
const linux = "v0-rust-test-Linux-x64-62c48308-";
const mac = "v0-rust-check-macos-Darwin-arm64-9046580a-";
const cache = (id, key, overrides = {}) => ({
  id, key, ref: context.ref, version: "paths", size_in_bytes: 100,
  created_at: "2027-01-01T10:00:00Z", ...overrides,
});
const recent = { created_at: "2027-01-01T12:00:00Z" };
const actionCaches = [
  cache(1, linux + "aaaaaaaa", recent),
  cache(9, mac + "aaaaaaaa", recent),
  cache(2, linux + "bbbbbbbb"),
  cache(3, linux + "cccccccc", { ref: "refs/pull/42/merge" }),
  cache(4, linux + "dddddddd", { version: "other-paths" }),
  cache(5, linux.replace("62c48308", "11111111") + "eeeeeeee"),
  cache(6, linux.replace("Linux", "Windows_NT") + "ffffffff"),
  cache(7, "v0-rust-test-build-windows-x86_64-Windows_NT-x64-12345678-00000000"),
  cache(8, "v0-rust-test-build-windows-x86_64-Windows_NT-x64-12345678-11111111",
        { created_at: "2026-12-01T10:00:00Z" }),
  cache(10, mac + "bbbbbbbb"),
];
const removed = [];
const github = {
  request: async (method, options) => {
    if (method.startsWith("GET ")) return { data: { actions_caches: actionCaches } };
    if (method === "DELETE /repos/{owner}/{repo}/actions/caches/{cache_id}") removed.push(options.cache_id);
    else throw new Error(method);
  },
};
new AsyncFunction("github", "context", "core", script)(github, context, { info() {} })
  .then(() => console.log(JSON.stringify(removed)));
"""


class EnvironmentTests(unittest.TestCase):
    def test_workflow_processes_get_only_tool_paths_and_explicit_inputs(self):
        with mock.patch.dict(os.environ, {"PATH": "tools", "GH_TOKEN": "secret", "BASH_ENV": "hook",
                                          "GITHUB_OUTPUT": "out", "PERSONAL_KEY": "private"}, clear=True):
            self.assertEqual(workflow_env(FAKE="fixture"), {"PATH": "tools", "FAKE": "fixture"})


class DcoTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory(prefix="suhina-dco-")
        self.addCleanup(self.directory.cleanup)
        self.cwd = Path(self.directory.name)
        self.env = workflow_env(
            GIT_AUTHOR_NAME="Contributor",
            GIT_AUTHOR_EMAIL="contributor@example.invalid",
            GIT_COMMITTER_NAME="Contributor",
            GIT_COMMITTER_EMAIL="contributor@example.invalid",
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
        )
        self.git("init", "--quiet")
        self.tree = self.git("mktree", input="")
        self.base = self.commit("Base")
        self.git("update-ref", "refs/remotes/origin/main", self.base)
        workflow = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        dco_job = workflow.split("\n  dco:\n", 1)[1].split("\n  ci:\n", 1)[0]
        # Reuse the existing literal-block reader for the shell step as well.
        self.script = job_script(dco_job.replace("run: |", "script: |"))
        self.bash = shutil.which("bash")
        if os.name == "nt":
            git_bash = Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "Git/bin/bash.exe"
            if git_bash.is_file():
                self.bash = str(git_bash)
        self.assertIsNotNone(self.bash, "Bash is required for the DCO workflow test")

    def git(self, *args, input=None):
        return subprocess.run(
            ["git", *args], cwd=self.cwd, env=self.env, input=input,
            capture_output=True, text=True, check=True,
        ).stdout.strip()

    def commit(self, message, *parents):
        args = ["commit-tree", self.tree, "-m", message]
        for parent in parents:
            args.extend(["-p", parent])
        return self.git(*args)

    def check_dco(self, head):
        merge = self.commit("Synthetic PR merge", self.base, head)
        # actions/checkout creates this remote ref in pull_request runs.
        self.git("update-ref", "refs/remotes/pull/999/merge", merge)
        return subprocess.run(
            [self.bash, "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", self.script],
            cwd=self.cwd, env=dict(self.env, BASE=self.base, HEAD=head),
            capture_output=True, text=True,
        )

    def test_unsigned_fork_commit_is_rejected_despite_pull_merge_ref(self):
        head = self.commit("Unsigned fork change", self.base)
        result = self.check_dco(head)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn(head, result.stdout)
        self.assertIn("has no 'Signed-off-by:", result.stdout)

    def test_signed_fork_commit_on_unsigned_upstream_branch_passes(self):
        upstream = self.commit("Unsigned upstream change", self.base)
        self.git("update-ref", "refs/remotes/origin/feature/parent", upstream)
        head = self.commit(
            "Fork change\n\nSigned-off-by: Contributor <contributor@example.invalid>", upstream,
        )
        result = self.check_dco(head)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_unsigned_fork_commit_on_upstream_branch_is_still_rejected(self):
        upstream = self.commit("Unsigned upstream change", self.base)
        self.git("update-ref", "refs/remotes/origin/feature/parent", upstream)
        head = self.commit("Unsigned fork change", upstream)
        result = self.check_dco(head)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn(head, result.stdout)
        self.assertNotIn(upstream, result.stdout)


OVERLAP_HARNESS = r'''
const fs = require("node:fs");
const input = JSON.parse(fs.readFileSync(0, "utf8"));
const AsyncFunction = Object.getPrototypeOf(async function(){}).constructor;
const run = new AsyncFunction("github", "context", "core", input.script);
const state = { comments: [], warnings: [], fetched: [] };
const repo = "suhina-daw/suhina-daw";
const context = {
  repo: { owner: "suhina-daw", repo: "suhina-daw" },
  payload: { pull_request: {
    number: 999, body: "", base: { ref: "main" },
    head: { ref: "feature/current", repo: { full_name: repo } },
  } },
};
const github = {
  rest: {
    pulls: { listFiles: "files" },
    issues: {
      listForRepo: "issues", listComments: "comments",
      updateComment: async args => state.comments.push(args.body),
      createComment: async args => state.comments.push(args.body),
    },
  },
  graphql: async (query, variables) => {
    if (input.fail_page !== null && Number(variables.cursor || 0) === input.fail_page) throw new Error("fixture page failure");
    return { repository: {
    pullRequest: { closingIssuesReferences: { nodes: [] } },
    pullRequests: {
      pageInfo: {
        hasNextPage: Number(variables.cursor || 0) + 100 < input.pulls.length,
        endCursor: String(Number(variables.cursor || 0) + 100),
      },
      nodes: input.pulls.slice(Number(variables.cursor || 0), Number(variables.cursor || 0) + 100).map(p => ({
      number: p.number, title: "Work", headRefName: `feature/${p.number}`,
      baseRefName: "main", headRepository: { nameWithOwner: repo },
      files: { totalCount: p.totalCount || 1, nodes: [{
        path: p.path,
        ...(query.includes("changeType") ? { changeType: p.changeType || "MODIFIED" } : {}),
      }] },
    })) },
  } };
  },
  paginate: async (method, args) => {
    if (method === "files") {
      if (args.pull_number === 999) return input.mine || [{ filename: "a.rs" }];
      state.fetched.push(args.pull_number);
      const p = input.pulls.find(p => p.number === args.pull_number);
      if (p.fail) throw new Error("fixture API failure");
      return p.files;
    }
    if (method === "issues") return [];
    if (input.no_previous) return [];
    return [{ id: 1, user: { type: "Bot" }, body: "<!-- overlap -->\nEarlier notice" }];
  },
};
run(github, context, { warning: message => state.warnings.push(message) })
  .then(() => console.log(JSON.stringify(state)))
  .catch(error => { console.error(error); process.exitCode = 1; });
'''


class OverlapTests(unittest.TestCase):
    def run_notice(self, pulls, mine=None, fail_page=None, no_previous=False):
        script = job_script((WORKFLOWS / "overlap.yml").read_text(encoding="utf-8"))
        result = subprocess.run(
            ["node", "-e", OVERLAP_HARNESS], env=workflow_env(),
            input=json.dumps(dict(script=script, pulls=pulls, mine=mine, fail_page=fail_page, no_previous=no_previous)),
            capture_output=True, text=True, check=True,
        )
        return json.loads(result.stdout)

    def test_later_page_failure_preserves_existing_notice(self):
        pulls = [dict(number=n, path="a.rs") for n in range(1, 102)]
        state = self.run_notice(pulls, fail_page=100)
        self.assertEqual(state["comments"], [])
        self.assertTrue(any("finish reading" in w for w in state["warnings"]))

    def test_later_page_failure_still_reports_known_overlap_as_incomplete(self):
        pulls = [dict(number=n, path="unrelated.rs") for n in range(1, 102)]
        pulls[0]["path"] = "a.rs"
        state = self.run_notice(pulls, fail_page=100, no_previous=True)
        self.assertIn("#1 Work", state["comments"][0])
        self.assertIn("scan is incomplete", state["comments"][0])
        self.assertNotIn("No other open", state["comments"][0])

    def test_other_pr_rename_compares_old_name(self):
        state = self.run_notice([dict(
            number=1, path="b.rs", changeType="RENAMED",
            files=[dict(filename="b.rs", previous_filename="a.rs")],
        )])
        self.assertIn("#1 Work", state["comments"][0])
        self.assertEqual(state["fetched"], [1])

    def test_overlap_on_later_open_pr_pages_is_reported(self):
        pulls = [dict(number=n, path="unrelated.rs") for n in range(1, 202)]
        pulls[100]["path"] = "a.rs"
        pulls[200]["path"] = "a.rs"
        state = self.run_notice(pulls)
        self.assertIn("#101 Work", state["comments"][0])
        self.assertIn("#201 Work", state["comments"][0])
        self.assertEqual(state["warnings"], [])

    def test_failed_pagination_keeps_known_files_and_checks_later_prs(self):
        state = self.run_notice([
            dict(number=1, path="a.rs", totalCount=101, fail=True),
            dict(number=2, path="a.rs"),
        ])
        self.assertIn("#1 Work", state["comments"][0])
        self.assertIn("#2 Work", state["comments"][0])
        self.assertTrue(any("#1" in warning for warning in state["warnings"]))

    def test_paginated_files_include_overlap_beyond_first_page(self):
        state = self.run_notice([dict(
            number=1, path="unrelated.rs", totalCount=101,
            files=[dict(filename="unrelated.rs"), dict(filename="a.rs")],
        )])
        self.assertIn("#1 Work", state["comments"][0])

    def test_ordinary_overlap_does_not_need_another_rest_fetch(self):
        state = self.run_notice([dict(number=1, path="a.rs")])
        self.assertIn("#1 Work", state["comments"][0])
        self.assertEqual(state["fetched"], [])

    def test_current_pr_rename_still_compares_old_name(self):
        state = self.run_notice(
            [dict(number=1, path="a.rs")],
            mine=[dict(filename="b.rs", previous_filename="a.rs")],
        )
        self.assertIn("#1 Work", state["comments"][0])


CLOSES_HARNESS = r"""
const fs = require("node:fs");
const input = JSON.parse(fs.readFileSync(0, "utf8"));
const AsyncFunction = Object.getPrototypeOf(async function(){}).constructor;
const run = new AsyncFunction("github", "context", "core", input.script);
const state = { comments: [], warnings: [], looked_up: [] };
const context = {
  repo: { owner: "suhina-daw", repo: "suhina-daw" },
  payload: { pull_request: { number: 999, title: input.title, body: input.body } },
};
const github = {
  rest: { issues: {
    listComments: "comments",
    get: async args => {
      state.looked_up.push(args.issue_number);
      if (!input.open.includes(args.issue_number)) throw Object.assign(new Error("Not Found"), { status: 404 });
      return { data: { state: "open", title: `Issue ${args.issue_number}` } };
    },
    updateComment: async args => state.comments.push(args.body),
    createComment: async args => state.comments.push(args.body),
  } },
  graphql: async () => ({ repository: { pullRequest: { closingIssuesReferences: { nodes: [] } } } }),
  paginate: async () => [],
};
run(github, context, { warning: message => state.warnings.push(message) })
  .then(() => console.log(JSON.stringify(state)))
  .catch(error => { console.error(error); process.exitCode = 1; });
"""


class ClosesNoticeTests(unittest.TestCase):
    def run_notice(self, body, open_issues, title="Deps: Bump a crate"):
        script = job_script((WORKFLOWS / "closes-notice.yml").read_text(encoding="utf-8"))
        result = subprocess.run(
            ["node", "-e", CLOSES_HARNESS],
            input=json.dumps(dict(script=script, title=title, body=body, open=open_issues)),
            capture_output=True, text=True, check=True,
        )
        return json.loads(result.stdout)

    def test_upstream_numbers_in_release_notes_are_not_issues_here(self):
        # The shapes a dependency update's description quotes upstream release notes in.
        body = (
            "Bumps [a-crate](https://github.com/upstream/a-crate) from 1.0.0 to 1.1.0.\n"
            '<li>Fix a menu (<a href="https://redirect.github.com/upstream/a-crate/pull/461">#461</a>)</li>\n'
            "<li>Fix a gap (<a\n  href='https://github.com/upstream/a-crate/issues/1466'><code>#1466</code></a>)</li>\n"
            "- Fix a row ([#1270](https://github.com/upstream/a-crate/issues/1270))\n"
            "- A repository whose name only starts as this one's: "
            "[#17](https://github.com/suhina-daw/suhina-daw-status/issues/17)\n"
        )
        state = self.run_notice(body, open_issues=[17, 461, 1270, 1466])
        self.assertEqual(state["comments"], [])
        self.assertEqual(state["looked_up"], [])
        self.assertEqual(state["warnings"], [])

    def test_plain_numbers_and_links_to_this_repository_are_still_listed(self):
        body = (
            "Follows the change in #12.\n"
            "See [#13](https://github.com/suhina-daw/suhina-daw/issues/13) and "
            '<a href="https://github.com/Suhina-DAW/suhina-daw/issues/14">#14</a>, '
            "and [the notes](docs/notes.md) for #15.\n"
            "Closes #16\n"
        )
        state = self.run_notice(body, open_issues=[12, 13, 14, 15, 16], title="Fix: a row")
        self.assertEqual(state["looked_up"], [12, 13, 14, 15])
        for number in (12, 13, 14, 15):
            self.assertIn(f"- #{number} Issue {number}", state["comments"][0])
        self.assertNotIn("#16", state["comments"][0].split("\n\nIf this pull request")[0])

    def test_removing_an_upstream_link_keeps_the_numbers_around_it(self):
        body = (
            # No closing phrase is made of a keyword and the number after a removed link.
            "Closes [upstream](https://github.com/upstream/a-crate/issues/461)\n#12\n"
            'Fixes <a href="https://github.com/upstream/a-crate/issues/463">upstream</a>\n#13\n'
            # Only the link goes from a bracketed list.
            "[#14, [#462](https://github.com/upstream/a-crate/pull/462)]\n"
            # This repository, with nothing or a fragment after its name.
            "[#15](https://github.com/suhina-daw/suhina-daw#readme) "
            "[#16](https://redirect.github.com/suhina-daw/suhina-daw)\n"
        )
        state = self.run_notice(body, open_issues=[12, 13, 14, 15, 16, 461, 462, 463], title="Fix: a row")
        self.assertEqual(state["looked_up"], [12, 13, 14, 15, 16])
        for number in (12, 13, 14, 15, 16):
            self.assertIn(f"- #{number} Issue {number}", state["comments"][0])


if __name__ == "__main__":
    unittest.main()
