# What works now, one file per pull request

A pull request that changes what works for users adds its bullet for
[`ROADMAP.md`](../../ROADMAP.md) › *What works now* here, as a file of its own, instead of editing
`ROADMAP.md`:

```text
docs/works-now/<section>/<name>.md
```

- `<section>` is `top` for the list right under *What works now*, or the milestone whose list it
  joins: `m0` to `m8`, as in `### M4 Clip launching`.
- `<name>` is unique: the branch's name will do (`feature-piano-roll-workflow.md`).
- The file holds one or more bullets in the ROADMAP's style: a line starting `- `, continued on
  lines indented by two spaces, no blank lines and no headings.
- A link is written as it will read in `ROADMAP.md`, from the repository root:
  `[spec](docs/spec/drum-kit.md)`, not `../../spec/drum-kit.md`. `python scripts/docs.py check`
  follows the file's links from there. Nothing links to one of these files or to a section folder:
  both are deleted by the fold.

After the merge, [`docs-generated.yml`](../../.github/workflows/docs-generated.yml) adds each file
to the end of its section on `next` and deletes it (`python scripts/works_now.py fold`). CI checks
the files with `python scripts/works_now.py check`. A change to a bullet already in `ROADMAP.md`
(rewording it, or removing a limit it names) is still made in `ROADMAP.md`.

If a local `fold` stops after it wrote `ROADMAP.md` but before it deleted the files, delete the files that are already folded by hand, and do not run `fold` again: it would add their bullets a second time. (CI is not affected: it folds on a fresh checkout and pushes only when the run completes.)

These files are not documents: they carry no front matter and are not in the index. Of
`scripts/docs.py`'s checks, only the link check reads them.
