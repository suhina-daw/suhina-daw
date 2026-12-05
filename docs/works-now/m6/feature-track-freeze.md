- **Freeze a track:** **Freeze** in a track's right-click menu renders its clips and devices into a
  file once and plays that file, so its plug-ins are unloaded and cost no CPU. Fader, pan, mute,
  solo and sends stay live; its clips and devices are locked until **Unfreeze**, which brings the
  plug-ins back with their states. The project records only that the track is frozen: the files
  are kept in the settings folder, within a limit (Settings › Projects and backups › Space for
  frozen tracks), and rendered again when one is missing. Exports play them too (`track.freeze`,
  `track.unfreeze`; `docs/spec/track-freeze.md`).
