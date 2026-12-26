# Faust library licence declarations

Every function that declares its own licence in `third_party/faust-libraries`, by file. A
function not listed here, and a file with no declaration, is under the file's header:
LGPL-2.1-or-later with the Faust output exception (`LICENSE`, `LICENSE-LGPL-2.1.txt`). The
function's own `declare <name> author` line in its file names its author; the set's publisher is
GRAME, Centre National de Creation Musicale, and the Faust contributors. The texts are in
`licenses/`; a licence name below names the file that carries it.

| Licence | Text |
|---|---|
| `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | `LICENSE`, `LICENSE-LGPL-2.1.txt` |
| `LicenseRef-STK-4.3` | `licenses/stk-4.3.0.md` |
| `AGPL-3.0-only` | `licenses/AGPL-3.0-only.txt` |
| `GPL-3.0-only` | `licenses/GPL-3.0-only.txt` |
| `GPL-2.0-or-later` | `licenses/GPL-2.0-or-later.txt` |
| `LGPL-2.1-only` | `licenses/LGPL-2.1-only.txt` |
| `LGPL-3.0-only` | `licenses/LGPL-3.0-only.txt` |
| `MIT` | `licenses/MIT.txt` |
| `BSD-3-Clause` | `licenses/BSD-3-Clause.txt` |
| `ISC` | `licenses/ISC.txt` |
| `Apache License, Version 2.0` | `licenses/apache-2.0.txt` |

`synths.lib`'s `logicEFM1` is not in the shipped set: its wavetables were read out of a
proprietary product's renders, so the function was trimmed (`VENDORED.md`).

| File | Licence | Functions |
|---|---|---|
| `analyzers.lib` | `LicenseRef-STK-4.3` | `abs_envelope_rect`, `abs_envelope_tau`, `abs_envelope_t60`, `abs_envelope_t19`, `ms_envelope_rect`, `ms_envelope_tau`, `ms_envelope_t60`, `ms_envelope_t19`, `rms_envelope_rect`, `rms_envelope_tau`, `rms_envelope_t60`, `rms_envelope_t19`, `zcr`, `rtorv_chrono`, `rtocv_chrono`, `rfft_analyzer_c_chrono` |
| `analyzers.lib` | `MIT` | `pitchTracker`, `spectralCentroid`, `mth_octave_analyzer_tpt_df`, `mth_octave_analyzer6e_tpt_df`, `analyzer_tpt_df`, `spectral_centroid`, `spectral_spread`, `spectral_flux`, `loudness_momentary`, `loudness_shortterm`, `loudness_integrated`, `loudness_range`, `true_peak` |
| `basics.lib` | `LicenseRef-STK-4.3` | `tabulate_chebychev`, `ifNc`, `ifNcNo`, `peakholder` |
| `basics.lib` | `AGPL-3.0-only` | `processArray`, `tabulateNd` |
| `basics.lib` | `MIT` | `selectbus`, `selectxbus` |
| `compressors.lib` | `LicenseRef-STK-4.3` | `compressor_lad_mono`, `compressor_mono`, `compressor_stereo`, `compression_gain_mono`, `limiter_1176_R4_mono`, `limiter_1176_R4_stereo` |
| `compressors.lib` | `GPL-3.0-only` | `ratio2strength`, `strength2ratio`, `peak_compression_gain_mono_db`, `peak_compression_gain_N_chan_db`, `FFcompressor_N_chan`, `FBcompressor_N_chan`, `FBFFcompressor_N_chan`, `RMS_compression_gain_mono_db`, `RMS_compression_gain_N_chan_db`, `RMS_FBFFcompressor_N_chan`, `RMS_FBcompressor_peak_limiter_N_chan`, `peak_compression_gain_mono`, `peak_compression_gain_N_chan`, `RMS_compression_gain_mono`, `RMS_compression_gain_N_chan`, `peak_expansion_gain_N_chan_db`, `peak_expansion_gain_mono_db`, `expander_N_chan`, `expanderSC_N_chan`, `limiter_lad_N`, `limiter_lad_mono`, `limiter_lad_stereo`, `limiter_lad_quad`, `limiter_lad_bw` |
| `compressors.lib` | `MIT` | `xfer_ott` |
| `debug.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | `probe_view`, `probe_xy` |
| `demos.lib` | `LicenseRef-STK-4.3` | `tapeStop_demo`, `reverbTank_demo`, `dattorro_rev_demo` |
| `demos.lib` | `GPL-3.0-only` | `vital_rev_demo` |
| `demos.lib` | `GPL-2.0-or-later` | `jprev_demo`, `greyhole_demo` |
| `demos.lib` | `MIT` | `xfer_ott_demo`, `colored_noise`, `pink_trombone_demo` |
| `dx7/dx7.lib` | `Apache License, Version 2.0` | `fdbkscalef`, `fdbkscalef2`, `algorithms`, `algorithm` |
| `dx7/env.lib` | `Apache License, Version 2.0` | `env` |
| `dx7/lfo.lib` | `Apache License, Version 2.0` | `lfo` |
| `dx7/operator.lib` | `Apache License, Version 2.0` | `operator` |
| `dx7/pitchenv.lib` | `Apache License, Version 2.0` | `pitchenv` |
| `envelopes.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | the whole file |
| `fastmath.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | `fexp2`, `fexp2_faster`, `fexp`, `fexp_faster`, `fexpm1`, `fexp10`, `fdb2linear`, `fdb2linear_faster`, `flog2`, `flog2_faster`, `flog2_sqrt`, `flog`, `flog1p`, `flog10`, `flinear2db`, `flinear2db_faster`, `flinear2db_sqrt`, `fpow`, `fsin2pi`, `fsin2pi_faster`, `fcos2pi`, `fsin`, `fsin_faster`, `fcos`, `ftanpi`, `ftan`, `ftanh`, `ftanh_faster`, `<file>` |
| `filters.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | `TF2` |
| `filters.lib` | `LicenseRef-STK-4.3` | `zero`, `pole`, `integrator`, `dcblockerat`, `dcblocker`, `ff_comb`, `ff_fcomb`, `ffcombfilter`, `fb_comb`, `fb_fcomb`, `rev1`, `fbcombfilter`, `ffbcombfilter`, `allpass_comb`, `allpass_fcomb`, `rev2`, `allpass_fcomb5`, `allpass_fcomb1a`, `iir`, `fir`, `convN`, `conv`, `tf1`, `tf2`, `tf3`, `notchw`, `tf21`, `tf22`, `tf22t`, `tf21t`, `av2sv`, `bvav2nuv`, `iir_lat2`, `allpassnt`, `iir_kl`, `allpassnklt`, `iir_lat1`, `allpassn1mt`, `iir_nl`, `allpassnnlt`, `tf2np`, `wgr`, `nlf2`, `apnl`, `scatN`, `scat`, `allpassn`, `allpassnn`, `allpassnkl`, `allpassn1m`, `tf2s`, `tf2snp`, `tf1snp`, `tf3slf`, `tf1s`, `tf2s_df`, `tf1s_df`, `tf2sb`, `tf1sb`, `resonlp`, `resonhp`, `resonbp`, `lowpass`, `highpass`, `lowpass0_highpass1`, `highpass_plus_lowpass`, `highpass_minus_lowpass`, `highpass_plus_lowpass_even`, `highpass_minus_lowpass_even`, `highpass_plus_lowpass_odd`, `highpass_minus_lowpass_odd`, `lowpass3e`, `lowpass6e`, `highpass3e`, `highpass6e`, `bandpass`, `bandstop`, `bandpass0_bandstop1`, `bandpass6e`, `bandpass12e`, `pospass`, `pospass6e`, `hilbert`, `lowshelf`, `low_shelf`, `low_shelf1`, `low_shelf1_l`, `lowshelf_other_freq`, `highshelf`, `high_shelf`, `high_shelf1`, `high_shelf1_l`, `highshelf_other_freq`, `peak_eq`, `peak_eq_cq`, `peak_eq_rm`, `spectral_tilt`, `levelfilter`, `levelfilterN`, `mth_octave_filterbank`, `mth_octave_filterbank_alt`, `mth_octave_filterbank3`, `mth_octave_filterbank5`, `mth_octave_filterbank_default`, `filterbank`, `filterbanki`, `svf`, `svf_morph`, `svf_notch_morph`, `lowpassLR4`, `highpassLR4`, `crossover2LR4`, `crossover3LR4`, `crossover4LR4`, `crossover8LR4`, `avg_rect`, `avg_tau`, `avg_t60`, `avg_t19`, `pospass0` |
| `filters.lib` | `MIT` | `lptN`, `lptau`, `lpt60`, `lpt19`, `tf2_tpt`, `allpass1_noclip`, `allpass2_noclip`, `_tanhalf`, `tpt_df_fmin`, `_tpt_df`, `lowpass_tpt_df`, `highpass_tpt_df`, `highpass_plus_lowpass_tpt_df`, `highpass_minus_lowpass_tpt_df`, `lowpass6e_tpt_df`, `highpass6e_tpt_df`, `mth_octave_filterbank_tpt_df`, `mth_octave_filterbank_alt_tpt_df`, `filterbank_tpt_df`, `filterbanki_tpt_df`, `SVFTPT`, `dynamicSmoothing`, `oneEuro`, `kalman`, `lms`, `nlms`, `adaptFIR` |
| `filters.lib` | `ISC` | `itu_r_bs_1770_4_kfilter` |
| `hysteresis.lib` | `LGPL-2.1-only` | `ja_hysteresis`, `ja_processor`, `ja_processor_stereo`, `ja_processor_ui`, `ja_processor_stereo_ui` |
| `interpolators.lib` | `LGPL-3.0-only` | `frdtable`, `frwtable` |
| `interpolators.lib` | `MIT` | `make_idv`, `int_part`, `frac_part`, `raise`, `raise_modulo`, `decrease`, `decrease_modulo`, `lagrangeCoeffs`, `lagrangeInterpolation` |
| `maths.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | the whole file |
| `maxmsp.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | the whole file |
| `misceffects.lib` | `LicenseRef-STK-4.3` | `cubicnl`, `cubicnl_nodc`, `gate_mono`, `gate_gain_mono`, `gate_stereo`, `speakerbp`, `piano_dispersion_filter`, `stereo_width`, `mesh_square`, `reverseEchoN`, `reverseDelayRamped`, `uniformPanToStereo`, `tapeStop` |
| `misceffects.lib` | `MIT` | `ms_enc`, `ms_dec`, `dither`, `dither_shaped`, `xferDimensionExpander`, `transpose_windowed`, `granular`, `softclipQuadratic` |
| `noises.lib` | `LicenseRef-STK-4.3` | `colored_noise` |
| `noises.lib` | `MIT` | `simplex2`, `simplex1`, `simplex1_lf`, `sample_pmf`, `markov_step`, `markov_chain` |
| `oscillators.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | `tphase`, `tosc` |
| `oscillators.lib` | `LicenseRef-STK-4.3` | `sawN`, `sawNp`, `saw2ptr`, `saw2dpw`, `saw2f2`, `saw2f4` |
| `reducemaps.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | the whole file |
| `reverbs.lib` | `LicenseRef-STK-4.3` | `dattorro_rev_default` |
| `reverbs.lib` | `GPL-3.0-only` | `vital_rev`, `kb_rom_rev1` |
| `reverbs.lib` | `MIT` | `jpverb`, `greyhole`, `valhallaSupermassive` |
| `routes.lib` | `MIT` | `bubbleSort`, `bitonicSort`, `bitonicSortIdx` |
| `signals.lib` | `MIT` | `vecOp`, `bpar`, `bsum`, `bprod`, `cumsum`, `normalizeL1`, `normalizeL2`, `softmax` |
| `spats.lib` | `MIT` | `spcap`, `spcap_ui`, `binauralModel`, `binauralFir` |
| `vaeffects.lib` | `LicenseRef-STK-4.3` | `moog_vcf`, `moog_vcf_2b`, `moog_vcf_2bn`, `moogLadder`, `moogHalfLadder`, `diodeLadder`, `korg35LPF`, `korg35HPF`, `oberheim`, `oberheimBSF`, `oberheimBPF`, `oberheimHPF`, `oberheimLPF`, `sallenKeyOnePole`, `sallenKeyOnePoleLPF`, `sallenKeyOnePoleHPF`, `sallenKey2ndOrder`, `sallenKey2ndOrderLPF`, `sallenKey2ndOrderBPF`, `sallenKey2ndOrderHPF` |
| `vaeffects.lib` | `MIT` | `lowpassLadder4`, `biquad`, `lowpass2Matched`, `highpass2Matched`, `bandpass2Matched`, `peaking2Matched`, `lowshelf2Matched`, `highshelf2Matched`, `mxrPhase90`, `fulltoneOCD` |
| `vaeffects.lib` | `BSD-3-Clause` | `klonCentaur` |
| `wdmodels.lib` | `LicenseRef-STK-4.3` | `resistor`, `resistor_Vout`, `resistor_Iout`, `u_voltage`, `u_current`, `resVoltage`, `resVoltage_Vout`, `u_resVoltage`, `resCurrent`, `u_resCurrent`, `u_switch`, `capacitor`, `capacitor_Vout`, `capacitor_Iout`, `inductor`, `inductor_Vout`, `inductor_Iout`, `u_idealDiode`, `u_chua`, `lambert`, `u_diodePair`, `u_diodeSingle`, `u_diodeAntiparallel`, `omega`, `u_diodeAntiparallel_omega`, `u_parallel2Port`, `parallel2Port`, `u_series2Port`, `series2Port`, `parallelCurrent`, `seriesVoltage`, `u_transformer`, `transformer`, `u_transformerActive`, `transformerActive`, `parallel`, `series`, `u_sixportPassive`, `genericNode`, `genericNode_Vout`, `genericNode_Iout`, `u_genericNode`, `builddown`, `buildup`, `getres`, `parres`, `buildout`, `buildtree` |
| `webaudio.lib` | `LicenseRef-LGPL-2.1-or-later-with-Faust-exception` | the whole file |
