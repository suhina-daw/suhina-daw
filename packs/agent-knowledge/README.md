# Agent knowledge — a prototype pack

Guides and pattern records an agent reads before it writes music in Suhina. **A prototype:**
nothing in Suhina reads this folder yet, the executable does not carry it, and its format is
not decided. It exists so the content can be tried with the MCP server as it is today, by
handing an agent these files.

## What is here

| File | What |
|---|---|
| `guides/core.md` | The working loop, the units, how to read a pattern record |
| `guides/pop-form.md` | The form popular genres share; every genre guide builds on it |
| `guides/house.md` | What house changes: drums, bass against the kick, chord rhythms, form |
| `patterns/pop-form.jsonl` | 15 records: forms, progressions, hook shapes, phrase-end variations |
| `patterns/house.jsonl` | 22 records: drum grids, fills, bass and chord rhythms, progressions, forms |
| `LICENSE-CC0.txt` | The CC0 text the content is dedicated under |

A guide's front matter is its index entry: `name`, `description`, `when` (the words and
situations it is for), `kind`, `origin`, and, where they apply, `inherits` (the guide it builds
on) and `patterns` (its records).

## The pattern records

One JSON object per line. Every record has `id`, `kind`, `genre`, `source`, `license` and
`status`.

| `kind` | Fields |
|---|---|
| `profile` | tempo, swing, modes, registers as key numbers; `inherits` another profile |
| `drums` | `bars`, `lanes`: a role name to a step string, or to one string per bar |
| `bass` | `rhythm` (a step string), `degrees` (one per hit, of the chord: `1`, `5`, `8`), `length_steps` |
| `chord_rhythm` | `rhythm`, `length_steps` |
| `progression` | `mode`, `degrees`, `bars_per_chord`, `feel` |
| `hook_shape` | `rhythm` per bar, `contour` per bar, `rule` |
| `form` | `bars`, `sections` with `bars`, a `level` from 1 to 5 and `layers` |
| `variation`, `mapping` | lists the guide refers to |

A step string is 16 characters, one bar of 4/4 in sixteenths: `X` an accent, `x` a hit, `o` a
ghost hit, `.` a rest. Drum lanes name roles (`kick`, `clap`, `open_hat`), not keys, so a record
does not depend on one instrument's layout.

## Where the knowledge comes from

Suhina's own, written for Suhina: the guides and every record (`"source": "own"`) are general
musical practice put in our own words and our own patterns. No record is taken from a dataset,
a sample pack, a MIDI file or a product's content, and no melody or riff of an existing song is
here. All of it is **CC0-1.0**.

The list of what a genre guide should cover (instrumentation, tempo, structure, production
habits) was checked against the genre descriptions of
[bitwize-music](https://github.com/bitwize-music-studio/claude-ai-music-skills) (CC0-1.0); no
text was copied from it.

## Not done, not verified

- No pattern has been listened to. `"status": "draft"` on every record says so.
- The mapping from a drum lane's role to a key on a track's instrument is left to the agent.
- Only one genre. The base form is written to be shared by the next ones.
- No command reads the records (`guide.list`, `guide.get`, a pattern search): an agent is
  given the files.
