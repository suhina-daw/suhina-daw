// Two groups with a control of the same label, and a control outside any group: the panel tells
// the two Gains apart by their groups.
osc1 = hgroup("Osc 1", hslider("Gain", 0.5, 0.0, 1.0, 0.01));
osc2 = hgroup("Osc 2", hslider("Gain", 0.5, 0.0, 1.0, 0.01));
mix = hslider("Mix", 0.5, 0.0, 1.0, 0.01);
process = osc1 + mix, osc2;
