- **Audio Units** on macOS load, play and render out of process: AUv2 through its AudioToolbox
  properties and Cocoa view, AUv3 through `AUAudioUnit`'s asynchronous instantiation, render
  block, parameter tree and view controller. Both keep their state, open their editors in
  resizable windows, report parameter moves made in them, follow transport, tempo, beat, bar and
  loop, hear notes and controllers as instruments or music effects, take a sidechain key on
  their auxiliary input buses and restart when their latency changes; scans find them through
  the system registry, list the processors each is built for, show where its bundle is
  installed, and Settings › Plug-ins lists and switches the AU component folders.
