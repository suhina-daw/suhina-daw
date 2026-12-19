- **The project's default scale in the control bar** ([#1867](https://github.com/suhina-daw/suhina-daw/issues/1867)):
  the **Scale** field after the time signature shows the active project's default scale ("C major",
  "F# blues" or *No scale*). A click opens **Root** and **Mode** submenus and **No scale**; each
  pick runs `project.setDefaultScale`, one undo step, and each project tab keeps its own. New MIDI
  clips take it and control surfaces sync to it; a clip's own Scale and Settings' **Default scale**
  are apart from it.
