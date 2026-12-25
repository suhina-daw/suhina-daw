---
name: house
description: How house works in practice - tempo, the drum grid, the bass against the kick, chord rhythms, hooks, registers and the club form
when: house, deep house, piano house, four on the floor, club track around 120 to 128 BPM
kind: guide
origin: shipped
inherits: pop-form
patterns: house.jsonl
---

# House

Read `pop-form` first. House keeps all of it and changes this:

## What makes it house

- **The kick is on every beat**, and almost never leaves except in a breakdown or for the last
  bar before a drop.
- **The answer to the kick is on the off-beat**: an open hat, and often the bass, on the "and"
  of every beat. Kick and off-beat together are the engine; everything else decorates it.
- **A clap or snare on beats 2 and 4.**
- **Groove over melody.** One or two bars loop for minutes. Interest comes from layers coming
  and going, filters and small variations, not from new material.

## Frame

- Tempo 120 to 128; 124 when nothing else is said.
- 4/4. Swing 0 to 30 on the sixteenths; a little swing on hats and percussion makes it move.
- Minor keys are most common. Deep house leans on seventh and ninth chords; piano house on
  bright major triads.

## Drums

Start from `house.drums.basic`. Rules:

- Kick velocity stays almost constant. Hats and percussion carry the dynamics.
- Closed hats on sixteenths are quiet, with the off-beat one louder. Never all at one velocity.
- Add one percussion layer (shaker, rim, conga) with its own two-bar rhythm so the loop is not
  one bar long.
- A fill is short: the last beat, or the last two beats, of bar 8 or 16.
- Before a drop, take the kick out for the last bar, or the last two beats.

## Bass

- The bass avoids the kick. Either it plays on the off-beats (`house.bass.offbeat`), or it plays
  short notes that stop before the next kick.
- Roots, octaves and fifths. One passing note at the end of the bar is enough movement.
- Keys 33 to 48. One note at a time.

## Chords

- Rhythm matters more than the chords. A stab on the off-beats or a syncopated pattern
  (`house.chords.syncopated`) is the genre's signature; held pads are the calmer choice.
- Short notes for stabs (a sixteenth to an eighth), with the same voicing moved as little as
  possible between chords.
- Keys 55 to 76. Three or four notes; leave the root to the bass.

## Hook

- One or two bars, few notes, strong rhythm, usually syncopated against the kick.
- Minor pentatonic is the safe choice. Keys 67 to 88.
- It may be a chord stab rhythm or a bass riff instead of a lead melody. One hook per track.

## Form

Use `house.form.sketch` (32 bars) when asked for an idea or a loop, and `house.form.club` for a
full track. In both, the breakdown has no kick and the drop brings every layer back on bar 1.

## Check before you finish

- Is there a kick on every beat of every groove and drop bar?
- Does any bass note start on the same step as a kick and last longer than a sixteenth? Shorten
  or move it.
- Are the hats at more than two different velocities?
- Do bass, chords and hook sit in three different registers?
- Does bar 8 differ from bar 4, and bar 16 from bar 8?
