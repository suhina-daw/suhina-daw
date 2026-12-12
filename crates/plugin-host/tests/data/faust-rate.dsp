// A one-voice test instrument whose level names the sample rate: a Dsp still at 48 kHz reads
// 1.0 at 96 kHz where an initialized one reads 2.0.
declare role "instrument";
declare voice_gate "gate";
declare voices "1";
import("maths.lib");
gate = button("gate");
process = gate * (ma.SR / 48000.0);
