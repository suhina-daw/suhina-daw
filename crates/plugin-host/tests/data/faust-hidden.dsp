// A test effect whose second control is marked hidden, as the flute's bend and sustain are.
gain = hslider("gain", 0.5, 0.0, 1.0, 0.01);
bend = hslider("bend [hidden:1]", 0.0, -1.0, 1.0, 0.01);
process = _ * (gain + bend * 1e-6);
