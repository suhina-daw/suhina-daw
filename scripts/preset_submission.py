# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Turn an approved preset submission into a pull request (.github/workflows/preset-submission.yml).

    python3 scripts/preset_submission.py collect <folder>
    python3 scripts/preset_submission.py check <folder> <checker>
    python3 scripts/preset_submission.py publish <folder>
    python3 scripts/preset_submission.py report

The project's admin site opens an issue for each approved submission: one comment for each preset,
and `<!-- preset-submission: N -->` in the issue's body with their number (ADR 0014 › Amendment:
presets sent through the website). `collect` reads them and writes the files under
`<folder>/presets/`, `check` runs `suhina-cli preset check` on them, `publish` opens the pull
request and `report` says in the issue why there is none. Each runs in the job that has only the
access it needs.

What people sent is data here. A path is made from the preset's device id and name once both are
checked, never from the comment's own file name; a submitted text is never printed to the run's
log, where a line can be a command to the runner, and never written into a commit message or a pull
request, where `@someone` and `closes #1` mean something.
"""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys

# The admin site's App, `suhina-admin[bot]`. Its user id cannot be taken by another account, as a
# name or a label can. The workflow's `if` has the same number.
ADMIN_ID = 362878470
LABELS = {"presets", "from-web-form"}
MAX_PRESETS = 20
MAX_BYTES = 64 * 1024  # ADR 0014 › 4
MAX_REPORT = 20_000

ENDING = ".preset.suhina"
DEVICE = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")
COUNT = re.compile(r"<!-- preset-submission: ([0-9]{1,4}) -->")
# The file's name in backticks, then one json block and nothing else. No line of valid JSON starts
# with a backtick, so a second block inside the match is refused as not JSON.
COMMENT = re.compile(r"\s*`[^\n]*`[ \t]*\n\s*```json[ \t]*\n(.*?)\n```\s*", re.DOTALL)
# Names Windows keeps for devices. It reads a superscript digit as the digit.
RESERVED = {"CON", "PRN", "AUX", "NUL", *(f"{port}{n}" for port in ("COM", "LPT") for n in "123456789\u00b9\u00b2\u00b3")}
MARKER = "<!-- preset-submission-report -->"


class Refused(Exception):
    """The submission cannot become a pull request; the text says why, for the issue."""


class ApiError(Exception):
    def __init__(self, status, message):
        super().__init__(f"GitHub answered {status}: {message}")
        self.status = status


class Api:
    def __init__(self, repo):
        self.prefix = f"repos/{repo}/"

    def call(self, path, body=None, method=None):
        command = ["gh", "api", self.prefix + path]
        if body is not None:
            command += ["--method", method or "POST", "--input", "-"]
        result = subprocess.run(command, input=None if body is None else json.dumps(body), capture_output=True,
                                text=True, encoding="utf-8", timeout=60)
        if result.returncode != 0:
            status = re.search(r"\(HTTP (\d+)\)", result.stderr)
            raise ApiError(int(status[1]) if status else 0, result.stderr.strip()[:500])
        return json.loads(result.stdout)

    def pages(self, path):
        rows = []
        for page in range(1, 101):
            some = self.call(f"{path}{'&' if '?' in path else '?'}per_page=100&page={page}")
            rows += some
            if len(some) < 100:
                return rows
        raise ApiError(0, f"{path} has more than 100 pages")


def branch_of(issue):
    return f"feature/preset-submission-{issue}"


def pull_of(api, repo, issue):
    """The pull request this issue has had, open, merged or closed."""
    owner = repo.split("/")[0]
    pulls = api.call(f"pulls?state=all&head={owner}:{branch_of(issue)}&per_page=1")
    return pulls[0] if pulls else None


def key_name(name):
    """A preset's name in its key, as `key_name` in crates/device-registry/src/stock_files.rs."""
    return "-".join(re.findall(r"[a-z0-9]+", name.lower()))


def existing_keys(presets):
    return {f"{path.parent.name}/{key_name(path.name[:-len(f'.{path.parent.name}{ENDING}')])}"
            for path in presets.glob(f"*/*{ENDING}")}


def no_repeats(pairs):
    found = dict(pairs)
    if len(found) != len(pairs):
        raise ValueError("a field is given twice")
    return found


def preset_path(content):
    """`<device id>/<file name>` of a preset, from what the file holds, and its key."""
    try:
        preset = json.loads(content, object_pairs_hook=no_repeats)
    except (ValueError, RecursionError) as error:
        raise Refused(f"not a JSON file: {error}") from None
    if not isinstance(preset, dict):
        raise Refused("not a preset: the file holds no JSON object")
    device, name = preset.get("device"), preset.get("name")
    if not isinstance(device, str) or len(device) > 64 or not DEVICE.fullmatch(device):
        raise Refused("device: not a device id")
    # The rules of `check_preset_name` (crates/device-registry/src/lib.rs), and no hidden
    # characters. A space at an end would be lost where the preset is read.
    if (not isinstance(name, str) or not name or name != name.strip() or name != name.strip(".")
            or re.search(r'[/\\:*?"<>|]', name) or not name.isprintable()
            or name.split(".")[0].upper() in RESERVED):
        raise Refused("name: cannot be a file's name")
    file = f"{name}.{device}{ENDING}"
    if len(file.encode("utf-8")) > 255:
        raise Refused("name: too long for a file's name")
    if not key_name(name):
        raise Refused("name: needs a letter from a to z or a digit")
    return f"{device}/{file}", f"{device}/{key_name(name)}"


def read_submission(body, comments, taken):
    """The files of a submission, path under presets/ to bytes; `None` when it is not one."""
    # Someone else's comment on the issue is not part of what was approved.
    comments = [c for c in comments if (c.get("user") or {}).get("id") == ADMIN_ID]
    counts = COUNT.findall(body or "")
    if not counts and not comments:
        return None  # An ordinary report from the website that got the label `presets`.
    if len(counts) != 1:
        raise Refused("The issue's text does not say how many presets were sent.")
    count = int(counts[0])
    if not 1 <= count <= MAX_PRESETS:
        raise Refused(f"A submission has 1 to {MAX_PRESETS} presets, and this one says {count}.")
    if len(comments) != count:
        raise Refused(f"The issue's text says {count} presets, and {len(comments)} comments have one.")
    files, faults, taken = {}, [], set(taken)
    for number, comment in enumerate(comments, 1):
        try:
            # Anyone with write access can edit the App's comment, and its author stays the App.
            if comment["updated_at"] != comment["created_at"]:
                raise Refused("the comment was edited after it was approved")
            found = COMMENT.fullmatch(comment["body"].replace("\r\n", "\n"))
            if not found:
                raise Refused("the comment is not a file name and one json block")
            # The line break before the closing fence belongs to the block, not to the file.
            content = found[1].encode("utf-8")
            if len(content) > MAX_BYTES:
                raise Refused(f"larger than {MAX_BYTES // 1024} KiB")
            path, key = preset_path(found[1])
            if key in taken:
                raise Refused(f"name: there is already a preset with the key {key}")
            taken.add(key)
            files[path] = content
        except Refused as fault:
            faults.append(f"preset {number}: {fault}")
    if faults:
        raise Refused("\n".join(faults))
    return files


def collect(api, repo, issue_number, folder, presets):
    """Writes the submitted files under `folder`. False when there is nothing to do."""
    pull = pull_of(api, repo, issue_number)
    if pull:
        print(f"This submission already has pull request #{pull['number']}.")
        return False
    issue = api.call(f"issues/{issue_number}")
    if (issue.get("pull_request") or issue["user"]["id"] != ADMIN_ID or issue["state"] != "open"
            or not LABELS <= {label["name"] for label in issue["labels"]}):
        print("Not an open issue of the admin site's App with both labels.")
        return False
    files = read_submission(issue["body"], api.pages(f"issues/{issue_number}/comments"), existing_keys(presets))
    if files is None:
        print("Not a preset submission.")
        return False
    for path, content in files.items():
        target = folder / "presets" / path
        target.parent.mkdir(parents=True, exist_ok=True)
        with target.open("xb") as file:
            file.write(content)
    print(f"Read {len(files)} presets.")
    return True


def check(folder, checker):
    # Run from the folder, so the messages name presets/<device id>/<file> and not the runner's path.
    result = subprocess.run([str(checker), "preset", "check", "presets"], cwd=folder, capture_output=True,
                            text=True, encoding="utf-8", errors="replace", timeout=900)
    if result.returncode == 1 and result.stdout.strip():
        raise Refused(result.stdout.strip())
    if result.returncode != 0:
        # Quoted, so no line of it can be a command to the runner.
        raise SystemExit(f"The checker did not run ({result.returncode}): {result.stderr[:2000]!r}")
    print("The checker passed every preset.")


def read_files(folder):
    """The checked files from the other job, each path tried again before it is written anywhere."""
    files = {}
    for file in sorted(p for p in folder.rglob("*") if not p.is_dir()):
        content = file.read_bytes()
        path, _ = preset_path(content.decode("utf-8"))
        if file.is_symlink() or file.relative_to(folder).as_posix() != f"presets/{path}":
            raise SystemExit("A checked file is not where its device and name put it.")
        files[f"presets/{path}"] = content
    if not 1 <= len(files) <= MAX_PRESETS:
        raise SystemExit(f"{len(files)} checked files.")
    return files


def description(issue, files):
    devices = [path.split("/")[1] for path in files]
    listed = "\n".join(f"- `{device}`: {devices.count(device)}" for device in sorted(set(devices)))
    # Every section of .github/pull_request_template.md, and no text of the sender's.
    return f"""## What and why

Closes #{issue}

Adds presets sent through the form on suhina.org and approved on the project's admin site. Number of presets for each device:

{listed}

Only preset files are added.

## Where the knowledge comes from

The sender's own presets, as they are in #{issue}.

## How to check it

1. Open Suhina from the test build and click **New project**. You should see an empty project.
2. Press **Ctrl+B** (Cmd+B on macOS) if the browser on the left is hidden. Under **Library**, click **Presets**, then **Stock presets**, then a device listed above. You should see the new presets among the others.
3. Drag a new preset onto a track's name. You should see the device with the preset's values at the bottom of the window. Listen to it.

## How I tested it

`suhina-cli preset check` passed for every file before this pull request was opened. A maintainer still has to listen to them.

## Checklist

- [x] Every file is `presets/<device id>/<name>.<device id>.preset.suhina`, and none replaces a preset that was there.
- [ ] The sender's right to give the presets under CC0 1.0 is confirmed ([DCO](https://github.com/suhina-daw/suhina-daw/blob/main/CONTRIBUTING.md#developer-certificate-of-origin)).
- [ ] Names, tags and descriptions name no commercial product or its presets.
- [ ] A maintainer has listened to every preset.
"""


def publish(api, repo, issue, files, base_sha, base_branch):
    pull = pull_of(api, repo, issue)
    if pull:
        print(f"This submission already has pull request #{pull['number']}.")
        return
    branch = branch_of(issue)
    count = f"{len(files)} preset{'s' if len(files) > 1 else ''}"
    title = f"Presets: add {count} from the web form (#{issue})"
    try:
        tip = api.call(f"git/ref/heads/{branch}")["object"]["sha"]
    except ApiError as error:
        if error.status != 404:
            raise
        base = api.call(f"git/commits/{base_sha}")
        tree = api.call("git/trees", {"base_tree": base["tree"]["sha"], "tree": [
            {"path": path, "mode": "100644", "type": "blob", "content": content.decode("utf-8")}
            for path, content in files.items()]})
        commit = api.call("git/commits", {"message": title, "tree": tree["sha"], "parents": [base_sha]})
        # Creating a branch fails when it exists, so another run's files are never replaced.
        api.call("git/refs", {"ref": f"refs/heads/{branch}", "sha": commit["sha"]})
        tip = commit["sha"]
    # Also a branch an earlier run left without a pull request: it must hold the files checked now.
    compared = api.call(f"compare/{base_sha}...{tip}")
    there = {file["filename"]: (file["status"], file["sha"]) for file in compared["files"]}
    blobs = {path: hashlib.sha1(b"blob %d\0" % len(content) + content).hexdigest() for path, content in files.items()}
    # The comparison does not tell a file from a link or a program with the same content; the tree does.
    # GitHub leaves entries out of a very large tree, and one that is not there is not accepted.
    tree = api.call(f"git/trees/{tip}?recursive=1")["tree"]
    entries = {entry["path"]: (entry["mode"], entry["type"], entry["sha"]) for entry in tree}
    if (there != {path: ("added", blob) for path, blob in blobs.items()}
            or any(entries.get(path) != ("100644", "blob", blob) for path, blob in blobs.items())):
        raise SystemExit(f"The branch {branch} holds something else than the checked files. "
                         "A maintainer has to look at it; nothing was changed.")
    pull = api.call("pulls", {"title": title, "head": branch, "base": base_branch,
                              "body": description(issue, files)})
    print(f"OPENED_PR=#{pull['number']} {pull['html_url']}")


def fenced(text):
    """`text` as a block nothing in it can end, so it makes no mention, link or HTML."""
    text = "".join(c if c.isprintable() or c == "\n" else "\N{REPLACEMENT CHARACTER}" for c in text)
    if len(text) > MAX_REPORT:
        text = text[:MAX_REPORT] + "\n(cut here)"
    fence = "`" * (max([2, *map(len, re.findall("`+", text))]) + 1)
    return f"{fence}text\n{text}\n{fence}"


def report(api, issue, refusal, run_url):
    if refusal:
        body = ("No pull request was opened, because the presets did not pass the check:\n\n"
                f"{fenced(refusal)}\n\n"
                "The presets are taken only as they were approved, so a corrected one is a new submission.")
    else:
        body = (f"The presets were not refused, but [the run]({run_url}) stopped before it was done. "
                "A maintainer can read its log and run the failed jobs again.")
    body += f"\n\n{MARKER}"
    before = [c for c in api.pages(f"issues/{issue}/comments") if MARKER in c["body"]]
    if before and before[-1]["body"] == body:
        return
    api.call(f"issues/{issue}/comments", {"body": body})


def output(**values):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as file:
        for name, value in values.items():
            end = secrets.token_hex(16)
            file.write(f"{name}<<{end}\n{value}\n{end}\n")


def main(argv):
    command, folder = argv[1], Path(argv[2]) if len(argv) > 2 else None
    env = os.environ
    try:
        if command == "check":
            check(folder, Path(argv[3]).resolve())
            output(result="passed")
            return
        repo, issue = env["GITHUB_REPOSITORY"], int(env["ISSUE"])
        api = Api(repo)
        if command == "collect":
            presets = Path(__file__).resolve().parent.parent / "presets"
            output(result="collected" if collect(api, repo, issue, folder, presets) else "nothing")
        elif command == "publish":
            publish(api, repo, issue, read_files(folder), env["GITHUB_SHA"], env["BASE_BRANCH"])
        elif command == "report":
            report(api, issue, env["REFUSAL"], env["RUN_URL"])
        else:
            raise SystemExit(__doc__)
    except Refused as refusal:
        if command not in ("collect", "check"):
            raise SystemExit("A checked file is no longer a preset.") from None
        print("The submission is refused; the issue says why.")
        output(result="refused", refusal=str(refusal)[:MAX_REPORT + 1])


if __name__ == "__main__":
    main(sys.argv)
