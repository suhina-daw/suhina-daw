// A test instrument whose level follows its frequency, so a pitch expression is measurable.
declare role "instrument";
declare voice_freq "freq";
declare voice_gate "gate";
declare voice_pressure "pressure";
declare voice_timbre "timbre";
freq = hslider("freq", 440, 20, 20000, 0.01);
gate = button("gate");
pressure = hslider("pressure", 0.0, 0.0, 1.0, 0.01);
timbre = hslider("timbre", 0.5, 0.0, 1.0, 0.01);
process = gate * (freq / 1000.0 + pressure * 0.1 + timbre * 0.01);
