---
description: Separate immutable export jobs, shared offline rendering and output publication
read_when: render matrix, export jobs, render queue, offline rendering
type: decision
status: proposed
built: yes
last_verified: 2026-12-29
covers:
  - crates/session/src/export.rs
  - crates/engine/src/lib.rs
---

# 0046: Export jobs

- **Date:** 2026-12-29
- **Issue:** [#205](https://github.com/suhina-daw/suhina-daw/issues/205)

## Context

A job can outlive an unsaved project. Repeating the entire arrangement for each selected
interval repeats work, and changing the live mix to obtain stems would interrupt playback.

## Decision

1. **Capture once.** The session owns job preparation and takes the project and plug-in
   state before offline work. Durable jobs have a separate lifetime from project backups.
2. **Share only compatible processing.** At a given sample rate and routing, advance one
   offline renderer across all selected intervals. Keep the history leading into each range.
   Split at frame boundaries, with latency compensated. Independent signal paths that change
   a processor's input require independent state. Reuse the engine's thread pool.
3. **Separate encoding from processing.** Keep full precision until a file's final conversion.
   Bound working memory, stage files and check authority at publication. Keep the same
   deterministic summation order for every worker count.

## Consequences

The audio callback and the project format stay unchanged. A queue needs its own recovery,
private file cleanup and dependency checks. See [the matrix specification](../spec/export-matrix.md).

## Alternatives

One complete pass per file repeats work up to every range start. Seeking directly to the
start discards the state of earlier notes and processors. Saving to the user's project
file would modify the very session that the export must leave untouched.

## Sources

Own design based on the [single-file export](../spec/export.md) and
[plug-in hosting](0006-plug-in-hosting.md).
