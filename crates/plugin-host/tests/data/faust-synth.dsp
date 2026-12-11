// A test instrument: the gate is the sound; the frequency is declared so the host has a note
// parameter to set, and four voices bound the polyphony.
declare role "instrument";
declare voice_freq "freq";
declare voice_gate "gate";
declare voices "4";
freq = hslider("freq", 440, 20, 20000, 0.01);
gate = button("gate");
// The frequency is inaudible here, but its use keeps the parameter from being optimized away.
process = gate * 0.5 + freq * 1e-9;
