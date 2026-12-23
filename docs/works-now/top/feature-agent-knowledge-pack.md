- A preset file loads into a running plug-in with `device.loadPreset`: a VST3 preset (`.vstpreset`) saved
  from that plug-in, or a VST2 program or bank (`.fxp`, `.fxb`). An attached agent is told to look at the
  person's samples, presets and plug-ins before it picks a built-in sound.
- Plug-ins' preset files (`.fxp`, `.fxb`, `.vstpreset`) are listed under Presets in the browser; one
  dragged there or from the file manager to a track or to the empty area adds the plug-in it is for,
  starting on the preset. Where two installed plug-ins open a type, the plug-in manager says which
  one does, a VST3 by default.
- On Windows a preset only its plug-in reads (`.SerumPreset`) works the same way: dropped on a track
  it adds the plug-in, opens its window and loads the preset there.
- A folder of the browser is kept for all files, for samples or for presets, chosen when it is added
  and in its right-click menu: a folder of presets keeps a plug-in's own audio files out of the
  sample search and the sample map.
- An audio clip is cut at its note starts with `clip.splitAtTransients`, in one undo step; `clip.transients`
  lists them and `clip.warpMarkers` reads a clip's warp markers, both without changing anything.
- An approved agent can request up to four seconds of audio with `audio.listen` when sharing is
  enabled. Recent playback comes from the main output without rendering the project again.
  `audio.analyze` measures audio locally even when sharing is off.
- The read-only MCP tool `agent_knowledge` finds the built-in music guides and draft patterns.
