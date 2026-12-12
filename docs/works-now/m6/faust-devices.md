- **Faust devices:** drop a `.dsp` file on a track, choose **File › Add Faust device…** (Ctrl+Shift+F),
  a track's or clip's right-click menu, or add one with `device.addFaust`; the sandboxed host compiles it with faust-rs. An effect exposes its
  interface's parameters, and one that declares `role "instrument"` plays the track's notes with
  polyphonic voices, their velocity, and per-note pitch, pressure and timbre from an MPE
  controller. Its declared name, author, version, license, copyright and description are shown in
  the source editor, and its name names the device. The release ships the licensed subset of the Faust
  libraries, so `import("stdfaust.lib")`, `all.lib` and `sf.lib` work without a Faust install; its
  menu opens the `.dsp` in a highlighted source editor that reloads it, and **Collect and save**
  copies the source (not files it imports locally) into the project's folder.
