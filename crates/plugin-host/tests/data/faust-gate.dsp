// A test instrument with no frequency parameter: a note opens its gate.
declare role "instrument";
declare voice_gate "gate";
gate = button("gate");
process = gate * 0.5;
