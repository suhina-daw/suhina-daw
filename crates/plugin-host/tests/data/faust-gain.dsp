// A mono gain for the host's Faust tests: one parameter, no imports.
process = _ : *(gain)
with {
    gain = hslider("gain", 0.5, 0.0, 1.0, 0.01);
};
