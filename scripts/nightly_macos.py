#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""The nightly's macOS build, which the nightly does not wait for (docs/releasing.md › A nightly
without macOS). For .github/workflows/release.yml and release-macos-retry.yml:

    nightly_macos.py state               what became of this run's macOS build: `built`,
                                         `no-machine` (GitHub never gave the job a runner) or
                                         `failed`
    nightly_macos.py note STATE          the paragraph for the release page saying why macOS is
                                         missing; nothing when it was built
    nightly_macos.py lacks TAG           whether that nightly is out without macOS: `yes`, also when
                                         adding it stopped halfway, or `no`, also when there is no
                                         such release
    nightly_macos.py settle TAG DIST STATE
                                         on a nightly published without macOS: adds the package from
                                         DIST and takes the paragraph out, or, still without one,
                                         brings the paragraph up to date
    nightly_macos.py retry               starts the run's macOS build again until GitHub has a
                                         machine for it, at most ATTEMPTS times

Environment: GITHUB_REPOSITORY, RUN_ID and GH_TOKEN (for gh). Standard library and gh only.
"""

from __future__ import annotations

import json
import os
import sys
import time
from pathlib import Path
from typing import Callable

import nightly_notes as nn

JOB = "build (macos-universal)"
PACKAGE = "suhina-nightly-macos-universal.tar.gz"
BUILT, NO_MACHINE, FAILED = "built", "no-machine", "failed"
STATES = (BUILT, NO_MACHINE, FAILED)
# GitHub gives up on a job about 15 minutes after it was queued, so with the pause and the jobs
# that follow, the attempts take three to four hours: done well before the next nightly.
ATTEMPTS = 6
PAUSE = 15 * 60
POLL = 60
# Consecutive failed questions to GitHub before the retry gives up.
POLL_FAILURES = 5

Gh = nn.Gh
Sleep = Callable[[float], None]


def state(jobs: list[dict]) -> str:
    """What became of the macOS build. A job GitHub found no runner for ends as cancelled with no
    runner and no steps; one that started and broke has both."""
    job = next((j for j in jobs if j["name"] == JOB), None)
    if job is None:
        raise ValueError(f"the run has no job {JOB!r}")
    if job["conclusion"] == "success":
        return BUILT
    if job["conclusion"] == "cancelled" and not job.get("runner_name") and not job.get("steps"):
        return NO_MACHINE
    return FAILED


def run_jobs(gh: Gh, repo: str, run_id: str) -> list[dict]:
    """The jobs of the run's latest attempt."""
    return json.loads(gh(["api", f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100"], None))["jobs"]


def has_package(release: dict) -> bool:
    return any(asset["name"] == PACKAGE for asset in release.get("assets", []))


def latest_with_macos(releases: list[dict]) -> str | None:
    """The tag of the newest dated nightly that has the macOS package."""

    def order(tag: str) -> tuple[int, int]:
        _, day, *again = tag.split("-")
        return int(day), int(again[0]) if again else 1

    tags = [r["tag_name"] for r in releases if nn.TAG.fullmatch(r["tag_name"]) and has_package(r)]
    return max(tags, key=order, default=None)


def note(what: str, repo: str, run_id: str, latest: str | None) -> str:
    """The paragraph for the release page, between the markers nightly_notes.py finds it by."""
    if what == BUILT:
        return ""
    site = f"https://github.com/{repo}"
    if what == NO_MACHINE:
        why = (
            "GitHub had no free Mac to build it on. If one frees up in the next few hours, the macOS "
            "build is added to this page."
        )
    else:
        why = f"The macOS build failed ([its log]({site}/actions/runs/{run_id}))."
    text = f"**No macOS build in this nightly.** {why}"
    if latest:
        text += f" The latest nightly with macOS is [{latest}]({site}/releases/tag/{latest})."
    return f"{nn.MACOS_START}\n{text}\n{nn.MACOS_END}"


def current_note(gh: Gh, repo: str, run_id: str, what: str) -> str:
    if what == BUILT:
        return ""
    releases = json.loads(gh(["api", f"repos/{repo}/releases?per_page=100"], None))
    return note(what, repo, run_id, latest_with_macos(releases))


def lacks(gh: Gh, repo: str, tag: str) -> str:
    """The paragraph counts as well as the package: `settle` takes it out last, so while it is there
    the macOS files may not all be."""
    try:
        found = nn.release(gh, repo, tag)
    except RuntimeError as error:
        if "HTTP 404" in str(error):
            return "no"
        raise
    return "yes" if nn.macos_note(found.get("body") or "") or not has_package(found) else "no"


def settle(gh: Gh, repo: str, run_id: str, tag: str, dist: Path, what: str) -> list[str]:
    """Brings the dated nightly `tag`, and the rolling one while it is the same build, up to date
    with what became of the macOS build. Everything else on them stays: the other packages, the
    notes and the markers, so nothing is posted to Discord again. The dated one's paragraph changes
    last, so a run that stops halfway is finished by starting it again (`lacks`)."""
    files = sorted(str(f) for f in dist.glob("*-macos-universal.*")) if what == BUILT else []
    if what == BUILT and not any(Path(f).name == PACKAGE for f in files):
        raise ValueError(f"{PACKAGE} is not in {dist}")
    paragraph = current_note(gh, repo, run_id, what)
    line = nn.range_line(nn.release(gh, repo, tag).get("body") or "")
    same = bool(line) and nn.range_line(nn.release(gh, repo, "nightly").get("body") or "") == line
    done = []
    for name in ("nightly", tag) if same else (tag,):
        if files:
            gh(["release", "upload", name, *files, "--repo", repo, "--clobber"], None)
            done.append(f"macOS added to {name}")
        # Read after the upload, which takes a while: the notes may have been published meanwhile.
        release = nn.release(gh, repo, name)
        body = release.get("body") or ""
        new = nn.MACOS_NOTE.sub(lambda _: f"{paragraph}\n\n" if paragraph else "", body)
        if new != body:
            nn.set_body(gh, repo, release["id"], new)
            done.append(f"the macOS paragraph brought up to date on {name}")
    return done or [f"{tag} stays as it is, without macOS"]


def worth_retrying(run: dict, jobs: list[dict]) -> bool:
    """Whether only a machine for macOS was missing. A run someone cancelled is not started again,
    and neither is one whose other builds failed: it publishes nothing with macOS either."""
    others = [j for j in jobs if j["name"].startswith("build (") and j["name"] != JOB]
    return (
        run["conclusion"] == "failure"
        and state(jobs) == NO_MACHINE
        and all(j["conclusion"] == "success" for j in others)
    )


def ended_run(gh: Gh, repo: str, run_id: str, attempt: int, sleep: Sleep) -> dict:
    """The run once its attempt number `attempt`, or a later one, has ended."""
    failures = 0
    while True:
        try:
            run = json.loads(gh(["api", f"repos/{repo}/actions/runs/{run_id}"], None))
            failures = 0
            if run["status"] == "completed" and run["run_attempt"] >= attempt:
                return run
        except RuntimeError as error:
            failures += 1
            if failures == POLL_FAILURES:
                raise
            print(f"asking again: {error}")
        sleep(POLL)


def newest_run(gh: Gh, repo: str, branch: str) -> int:
    path = f"repos/{repo}/actions/workflows/release.yml/runs?branch={branch}&per_page=1"
    return json.loads(gh(["api", path], None))["workflow_runs"][0]["id"]


def retry(gh: Gh, repo: str, run_id: str, sleep: Sleep = time.sleep) -> str:
    """Starts the macOS job again, and with it the jobs that wait for it, while GitHub has no
    machine for it. Returns why it stopped."""
    attempt = 1
    for _ in range(ATTEMPTS):
        run = ended_run(gh, repo, run_id, attempt, sleep)
        jobs = run_jobs(gh, repo, run_id)
        if not worth_retrying(run, jobs):
            return f"attempt {run['run_attempt']}: macOS {state(jobs)}, run {run['conclusion']}; nothing to start again"
        sleep(PAUSE)
        # Someone may have started it by hand meanwhile: then its end is waited for instead.
        run = ended_run(gh, repo, run_id, attempt, sleep)
        attempt = run["run_attempt"] + 1
        if newest_run(gh, repo, run["head_branch"]) != run["id"]:
            return "a newer Release run has started; it brings its own macOS build"
        jobs = run_jobs(gh, repo, run_id)
        if not worth_retrying(run, jobs):
            return f"attempt {run['run_attempt']}: macOS {state(jobs)}; nothing to start again"
        job = next(j for j in jobs if j["name"] == JOB)
        gh(["api", "-X", "POST", f"repos/{repo}/actions/jobs/{job['id']}/rerun"], None)
        print(f"started attempt {attempt}", flush=True)
    return f"started {ATTEMPTS} times; the next nightly tries again"


def main(argv: list[str]) -> int:
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    run_id = os.environ.get("RUN_ID", "")
    gh = nn.run_gh
    try:
        match argv:
            case ["state"]:
                print(state(run_jobs(gh, repo, run_id)))
            case ["note", what] if what in STATES:
                print(current_note(gh, repo, run_id, what))
            case ["lacks", tag]:
                print(lacks(gh, repo, tag))
            case ["settle", tag, dist, what] if what in STATES:
                print("\n".join(settle(gh, repo, run_id, tag, Path(dist), what)))
            case ["retry"]:
                print(retry(gh, repo, run_id))
            case _:
                print(__doc__, file=sys.stderr)
                return 2
    except (RuntimeError, ValueError, KeyError) as error:
        print(f"::error::{error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
