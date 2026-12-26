// A test instrument with no frequency parameter: a note opens its gate, and gain scales it.
declare role "instrument";
declare voice_gate "gate";
gate = button("gate");
gain = hslider("gain", 1, 0, 1, 0.01);
process = gate * gain * 0.5;
