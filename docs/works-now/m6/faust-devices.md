- **Faust devices:** drop a `.dsp` file on a track, choose **File › Add Faust effect…**, or add one
  with `device.addFaust`; the sandboxed host compiles it with faust-rs. An effect exposes its
  interface's parameters, and one that declares `role "instrument"` plays the track's notes with
  polyphonic voices and their velocity. `import(...)` finds the Faust libraries where Faust is
  installed or at `FAUST_LIB`; its menu opens the `.dsp` in a highlighted source editor that reloads
  it, and **Collect and save** copies the source into the project's folder.
