// ============================================================================
//  Ember Poly - a subtractive polysynth
// ============================================================================
//
//  Two band-limited oscillators, a sine sub and noise feed a virtual-analog
//  state-variable filter whose cutoff is driven by its own envelope, the
//  keyboard and an LFO.  A separate ADSR shapes the amplitude:
//
//    osc 1 ─┐
//    osc 2 ─┼─> drive ─> state-variable filter ─> amp ADSR ─> limit ─> out
//    sub   ─┤                 ^        ^
//    noise ─┘                 │        │
//                       filter ADSR    LFO
//
//  Play it from MIDI.  Velocity opens the filter and lifts the level, and the
//  per-note pressure and timbre of an MPE controller add brightness and color.
//  The wave controls morph continuously through saw, square, triangle and
//  sine, so a sweep of the wave slider is a smooth change of color.
//
//  This is a per-voice DSP: the host gives each note its own copy and writes
//  freq, gate, velocity, pressure and timbre.  Every other control is global
//  and applies to all voices.
// ============================================================================

declare name "Ember Poly";
declare author "Clay Smith";
declare version "1.0.0";
declare license "MIT";
declare description "Two-oscillator subtractive polysynth with sub, noise, state-variable filter and per-note expression";

declare role "instrument";
declare voice_freq "freq";
declare voice_gate "gate";
declare voice_velocity "velocity";
declare voice_pressure "pressure";
declare voice_timbre "timbre";
declare voices "16";

import("stdfaust.lib");

// A parameter smoother with a 2 ms time constant.  It is short enough that a
// note starts at full brightness, and long enough to keep a moved control or
// an automation curve from stepping at block boundaries.  (The host clears a
// voice's state when a note starts, so a longer smoother would add a fade-in
// to every attack.)
paramSmooth = si.smooth(ba.tau2pole(0.002));

// ---------------------------------------------------------------------------
//  Per-note controls, written by the host's note events
// ---------------------------------------------------------------------------
freq     = hslider("freq", 440.0, 20.0, 20000.0, 0.01);
gate     = button("gate");
velocity = hslider("velocity", 1.0, 0.0, 1.0, 0.001);
pressure = hslider("pressure", 0.0, 0.0, 1.0, 0.001) : paramSmooth;
timbre   = hslider("timbre", 0.5, 0.0, 1.0, 0.001) : paramSmooth;

// ---------------------------------------------------------------------------
//  Oscillators
// ---------------------------------------------------------------------------
// Wave: 0 = saw, 1 = square, 2 = triangle, 3 = sine.  Values between two
// integers crossfade the two shapes, so the control is a continuous morph
// rather than a switch that clicks.
osc1Wave  = hslider("osc 1 wave", 0.0, 0.0, 3.0, 0.001) : paramSmooth;
osc1Level = hslider("osc 1 level", 0.35, 0.0, 1.0, 0.001) : paramSmooth;
osc2Wave  = hslider("osc 2 wave", 0.0, 0.0, 3.0, 0.001) : paramSmooth;
osc2Level = hslider("osc 2 level", 0.20, 0.0, 1.0, 0.001) : paramSmooth;
osc2Oct   = hslider("osc 2 octave", 0.0, -2.0, 2.0, 1.0);
osc2Cents = hslider("osc 2 detune", 8.0, -50.0, 50.0, 0.1) : paramSmooth;
subLevel  = hslider("sub level", 0.12, 0.0, 1.0, 0.001) : paramSmooth;
noiseLevel= hslider("noise level", 0.0, 0.0, 1.0, 0.001) : paramSmooth;

// The four shapes are all evaluated and mixed by the fractional part of the
// wave control.  At 0 the saw passes alone, at 1 the square, and so on.
waveShape(w, f) = saw*(1-a) + sq*a*(1-b) + tri*b*(1-c) + sine*c
with {
    a = min(1.0, max(0.0, w));
    b = min(1.0, max(0.0, w - 1.0));
    c = min(1.0, max(0.0, w - 2.0));
    saw  = os.sawtooth(f);
    sq   = os.square(f);
    tri  = os.triangle(f);
    sine = os.osc(f);
};

// ---------------------------------------------------------------------------
//  LFO and pitch
// ---------------------------------------------------------------------------
lfoRate  = hslider("lfo rate", 4.5, 0.05, 20.0, 0.01) : paramSmooth;
lfoPitch = hslider("lfo pitch", 0.0, 0.0, 12.0, 0.01) : paramSmooth;   // semitones
lfoCut   = hslider("lfo filter", 0.0, 0.0, 4.0, 0.01) : paramSmooth;    // octaves
lfoAmp   = hslider("lfo tremolo", 0.0, 0.0, 1.0, 0.001) : paramSmooth;

lfo = os.osc(lfoRate);
pitch = freq * pow(2.0, lfoPitch * lfo / 12.0);

// Keep both oscillators below the Nyquist limit, however the controls are
// pushed and however high the note is.
pitch1 = min(0.45 * ma.SR, pitch);
pitch2 = min(0.45 * ma.SR,
             pitch * pow(2.0, osc2Oct + osc2Cents / 1200.0));

oscMix = osc1Level * waveShape(osc1Wave, pitch1)
       + osc2Level * waveShape(osc2Wave, pitch2)
       + subLevel * os.osc(0.5 * pitch1)
       + noiseLevel * no.noise;

// ---------------------------------------------------------------------------
//  Drive
// ---------------------------------------------------------------------------
// A soft saturator before the filter.  Drive raises the input and the output
// is trimmed so the control changes the color more than the level.  The
// algebraic curve x/sqrt(1 + x^2) is bounded and needs no foreign function,
// so the DSP runs the same on every Faust backend.
softclip(x) = x / sqrt(1.0 + x * x);
drive     = hslider("drive", 0.15, 0.0, 1.0, 0.001) : paramSmooth;
driveGain = 1.0 + 9.0 * drive;
driven    = softclip(oscMix * driveGain) * (1.0 / (1.0 + 3.0 * drive));

// ---------------------------------------------------------------------------
//  Filter
// ---------------------------------------------------------------------------
cutoff      = hslider("cutoff", 1600.0, 30.0, 18000.0, 1.0) : paramSmooth;
resonance   = hslider("resonance", 1.2, 0.5, 20.0, 0.01) : paramSmooth;
filterEnvAmt= hslider("filter env", 2.0, -6.0, 6.0, 0.01) : paramSmooth; // octaves
keyTrack    = hslider("key track", 0.5, 0.0, 1.0, 0.01) : paramSmooth;
filterType  = hslider("filter type", 0.0, 0.0, 2.0, 0.001) : paramSmooth;
velToFilter = hslider("velocity to filter", 0.3, 0.0, 1.0, 0.01) : paramSmooth;

// Filter envelope.  Its own attack, decay, sustain and release mean the
// filter can open quickly and settle while the amplitude tail is still long.
fAttack  = hslider("filter attack", 0.005, 0.001, 5.0, 0.001);
fDecay   = hslider("filter decay", 0.35, 0.001, 5.0, 0.001);
fSustain = hslider("filter sustain", 0.30, 0.0, 1.0, 0.001);
fRelease = hslider("filter release", 0.30, 0.001, 10.0, 0.001);
fenv = en.adsr(fAttack, fDecay, fSustain, fRelease, gate);

// The cutoff moves in octaves: key tracking keeps a fixed relationship to
// the note, the filter envelope and LFO add movement, and velocity, pressure
// and timbre make the note respond to playing.  Pressure is 0 when a note
// starts, so it only ever opens the filter; timbre is neutral at 0.5.
keyOct    = keyTrack * ma.log2(max(1.0e-6, freq / 261.6255653005986));
envOct    = filterEnvAmt * fenv;
lfoOct    = lfoCut * lfo;
velOct    = 2.0 * velToFilter * (velocity - 0.5);
pressOct  = 2.0 * pressure;
timbreOct = 2.0 * (timbre - 0.5);
cut = min(18000.0, max(20.0,
      cutoff * pow(2.0, keyOct + envOct + lfoOct + velOct + pressOct + timbreOct)));

// A TPT state-variable filter.  The morph runs lowpass -> bandpass ->
// highpass, and the three outputs are computed from the same input and the
// same cutoff, so the control sweeps without a discontinuity.
filtered = fi.svf_morph(cut, resonance, filterType, driven);

// ---------------------------------------------------------------------------
//  Amplitude
// ---------------------------------------------------------------------------
aAttack  = hslider("amp attack", 0.005, 0.001, 5.0, 0.001);
aDecay   = hslider("amp decay", 0.40, 0.001, 5.0, 0.001);
aSustain = hslider("amp sustain", 0.70, 0.0, 1.0, 0.001);
aRelease = hslider("amp release", 0.30, 0.001, 10.0, 0.001);
aenv = en.adsr(aAttack, aDecay, aSustain, aRelease, gate);

velToAmp = hslider("velocity to amp", 0.6, 0.0, 1.0, 0.01) : paramSmooth;
ampVel = (1.0 - velToAmp) + velToAmp * velocity;

// Tremolo is unipolar: at 0 the LFO is bypassed, and higher values dip the
// level without ever boosting it above unity.
trem = 1.0 - lfoAmp * 0.5 * (1.0 - lfo);

level = hslider("output", 0.6, 0.0, 1.0, 0.001) : paramSmooth;
vca = aenv * ampVel * trem * level;

// ---------------------------------------------------------------------------
//  Output
// ---------------------------------------------------------------------------
// A safety limiter, transparent below 0.8 and bounded above it, keeps one
// hot voice inside full scale.  The host mixes the voices and owns the final
// level of a chord.
limit(x) = x / (1.0 + max(0.0, abs(x) - 0.8));

process = filtered * vca : limit <: _, _;
