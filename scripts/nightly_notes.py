#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Publishes the notes of a dated nightly and posts the nightly to Discord, for
.github/workflows/nightly-notes.yml (docs/releasing.md › Nightly notes).

The notes are written by a scheduled agent that may start workflows but not edit releases, so it
hands them over as this workflow's input. Anyone who can start the workflow can hand in text that
ends up on a public release page and in Discord, so the notes are checked first (`problems`):
they start with the nightly heading, carry no HTML, images, @, character references or
reference-style link definitions, and link only to this repository. Then:

  1. The dated release's notes section (from `### New since the previous nightly` to the hidden
     `nightly-range` line) is replaced and `<!-- notes: composed -->` added; the rolling `nightly`
     gets the same when it is the same build.
  2. Unless the dated release already says `<!-- discord: posted -->`, the notes go to the
     releases channel as one embed. Record the attempt first. An uncertain delivery
     needs a maintainer to reconcile the pending marker before another attempt.

A nightly without macOS says why in a paragraph above its notes (scripts/nightly_macos.py writes
it, between MACOS_START and MACOS_END). The notes leave it alone, and the post begins with it.

Environment: TAG, NOTES, GITHUB_REPOSITORY, GH_TOKEN (for gh) and DISCORD_WEBHOOK (optional:
without it nothing is posted). Standard library and gh only; the webhook URL is never printed.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import urllib.parse
from typing import Callable

import discord_api

HEADING = "### New since the previous nightly"
COMPOSED = "<!-- notes: composed -->"
POSTED = "<!-- discord: posted -->"
PENDING = "<!-- discord: pending -->"
TAG = re.compile(r"^nightly-[0-9]{8}(-[0-9]+)?$")
RANGE = re.compile(r"^<!-- nightly-range: [0-9a-f]*\.\.[0-9a-f]+ -->$", re.MULTILINE)
MACOS_START = "<!-- macos: missing -->"
MACOS_END = "<!-- macos: end -->"
# The whole paragraph with the blank line after it; its text is the group.
MACOS_NOTE = re.compile(rf"{re.escape(MACOS_START)}\n(.*?)\n{re.escape(MACOS_END)}\n*", re.DOTALL)
URL = re.compile(r"[a-zA-Z][a-zA-Z0-9+.-]*://[^\s)\]]+|www\.[^\s)\]]+")
# The target of a Markdown link, whatever its scheme.
LINK = re.compile(r"\]\(\s*([^)\s]*)")
# Markdown decodes character references in links (`https&#58;//…`) and resolves reference-style
# links (`[x][r]` with `[r]: url`), and neither form is caught by URL or LINK, so both are refused:
# the notes have no use for them. A definition can follow a block quote's `>` or a list marker, so
# any `]:` is refused, not only one at the start of a line; the notes' own links are `](`.
CHARACTER_REFERENCE = re.compile(r"&(#[0-9]+|#[xX][0-9a-fA-F]+|[A-Za-z][A-Za-z0-9]*);")
REFERENCE_DEFINITION = re.compile(r"\]:")
# A Markdown escape: a backslash before ASCII punctuation, which the renderer drops. Before any
# other character (`\d`) the backslash stays, so it is not removed either.
ESCAPE = re.compile(r"\\([!-/:-@\[-`{-~])")
ALLOWED_URL = "https://github.com/suhina-daw/suhina-daw/"
NOTES_LIMIT = 20000
# Discord allows 4096 characters in an embed's description; a little is kept free.
EMBED_LIMIT = 4000
EMBED_COLOR = 0x5865F2

Gh = Callable[[list[str], str | None], str]
Send = Callable[..., dict]


def problems(tag: str, notes: str) -> list[str]:
    """What keeps the notes from being published; empty when they may be."""
    found = []
    # fullmatch: `$` alone would let a trailing newline through.
    if not TAG.fullmatch(tag):
        found.append(f"the tag {tag!r} is not nightly-YYYYMMDD or nightly-YYYYMMDD-N")
    if not notes.strip().startswith(HEADING):
        found.append(f"the notes do not start with {HEADING!r}")
    if len(notes) > NOTES_LIMIT:
        found.append(f"the notes are {len(notes)} characters, more than {NOTES_LIMIT}")
    if "<" in notes:
        found.append("the notes contain <, so possibly HTML")
    if "@" in notes:
        found.append("the notes contain @, which could mention someone")
    if "![" in notes:
        found.append("the notes contain an image")
    # Markdown drops the backslash of an escape (`https\://` is `https://`), so the link checks read
    # the notes with the escapes undone, as a renderer would.
    plain = ESCAPE.sub(r"\1", notes)
    if CHARACTER_REFERENCE.search(plain):
        found.append("the notes contain a character reference such as &#58;")
    if REFERENCE_DEFINITION.search(plain):
        found.append("the notes contain ]:, as in a reference-style link definition [label]: …")
    for url in dict.fromkeys(URL.findall(plain) + LINK.findall(plain)):
        if not url.startswith(ALLOWED_URL):
            found.append(f"the notes link outside this repository: {url}")
    return found


def compose(body: str, notes: str) -> str:
    """The release body with its notes section replaced: the text before the heading, the notes,
    the range line and the markers the body had, with COMPOSED added."""
    found = RANGE.search(body)
    if not found:
        raise ValueError("the release has no nightly-range line")
    head = body.split(HEADING, 1)[0] if HEADING in body else body[: found.start()]
    markers = [COMPOSED] + [marker for marker in (POSTED, PENDING) if marker in body]
    return "\n\n".join([head.rstrip(), notes.strip(), "\n".join([found.group(0)] + markers)]) + "\n"


def without_pending(body: str) -> str:
    return body.replace(PENDING + "\n", "").replace(PENDING, "")


def mark_posted(body: str) -> str:
    body = without_pending(body)
    return body if POSTED in body else body.rstrip("\n") + "\n" + POSTED + "\n"


def macos_note(body: str) -> str:
    """Why the nightly has no macOS build, as its release page says it; empty when it has one."""
    found = MACOS_NOTE.search(body)
    return found.group(1).strip() if found else ""


def description(notes: str, first: str = "") -> str:
    """The notes as an embed's description: no top heading, each `#### ` heading a bold line, cut
    to EMBED_LIMIT by dropping Under the hood first and then whole lines from the end. `first` is a
    paragraph put above them, never cut."""
    if first:
        return f"{first}\n\n{shortened(notes, EMBED_LIMIT - len(first) - 2)}"
    return shortened(notes, EMBED_LIMIT)


def shortened(notes: str, limit: int) -> str:
    lines = []
    for line in notes.strip().splitlines():
        if line.strip() == HEADING:
            continue
        lines.append(f"**{line[5:].strip()}**" if line.startswith("#### ") else line)
    text = "\n".join(lines).strip()
    if len(text) > limit and "**Under the hood**" in text:
        text = text.split("**Under the hood**", 1)[0].rstrip()
    if len(text) <= limit:
        return text
    # Whole lines from the end, so no link is cut in half; "\n…" shows the cut.
    kept = text.splitlines()
    while kept and len("\n".join(kept).rstrip()) > limit - 2:
        kept.pop()
    if not kept:
        return text[: limit - 1] + "…"
    return "\n".join(kept).rstrip() + "\n…"


def run_gh(args: list[str], stdin: str | None = None) -> str:
    result = subprocess.run(["gh", *args], input=stdin, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise RuntimeError(f"gh {' '.join(args[:2])}: {result.stderr.strip()[:300]}")
    return result.stdout


def release(gh: Gh, repo: str, tag: str) -> dict:
    return json.loads(gh(["api", f"repos/{repo}/releases/tags/{tag}"], None))


def range_line(body: str) -> str:
    found = RANGE.search(body)
    return found.group(0) if found else ""


def set_body(gh: Gh, repo: str, release_id: int, body: str) -> None:
    gh(["api", "-X", "PATCH", f"repos/{repo}/releases/{release_id}", "--input", "-"], json.dumps({"body": body}))


def publish(tag: str, notes: str, repo: str, webhook: str, gh: Gh = run_gh, send: Send = discord_api.send) -> list[str]:
    """Publishes and posts as the module docstring says; returns what was done, one line each."""
    done = []
    dated = release(gh, repo, tag)
    original = dated.get("body") or ""
    if PENDING in original:
        raise RuntimeError(f"Check Discord for {tag} before retrying. On the dated release, replace "
                           f"{PENDING} with {POSTED} if delivered, or remove it if not delivered.")
    body = compose(original, notes)
    set_body(gh, repo, dated["id"], body)
    done.append(f"notes published on {tag}")
    # The rolling nightly is a copy: a failure there is reported and does not hold up the post.
    # Its release is read first and patched by its id, and only when its range line is the dated
    # release's, so a nightly published meanwhile by release.yml (a new release with a new id)
    # never gets these notes.
    try:
        rolling = release(gh, repo, "nightly")
        rolling_body = rolling.get("body") or ""
        if range_line(rolling_body) == range_line(body):
            set_body(gh, repo, rolling["id"], compose(rolling_body, notes))
            done.append("notes published on nightly, the same build")
    except (RuntimeError, ValueError, KeyError) as error:
        done.append(f"::warning::nightly not updated: {error}")
    if POSTED in body:
        done.append("already posted to Discord; not posted again")
    elif not webhook:
        done.append("no DISCORD_WEBHOOK; nothing posted")
    else:
        title = dated.get("name") or f"Suhina {tag}"
        embed = {
            "title": title[:256],
            "url": f"https://github.com/{repo}/releases/tag/{tag}",
            "description": description(notes, macos_note(body)),
            "color": EMBED_COLOR,
        }
        # A lost response from either service must not cause another post on rerun.
        set_body(gh, repo, dated["id"], body.rstrip() + "\n" + PENDING + "\n")
        try:
            url = urllib.parse.urlsplit(webhook)
            query = dict(urllib.parse.parse_qsl(url.query))
            query["wait"] = "true"
            receipt = send("POST", url._replace(query=urllib.parse.urlencode(query)).geturl(),
                           "the releases webhook", {"embeds": [embed], "allowed_mentions": {"parse": []}})
            if not isinstance(receipt, dict) or not receipt.get("id"):
                raise RuntimeError("No Discord receipt. Check the releases channel before retrying.")
        except discord_api.DiscordError as error:
            if 400 <= error.status < 500 and error.status != 408:
                # Read again, as below: a macOS build added meanwhile stays.
                try:
                    body = release(gh, repo, tag).get("body") or body
                except RuntimeError:
                    pass
                set_body(gh, repo, dated["id"], without_pending(body))
            raise
        # Read again: the macOS build may have been added to the release meanwhile. The post is out,
        # so a read GitHub did not answer still gets the marker, on the body as it was. The body
        # read back carries the pending marker, which mark_posted takes out.
        try:
            body = release(gh, repo, tag).get("body") or body
        except RuntimeError as error:
            done.append(f"::warning::{tag} not read again before marking it posted: {error}")
        set_body(gh, repo, dated["id"], mark_posted(body))
        done.append("posted to Discord")
    return done


def main() -> int:
    tag = os.environ.get("TAG", "")
    notes = os.environ.get("NOTES", "")
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    found = problems(tag, notes)
    if found:
        for problem in found:
            print(f"::error::{problem}")
        return 1
    try:
        for line in publish(tag, notes, repo, os.environ.get("DISCORD_WEBHOOK", "")):
            print(line)
    except OSError:
        print("::error::Network or command failure. Check the dated release and Discord before retrying.")
        return 1
    except (RuntimeError, ValueError, KeyError, discord_api.DiscordError) as error:
        print(f"::error::{error}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
