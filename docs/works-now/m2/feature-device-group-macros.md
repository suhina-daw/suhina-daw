- A device group's eight macros move the parameters mapped to them: right-click a parameter of a
  device inside a group and pick **Map to macro ▸ Macro 1 … 8**, and the group's panel shows its
  row of macro knobs; turning one sets each mapped parameter over its range, heard at once and
  saved with the project. A mapped parameter is marked and follows only its macro; a nested
  group's macro can be mapped by the outer group's, and plug-in parameters can be mapped while the
  plug-in runs. Loading a sample or changing a pad's note refuses with the macro named when it
  would overwrite a mapped parameter (`docs/spec/device-groups.md` › Macros). Commands: `macro.map`,
  `macro.unmap`, `macro.rename`, `macro.list`, and `device.setParam` on `macro.1` … `macro.8`.
