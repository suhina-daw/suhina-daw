- **A mono build is told from its stereo twin:** a VST2 effect's scan notes whether it is mono or
  stereo from its inputs, and the plug-in manager and the browser show `(mono)` after the name of
  a plug-in whose features say only mono (a vendor's mono library that reports the stereo one's
  name, a VST3's `Mono` sub-category, CLAP's `mono`); the next scan reads older catalogs' VST2
  files again to learn it (#1816).
