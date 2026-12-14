// A soundfile call: the host refuses it rather than let a missing loader crash its first block.
process = soundfile("sound[url:{'missing.wav'}]", 1);
