// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Lion's parameters: the input and routing, three stages, feedback, global output, sidechain,
//! modulation sources and the 36 by 4 modulation matrix. The parameter table is built from
//! constant [`ParamSpec`]s so the order stays explicit and the indices are stable.

use suhina_device_api::{DeviceInfo, ParamInfo, ParamSpec, Role, Scale, Unit, params};

/// How many modulation matrix targets and sources there are.
pub const MATRIX_TARGETS: usize = 36;
pub const MATRIX_SOURCES: usize = 4;

const fn blank() -> ParamSpec {
    ParamSpec::toggle("", "", false)
}

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const DRIVE: usize = 0;
    pub const TONEAMOUNT: usize = 1;
    pub const TONEFREQUENCY: usize = 2;
    pub const COLOR: usize = 3;
    pub const BLEND: usize = 4;
    pub const LOWCROSSOVER: usize = 5;
    pub const HIGHCROSSOVER: usize = 6;
    pub const ROUTING: usize = 7;
    pub const STAGE1ON: usize = 8;
    pub const STAGE1SHAPERON: usize = 9;
    pub const STAGE1SHAPERTYPE: usize = 10;
    pub const STAGE1SHAPERAMOUNT: usize = 11;
    pub const STAGE1SHAPERBIAS: usize = 12;
    pub const STAGE1SHAPERLEVEL: usize = 13;
    pub const STAGE1FILTERON: usize = 14;
    pub const STAGE1FILTERTYPE: usize = 15;
    pub const STAGE1FILTERFREQUENCY: usize = 16;
    pub const STAGE1FILTERRESONANCE: usize = 17;
    pub const STAGE1FILTERMORPH: usize = 18;
    pub const STAGE1FILTERPEAK: usize = 19;
    pub const STAGE1FILTERPRE: usize = 20;
    pub const STAGE2ON: usize = 21;
    pub const STAGE2SHAPERON: usize = 22;
    pub const STAGE2SHAPERTYPE: usize = 23;
    pub const STAGE2SHAPERAMOUNT: usize = 24;
    pub const STAGE2SHAPERBIAS: usize = 25;
    pub const STAGE2SHAPERLEVEL: usize = 26;
    pub const STAGE2FILTERON: usize = 27;
    pub const STAGE2FILTERTYPE: usize = 28;
    pub const STAGE2FILTERFREQUENCY: usize = 29;
    pub const STAGE2FILTERRESONANCE: usize = 30;
    pub const STAGE2FILTERMORPH: usize = 31;
    pub const STAGE2FILTERPEAK: usize = 32;
    pub const STAGE2FILTERPRE: usize = 33;
    pub const STAGE3ON: usize = 34;
    pub const STAGE3SHAPERON: usize = 35;
    pub const STAGE3SHAPERTYPE: usize = 36;
    pub const STAGE3SHAPERAMOUNT: usize = 37;
    pub const STAGE3SHAPERBIAS: usize = 38;
    pub const STAGE3SHAPERLEVEL: usize = 39;
    pub const STAGE3FILTERON: usize = 40;
    pub const STAGE3FILTERTYPE: usize = 41;
    pub const STAGE3FILTERFREQUENCY: usize = 42;
    pub const STAGE3FILTERRESONANCE: usize = 43;
    pub const STAGE3FILTERMORPH: usize = 44;
    pub const STAGE3FILTERPEAK: usize = 45;
    pub const STAGE3FILTERPRE: usize = 46;
    pub const FEEDBACKAMOUNT: usize = 47;
    pub const FEEDBACKTIMEMODE: usize = 48;
    pub const FEEDBACKTIME: usize = 49;
    pub const FEEDBACKSYNCED: usize = 50;
    pub const FEEDBACKNOTE: usize = 51;
    pub const FEEDBACKFREQUENCY: usize = 52;
    pub const FEEDBACKWIDTH: usize = 53;
    pub const FEEDBACKINVERT: usize = 54;
    pub const FEEDBACKGATE: usize = 55;
    pub const COMPAMOUNT: usize = 56;
    pub const COMPHIGHPASS: usize = 57;
    pub const OUTPUT: usize = 58;
    pub const MIX: usize = 59;
    pub const HIQUALITY: usize = 60;
    pub const GLOBALMODAMOUNT: usize = 61;
    pub const SIDECHAINON: usize = 62;
    pub const SIDECHAINGAIN: usize = 63;
    pub const SIDECHAINMIX: usize = 64;
    pub const LFO1RATEMODE: usize = 65;
    pub const LFO1RATE: usize = 66;
    pub const LFO1SYNCED: usize = 67;
    pub const LFO1SIXTEENTH: usize = 68;
    pub const LFO1WAVE: usize = 69;
    pub const LFO1MORPH: usize = 70;
    pub const LFO1SMOOTH: usize = 71;
    pub const LFO2RATEMODE: usize = 72;
    pub const LFO2RATE: usize = 73;
    pub const LFO2SYNCED: usize = 74;
    pub const LFO2SIXTEENTH: usize = 75;
    pub const LFO2WAVE: usize = 76;
    pub const LFO2MORPH: usize = 77;
    pub const LFO2SMOOTH: usize = 78;
    pub const ENVATTACK: usize = 79;
    pub const ENVRELEASE: usize = 80;
    pub const ENVHOLD: usize = 81;
    pub const ENVTHRESHOLD: usize = 82;
    pub const ENVGAIN: usize = 83;
    pub const ENVFREQUENCY: usize = 84;
    pub const ENVWIDTH: usize = 85;
    pub const NOISERATEMODE: usize = 86;
    pub const NOISERATE: usize = 87;
    pub const NOISESYNCED: usize = 88;
    pub const NOISESIXTEENTH: usize = 89;
    pub const NOISETYPE: usize = 90;
    pub const NOISESMOOTH: usize = 91;
    pub const MODINPUTLFO1: usize = 92;
    pub const MODINPUTLFO2: usize = 93;
    pub const MODINPUTENV: usize = 94;
    pub const MODINPUTNOISE: usize = 95;
    pub const MODTONEAMOUNTLFO1: usize = 96;
    pub const MODTONEAMOUNTLFO2: usize = 97;
    pub const MODTONEAMOUNTENV: usize = 98;
    pub const MODTONEAMOUNTNOISE: usize = 99;
    pub const MODTONEFREQUENCYLFO1: usize = 100;
    pub const MODTONEFREQUENCYLFO2: usize = 101;
    pub const MODTONEFREQUENCYENV: usize = 102;
    pub const MODTONEFREQUENCYNOISE: usize = 103;
    pub const MODBLENDLFO1: usize = 104;
    pub const MODBLENDLFO2: usize = 105;
    pub const MODBLENDENV: usize = 106;
    pub const MODBLENDNOISE: usize = 107;
    pub const MODDRYWETLFO1: usize = 108;
    pub const MODDRYWETLFO2: usize = 109;
    pub const MODDRYWETENV: usize = 110;
    pub const MODDRYWETNOISE: usize = 111;
    pub const MODSTAGE1AMOUNTLFO1: usize = 112;
    pub const MODSTAGE1AMOUNTLFO2: usize = 113;
    pub const MODSTAGE1AMOUNTENV: usize = 114;
    pub const MODSTAGE1AMOUNTNOISE: usize = 115;
    pub const MODSTAGE1BIASLFO1: usize = 116;
    pub const MODSTAGE1BIASLFO2: usize = 117;
    pub const MODSTAGE1BIASENV: usize = 118;
    pub const MODSTAGE1BIASNOISE: usize = 119;
    pub const MODSTAGE1TRIMLFO1: usize = 120;
    pub const MODSTAGE1TRIMLFO2: usize = 121;
    pub const MODSTAGE1TRIMENV: usize = 122;
    pub const MODSTAGE1TRIMNOISE: usize = 123;
    pub const MODSTAGE1FREQUENCYLFO1: usize = 124;
    pub const MODSTAGE1FREQUENCYLFO2: usize = 125;
    pub const MODSTAGE1FREQUENCYENV: usize = 126;
    pub const MODSTAGE1FREQUENCYNOISE: usize = 127;
    pub const MODSTAGE1RESONANCELFO1: usize = 128;
    pub const MODSTAGE1RESONANCELFO2: usize = 129;
    pub const MODSTAGE1RESONANCEENV: usize = 130;
    pub const MODSTAGE1RESONANCENOISE: usize = 131;
    pub const MODSTAGE1MORPHLFO1: usize = 132;
    pub const MODSTAGE1MORPHLFO2: usize = 133;
    pub const MODSTAGE1MORPHENV: usize = 134;
    pub const MODSTAGE1MORPHNOISE: usize = 135;
    pub const MODSTAGE1PEAKGAINLFO1: usize = 136;
    pub const MODSTAGE1PEAKGAINLFO2: usize = 137;
    pub const MODSTAGE1PEAKGAINENV: usize = 138;
    pub const MODSTAGE1PEAKGAINNOISE: usize = 139;
    pub const MODSTAGE2AMOUNTLFO1: usize = 140;
    pub const MODSTAGE2AMOUNTLFO2: usize = 141;
    pub const MODSTAGE2AMOUNTENV: usize = 142;
    pub const MODSTAGE2AMOUNTNOISE: usize = 143;
    pub const MODSTAGE2BIASLFO1: usize = 144;
    pub const MODSTAGE2BIASLFO2: usize = 145;
    pub const MODSTAGE2BIASENV: usize = 146;
    pub const MODSTAGE2BIASNOISE: usize = 147;
    pub const MODSTAGE2TRIMLFO1: usize = 148;
    pub const MODSTAGE2TRIMLFO2: usize = 149;
    pub const MODSTAGE2TRIMENV: usize = 150;
    pub const MODSTAGE2TRIMNOISE: usize = 151;
    pub const MODSTAGE2FREQUENCYLFO1: usize = 152;
    pub const MODSTAGE2FREQUENCYLFO2: usize = 153;
    pub const MODSTAGE2FREQUENCYENV: usize = 154;
    pub const MODSTAGE2FREQUENCYNOISE: usize = 155;
    pub const MODSTAGE2RESONANCELFO1: usize = 156;
    pub const MODSTAGE2RESONANCELFO2: usize = 157;
    pub const MODSTAGE2RESONANCEENV: usize = 158;
    pub const MODSTAGE2RESONANCENOISE: usize = 159;
    pub const MODSTAGE2MORPHLFO1: usize = 160;
    pub const MODSTAGE2MORPHLFO2: usize = 161;
    pub const MODSTAGE2MORPHENV: usize = 162;
    pub const MODSTAGE2MORPHNOISE: usize = 163;
    pub const MODSTAGE2PEAKGAINLFO1: usize = 164;
    pub const MODSTAGE2PEAKGAINLFO2: usize = 165;
    pub const MODSTAGE2PEAKGAINENV: usize = 166;
    pub const MODSTAGE2PEAKGAINNOISE: usize = 167;
    pub const MODSTAGE3AMOUNTLFO1: usize = 168;
    pub const MODSTAGE3AMOUNTLFO2: usize = 169;
    pub const MODSTAGE3AMOUNTENV: usize = 170;
    pub const MODSTAGE3AMOUNTNOISE: usize = 171;
    pub const MODSTAGE3BIASLFO1: usize = 172;
    pub const MODSTAGE3BIASLFO2: usize = 173;
    pub const MODSTAGE3BIASENV: usize = 174;
    pub const MODSTAGE3BIASNOISE: usize = 175;
    pub const MODSTAGE3TRIMLFO1: usize = 176;
    pub const MODSTAGE3TRIMLFO2: usize = 177;
    pub const MODSTAGE3TRIMENV: usize = 178;
    pub const MODSTAGE3TRIMNOISE: usize = 179;
    pub const MODSTAGE3FREQUENCYLFO1: usize = 180;
    pub const MODSTAGE3FREQUENCYLFO2: usize = 181;
    pub const MODSTAGE3FREQUENCYENV: usize = 182;
    pub const MODSTAGE3FREQUENCYNOISE: usize = 183;
    pub const MODSTAGE3RESONANCELFO1: usize = 184;
    pub const MODSTAGE3RESONANCELFO2: usize = 185;
    pub const MODSTAGE3RESONANCEENV: usize = 186;
    pub const MODSTAGE3RESONANCENOISE: usize = 187;
    pub const MODSTAGE3MORPHLFO1: usize = 188;
    pub const MODSTAGE3MORPHLFO2: usize = 189;
    pub const MODSTAGE3MORPHENV: usize = 190;
    pub const MODSTAGE3MORPHNOISE: usize = 191;
    pub const MODSTAGE3PEAKGAINLFO1: usize = 192;
    pub const MODSTAGE3PEAKGAINLFO2: usize = 193;
    pub const MODSTAGE3PEAKGAINENV: usize = 194;
    pub const MODSTAGE3PEAKGAINNOISE: usize = 195;
    pub const MODFEEDBACKAMOUNTLFO1: usize = 196;
    pub const MODFEEDBACKAMOUNTLFO2: usize = 197;
    pub const MODFEEDBACKAMOUNTENV: usize = 198;
    pub const MODFEEDBACKAMOUNTNOISE: usize = 199;
    pub const MODFEEDBACKBANDWIDTHLFO1: usize = 200;
    pub const MODFEEDBACKBANDWIDTHLFO2: usize = 201;
    pub const MODFEEDBACKBANDWIDTHENV: usize = 202;
    pub const MODFEEDBACKBANDWIDTHNOISE: usize = 203;
    pub const MODFEEDBACKFREQUENCYLFO1: usize = 204;
    pub const MODFEEDBACKFREQUENCYLFO2: usize = 205;
    pub const MODFEEDBACKFREQUENCYENV: usize = 206;
    pub const MODFEEDBACKFREQUENCYNOISE: usize = 207;
    pub const MODFEEDBACKTIMELFO1: usize = 208;
    pub const MODFEEDBACKTIMELFO2: usize = 209;
    pub const MODFEEDBACKTIMEENV: usize = 210;
    pub const MODFEEDBACKTIMENOISE: usize = 211;
    pub const MODLFO1MORPHLFO1: usize = 212;
    pub const MODLFO1MORPHLFO2: usize = 213;
    pub const MODLFO1MORPHENV: usize = 214;
    pub const MODLFO1MORPHNOISE: usize = 215;
    pub const MODLFO1RATELFO1: usize = 216;
    pub const MODLFO1RATELFO2: usize = 217;
    pub const MODLFO1RATEENV: usize = 218;
    pub const MODLFO1RATENOISE: usize = 219;
    pub const MODLFO2MORPHLFO1: usize = 220;
    pub const MODLFO2MORPHLFO2: usize = 221;
    pub const MODLFO2MORPHENV: usize = 222;
    pub const MODLFO2MORPHNOISE: usize = 223;
    pub const MODLFO2RATELFO1: usize = 224;
    pub const MODLFO2RATELFO2: usize = 225;
    pub const MODLFO2RATEENV: usize = 226;
    pub const MODLFO2RATENOISE: usize = 227;
    pub const MODNOISERATELFO1: usize = 228;
    pub const MODNOISERATELFO2: usize = 229;
    pub const MODNOISERATEENV: usize = 230;
    pub const MODNOISERATENOISE: usize = 231;
    pub const MODOUTPUTLFO1: usize = 232;
    pub const MODOUTPUTLFO2: usize = 233;
    pub const MODOUTPUTENV: usize = 234;
    pub const MODOUTPUTNOISE: usize = 235;
    pub const MATRIX_START: usize = 92;
    pub const MATRIX_COUNT: usize = 144;
    pub(crate) const COUNT: usize = 236;
}

pub const ROUTING_NAMES: [&str; 7] = ["Single", "Serial", "Parallel", "Multi Band", "Mid Side", "Feedback", "Delay"];
pub const SHAPER_TYPE_NAMES: [&str; 12] = [
    "Soft Sine",
    "Digital Clip",
    "Bit Crusher",
    "Diode Clipper",
    "Tube Preamp",
    "Half Wave Rectifier",
    "Full Wave Rectifier",
    "Polynomial",
    "Fractal",
    "Tri Fold",
    "Noise Injection",
    "Shards",
];
pub const FILTER_TYPE_NAMES: [&str; 9] =
    ["LP", "BP", "HP", "Notch", "Peak", "Morph", "Comb", "Resampling", "Dispersion"];

/// The modulation matrix targets in storage order.
pub const TARGET_NAMES: [&str; 36] = [
    "Input",
    "ToneAmount",
    "ToneFrequency",
    "Blend",
    "DryWet",
    "Stage1Amount",
    "Stage1Bias",
    "Stage1Trim",
    "Stage1Frequency",
    "Stage1Resonance",
    "Stage1Morph",
    "Stage1PeakGain",
    "Stage2Amount",
    "Stage2Bias",
    "Stage2Trim",
    "Stage2Frequency",
    "Stage2Resonance",
    "Stage2Morph",
    "Stage2PeakGain",
    "Stage3Amount",
    "Stage3Bias",
    "Stage3Trim",
    "Stage3Frequency",
    "Stage3Resonance",
    "Stage3Morph",
    "Stage3PeakGain",
    "FeedbackAmount",
    "FeedbackBandwidth",
    "FeedbackFrequency",
    "FeedbackTime",
    "Lfo1Morph",
    "Lfo1Rate",
    "Lfo2Morph",
    "Lfo2Rate",
    "NoiseRate",
    "Output",
];
/// The modulation matrix sources in storage order: LFO 1, LFO 2, Env, Noise.
pub const SOURCE_NAMES: [&str; 4] = ["Lfo1", "Lfo2", "Env", "Noise"];

/// The parameter each modulation target drives, in [`TARGET_NAMES`] order.
pub const TARGET_PARAMS: [usize; 36] = [
    param::DRIVE,
    param::TONEAMOUNT,
    param::TONEFREQUENCY,
    param::BLEND,
    param::MIX,
    param::STAGE1SHAPERAMOUNT,
    param::STAGE1SHAPERBIAS,
    param::STAGE1SHAPERLEVEL,
    param::STAGE1FILTERFREQUENCY,
    param::STAGE1FILTERRESONANCE,
    param::STAGE1FILTERMORPH,
    param::STAGE1FILTERPEAK,
    param::STAGE2SHAPERAMOUNT,
    param::STAGE2SHAPERBIAS,
    param::STAGE2SHAPERLEVEL,
    param::STAGE2FILTERFREQUENCY,
    param::STAGE2FILTERRESONANCE,
    param::STAGE2FILTERMORPH,
    param::STAGE2FILTERPEAK,
    param::STAGE3SHAPERAMOUNT,
    param::STAGE3SHAPERBIAS,
    param::STAGE3SHAPERLEVEL,
    param::STAGE3FILTERFREQUENCY,
    param::STAGE3FILTERRESONANCE,
    param::STAGE3FILTERMORPH,
    param::STAGE3FILTERPEAK,
    param::FEEDBACKAMOUNT,
    param::FEEDBACKWIDTH,
    param::FEEDBACKFREQUENCY,
    param::FEEDBACKTIME,
    param::LFO1MORPH,
    param::LFO1RATE,
    param::LFO2MORPH,
    param::LFO2RATE,
    param::NOISERATE,
    param::OUTPUT,
];

const BASE_SPECS: [ParamSpec; 92] = [
    ParamSpec::continuous("drive", "Drive", (-24.0, 24.0), 0.0, Unit::Decibels, Scale::Linear).in_group("Input"),
    ParamSpec::continuous("toneAmount", "Tone Amount", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Input"),
    ParamSpec::continuous("toneFrequency", "Tone Frequency", (80.0, 2000.0), 180.0, Unit::Hertz, Scale::Logarithmic)
        .in_group("Input"),
    ParamSpec::toggle("color", "Color Compensation", false).in_group("Input"),
    ParamSpec::continuous("blend", "Blend", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear).in_group("Input"),
    ParamSpec::continuous("lowCrossover", "Low/Mid Crossover", (20.0, 5000.0), 200.0, Unit::Hertz, Scale::Logarithmic)
        .in_group("Input"),
    ParamSpec::continuous(
        "highCrossover",
        "Mid/High Crossover",
        (200.0, 18000.0),
        2000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )
    .in_group("Input"),
    ParamSpec::choice(
        "routing",
        "Routing",
        &["Single", "Serial", "Parallel", "Multi Band", "Mid Side", "Feedback", "Delay"],
        3,
    )
    .in_group("Input"),
    ParamSpec::toggle("stage1On", "Stage On", true).in_group("Stage 1"),
    ParamSpec::toggle("stage1ShaperOn", "Shaper On", true).in_group("Stage 1"),
    ParamSpec::choice(
        "stage1ShaperType",
        "Shaper Type",
        &[
            "Soft Sine",
            "Digital Clip",
            "Bit Crusher",
            "Diode Clipper",
            "Tube Preamp",
            "Half Wave Rectifier",
            "Full Wave Rectifier",
            "Polynomial",
            "Fractal",
            "Tri Fold",
            "Noise Injection",
            "Shards",
        ],
        0,
    )
    .in_group("Stage 1"),
    ParamSpec::continuous("stage1ShaperAmount", "Shaper Amount", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Stage 1"),
    ParamSpec::continuous("stage1ShaperBias", "Shaper Bias", (-1.0, 1.0), 0.0, Unit::None, Scale::Linear)
        .in_group("Stage 1"),
    ParamSpec::continuous("stage1ShaperLevel", "Shaper Level", (-24.0, 24.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Stage 1"),
    ParamSpec::toggle("stage1FilterOn", "Filter On", true).in_group("Stage 1"),
    ParamSpec::choice(
        "stage1FilterType",
        "Filter Type",
        &["LP", "BP", "HP", "Notch", "Peak", "Morph", "Comb", "Resampling", "Dispersion"],
        0,
    )
    .in_group("Stage 1"),
    ParamSpec::continuous(
        "stage1FilterFrequency",
        "Filter Frequency",
        (20.0, 20000.0),
        16000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )
    .in_group("Stage 1"),
    ParamSpec::continuous("stage1FilterResonance", "Filter Resonance", (0.0, 1.0), 0.1, Unit::None, Scale::Linear)
        .in_group("Stage 1"),
    ParamSpec::continuous("stage1FilterMorph", "Filter Morph", (0.0, 1.0), 0.0, Unit::None, Scale::Linear)
        .in_group("Stage 1"),
    ParamSpec::continuous("stage1FilterPeak", "Filter Peak Gain", (-12.0, 12.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Stage 1"),
    ParamSpec::toggle("stage1FilterPre", "Filter Pre", false).in_group("Stage 1"),
    ParamSpec::toggle("stage2On", "Stage On", true).in_group("Stage 2"),
    ParamSpec::toggle("stage2ShaperOn", "Shaper On", true).in_group("Stage 2"),
    ParamSpec::choice(
        "stage2ShaperType",
        "Shaper Type",
        &[
            "Soft Sine",
            "Digital Clip",
            "Bit Crusher",
            "Diode Clipper",
            "Tube Preamp",
            "Half Wave Rectifier",
            "Full Wave Rectifier",
            "Polynomial",
            "Fractal",
            "Tri Fold",
            "Noise Injection",
            "Shards",
        ],
        0,
    )
    .in_group("Stage 2"),
    ParamSpec::continuous("stage2ShaperAmount", "Shaper Amount", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Stage 2"),
    ParamSpec::continuous("stage2ShaperBias", "Shaper Bias", (-1.0, 1.0), 0.0, Unit::None, Scale::Linear)
        .in_group("Stage 2"),
    ParamSpec::continuous("stage2ShaperLevel", "Shaper Level", (-24.0, 24.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Stage 2"),
    ParamSpec::toggle("stage2FilterOn", "Filter On", true).in_group("Stage 2"),
    ParamSpec::choice(
        "stage2FilterType",
        "Filter Type",
        &["LP", "BP", "HP", "Notch", "Peak", "Morph", "Comb", "Resampling", "Dispersion"],
        0,
    )
    .in_group("Stage 2"),
    ParamSpec::continuous(
        "stage2FilterFrequency",
        "Filter Frequency",
        (20.0, 20000.0),
        16000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )
    .in_group("Stage 2"),
    ParamSpec::continuous("stage2FilterResonance", "Filter Resonance", (0.0, 1.0), 0.1, Unit::None, Scale::Linear)
        .in_group("Stage 2"),
    ParamSpec::continuous("stage2FilterMorph", "Filter Morph", (0.0, 1.0), 0.0, Unit::None, Scale::Linear)
        .in_group("Stage 2"),
    ParamSpec::continuous("stage2FilterPeak", "Filter Peak Gain", (-12.0, 12.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Stage 2"),
    ParamSpec::toggle("stage2FilterPre", "Filter Pre", false).in_group("Stage 2"),
    ParamSpec::toggle("stage3On", "Stage On", true).in_group("Stage 3"),
    ParamSpec::toggle("stage3ShaperOn", "Shaper On", true).in_group("Stage 3"),
    ParamSpec::choice(
        "stage3ShaperType",
        "Shaper Type",
        &[
            "Soft Sine",
            "Digital Clip",
            "Bit Crusher",
            "Diode Clipper",
            "Tube Preamp",
            "Half Wave Rectifier",
            "Full Wave Rectifier",
            "Polynomial",
            "Fractal",
            "Tri Fold",
            "Noise Injection",
            "Shards",
        ],
        0,
    )
    .in_group("Stage 3"),
    ParamSpec::continuous("stage3ShaperAmount", "Shaper Amount", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Stage 3"),
    ParamSpec::continuous("stage3ShaperBias", "Shaper Bias", (-1.0, 1.0), 0.0, Unit::None, Scale::Linear)
        .in_group("Stage 3"),
    ParamSpec::continuous("stage3ShaperLevel", "Shaper Level", (-24.0, 24.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Stage 3"),
    ParamSpec::toggle("stage3FilterOn", "Filter On", true).in_group("Stage 3"),
    ParamSpec::choice(
        "stage3FilterType",
        "Filter Type",
        &["LP", "BP", "HP", "Notch", "Peak", "Morph", "Comb", "Resampling", "Dispersion"],
        0,
    )
    .in_group("Stage 3"),
    ParamSpec::continuous(
        "stage3FilterFrequency",
        "Filter Frequency",
        (20.0, 20000.0),
        16000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )
    .in_group("Stage 3"),
    ParamSpec::continuous("stage3FilterResonance", "Filter Resonance", (0.0, 1.0), 0.1, Unit::None, Scale::Linear)
        .in_group("Stage 3"),
    ParamSpec::continuous("stage3FilterMorph", "Filter Morph", (0.0, 1.0), 0.0, Unit::None, Scale::Linear)
        .in_group("Stage 3"),
    ParamSpec::continuous("stage3FilterPeak", "Filter Peak Gain", (-12.0, 12.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Stage 3"),
    ParamSpec::toggle("stage3FilterPre", "Filter Pre", false).in_group("Stage 3"),
    ParamSpec::continuous("feedbackAmount", "Feedback Amount", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Feedback"),
    ParamSpec::choice("feedbackTimeMode", "Feedback Time Mode", &["Time", "Synced", "Triplet", "Dotted", "Note"], 0)
        .in_group("Feedback"),
    ParamSpec::continuous("feedbackTime", "Feedback Time", (0.001, 0.5), 0.0182, Unit::Seconds, Scale::Logarithmic)
        .in_group("Feedback"),
    ParamSpec::choice(
        "feedbackSynced",
        "Feedback Synced Rate",
        &["1/128", "1/64", "1/32", "1/16", "1/8", "1/4", "1/2", "1"],
        3,
    )
    .in_group("Feedback"),
    ParamSpec::integer("feedbackNote", "Feedback Note", (12, 84), 33, Unit::Key).in_group("Feedback"),
    ParamSpec::continuous(
        "feedbackFrequency",
        "Feedback Frequency",
        (50.0, 18000.0),
        1000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )
    .in_group("Feedback"),
    ParamSpec::continuous("feedbackWidth", "Feedback Width", (0.5, 9.0), 8.0, Unit::Octaves, Scale::Linear)
        .in_group("Feedback"),
    ParamSpec::toggle("feedbackInvert", "Feedback Invert", false).in_group("Feedback"),
    ParamSpec::toggle("feedbackGate", "Feedback Gate", true).in_group("Feedback"),
    ParamSpec::continuous("compAmount", "Compression Amount", (0.0, 1.0), 0.25, Unit::Percent, Scale::Linear)
        .in_group("Global"),
    ParamSpec::toggle("compHighPass", "Compressor Sidechain High-Pass", true).in_group("Global"),
    ParamSpec::continuous("output", "Output", (-48.0, 12.0), 0.0, Unit::Decibels, Scale::Linear).in_group("Global"),
    ParamSpec::continuous("mix", "Dry/Wet", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear).in_group("Global"),
    ParamSpec::toggle("hiQuality", "High Quality", false).in_group("Global"),
    ParamSpec::continuous("globalModAmount", "Global Modulation Amount", (0.0, 2.0), 1.0, Unit::Percent, Scale::Linear)
        .in_group("Global"),
    ParamSpec::toggle("sidechainOn", "External Sidechain", false).in_group("Sidechain"),
    ParamSpec::continuous("sidechainGain", "Sidechain Gain", (-60.0, 24.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Sidechain"),
    ParamSpec::continuous("sidechainMix", "Sidechain Mix", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear)
        .in_group("Sidechain"),
    ParamSpec::choice("lfo1RateMode", "Rate Mode", &["Free", "Synced", "Triplet", "Dotted", "Sixteenth"], 1)
        .in_group("LFO 1"),
    ParamSpec::continuous("lfo1Rate", "Rate", (0.01, 10.0), 1.0, Unit::Hertz, Scale::Logarithmic).in_group("LFO 1"),
    ParamSpec::choice(
        "lfo1Synced",
        "Synced Rate",
        &["1/64", "1/32", "1/16", "1/8", "1/4", "1/2", "1", "2", "4", "8"],
        6,
    )
    .in_group("LFO 1"),
    ParamSpec::integer("lfo1Sixteenth", "Sixteenths", (1, 64), 8, Unit::None).in_group("LFO 1"),
    ParamSpec::choice("lfo1Wave", "Waveform", &["Sine", "Triangle", "Square", "Ramp Up", "Ramp Down"], 1)
        .in_group("LFO 1"),
    ParamSpec::continuous("lfo1Morph", "Morph", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear).in_group("LFO 1"),
    ParamSpec::continuous("lfo1Smooth", "Smooth", (0.0, 1.0), 0.05, Unit::Percent, Scale::Linear).in_group("LFO 1"),
    ParamSpec::choice("lfo2RateMode", "Rate Mode", &["Free", "Synced", "Triplet", "Dotted", "Sixteenth"], 1)
        .in_group("LFO 2"),
    ParamSpec::continuous("lfo2Rate", "Rate", (0.01, 10.0), 1.0, Unit::Hertz, Scale::Logarithmic).in_group("LFO 2"),
    ParamSpec::choice(
        "lfo2Synced",
        "Synced Rate",
        &["1/64", "1/32", "1/16", "1/8", "1/4", "1/2", "1", "2", "4", "8"],
        6,
    )
    .in_group("LFO 2"),
    ParamSpec::integer("lfo2Sixteenth", "Sixteenths", (1, 64), 8, Unit::None).in_group("LFO 2"),
    ParamSpec::choice("lfo2Wave", "Waveform", &["Sine", "Triangle", "Square", "Ramp Up", "Ramp Down"], 1)
        .in_group("LFO 2"),
    ParamSpec::continuous("lfo2Morph", "Morph", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear).in_group("LFO 2"),
    ParamSpec::continuous("lfo2Smooth", "Smooth", (0.0, 1.0), 0.05, Unit::Percent, Scale::Linear).in_group("LFO 2"),
    ParamSpec::continuous("envAttack", "Attack", (0.0, 0.1), 0.001, Unit::Seconds, Scale::Linear).in_group("Envelope"),
    ParamSpec::continuous("envRelease", "Release", (0.01, 3.0), 0.1, Unit::Seconds, Scale::Logarithmic)
        .in_group("Envelope"),
    ParamSpec::toggle("envHold", "Envelope Hold", true).in_group("Envelope"),
    ParamSpec::continuous("envThreshold", "Envelope Threshold", (-70.0, 0.0), -70.0, Unit::Decibels, Scale::Linear)
        .in_group("Envelope"),
    ParamSpec::continuous("envGain", "Envelope Gain", (0.0, 36.0), 0.0, Unit::Decibels, Scale::Linear)
        .in_group("Envelope"),
    ParamSpec::continuous(
        "envFrequency",
        "Envelope Frequency",
        (50.0, 18000.0),
        1000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )
    .in_group("Envelope"),
    ParamSpec::continuous("envWidth", "Envelope Width", (0.5, 9.0), 8.0, Unit::Octaves, Scale::Linear)
        .in_group("Envelope"),
    ParamSpec::choice("noiseRateMode", "Rate Mode", &["Free", "Synced", "Triplet", "Dotted", "Sixteenth"], 1)
        .in_group("Noise"),
    ParamSpec::continuous("noiseRate", "Rate", (0.01, 10.0), 1.0, Unit::Hertz, Scale::Logarithmic).in_group("Noise"),
    ParamSpec::choice(
        "noiseSynced",
        "Synced Rate",
        &["1/64", "1/32", "1/16", "1/8", "1/4", "1/2", "1", "2", "4", "8"],
        4,
    )
    .in_group("Noise"),
    ParamSpec::integer("noiseSixteenth", "Sixteenths", (1, 64), 4, Unit::None).in_group("Noise"),
    ParamSpec::choice("noiseType", "Noise Type", &["Simplex", "Wander", "Sample & Hold", "Brown"], 0).in_group("Noise"),
    ParamSpec::continuous("noiseSmooth", "Noise Smooth", (0.0, 1.0), 0.05, Unit::Percent, Scale::Linear)
        .in_group("Noise"),
];

const MATRIX_SPECS: [ParamSpec; 144] = [
    ParamSpec::continuous("modInputLfo1", "Input / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modInputLfo2", "Input / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modInputEnv", "Input / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modInputNoise", "Input / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modToneAmountLfo1", "Tone Amount / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modToneAmountLfo2", "Tone Amount / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modToneAmountEnv", "Tone Amount / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modToneAmountNoise", "Tone Amount / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modToneFrequencyLfo1",
        "Tone Frequency / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modToneFrequencyLfo2",
        "Tone Frequency / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modToneFrequencyEnv",
        "Tone Frequency / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modToneFrequencyNoise",
        "Tone Frequency / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modBlendLfo1", "Blend / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modBlendLfo2", "Blend / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modBlendEnv", "Blend / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modBlendNoise", "Blend / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modDryWetLfo1", "Dry/Wet / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modDryWetLfo2", "Dry/Wet / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modDryWetEnv", "Dry/Wet / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modDryWetNoise", "Dry/Wet / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1AmountLfo1",
        "Stage 1 Amount / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1AmountLfo2",
        "Stage 1 Amount / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1AmountEnv", "Stage 1 Amount / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1AmountNoise",
        "Stage 1 Amount / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1BiasLfo1", "Stage 1 Bias / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1BiasLfo2", "Stage 1 Bias / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1BiasEnv", "Stage 1 Bias / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1BiasNoise", "Stage 1 Bias / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1TrimLfo1", "Stage 1 Level / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1TrimLfo2", "Stage 1 Level / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1TrimEnv", "Stage 1 Level / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1TrimNoise",
        "Stage 1 Level / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1FrequencyLfo1",
        "Stage 1 Frequency / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1FrequencyLfo2",
        "Stage 1 Frequency / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1FrequencyEnv",
        "Stage 1 Frequency / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1FrequencyNoise",
        "Stage 1 Frequency / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1ResonanceLfo1",
        "Stage 1 Resonance / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1ResonanceLfo2",
        "Stage 1 Resonance / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1ResonanceEnv",
        "Stage 1 Resonance / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1ResonanceNoise",
        "Stage 1 Resonance / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1MorphLfo1",
        "Stage 1 Morph / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1MorphLfo2",
        "Stage 1 Morph / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage1MorphEnv", "Stage 1 Morph / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1MorphNoise",
        "Stage 1 Morph / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1PeakGainLfo1",
        "Stage 1 Peak Gain / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1PeakGainLfo2",
        "Stage 1 Peak Gain / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1PeakGainEnv",
        "Stage 1 Peak Gain / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage1PeakGainNoise",
        "Stage 1 Peak Gain / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2AmountLfo1",
        "Stage 2 Amount / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2AmountLfo2",
        "Stage 2 Amount / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2AmountEnv", "Stage 2 Amount / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2AmountNoise",
        "Stage 2 Amount / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2BiasLfo1", "Stage 2 Bias / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2BiasLfo2", "Stage 2 Bias / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2BiasEnv", "Stage 2 Bias / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2BiasNoise", "Stage 2 Bias / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2TrimLfo1", "Stage 2 Level / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2TrimLfo2", "Stage 2 Level / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2TrimEnv", "Stage 2 Level / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2TrimNoise",
        "Stage 2 Level / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2FrequencyLfo1",
        "Stage 2 Frequency / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2FrequencyLfo2",
        "Stage 2 Frequency / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2FrequencyEnv",
        "Stage 2 Frequency / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2FrequencyNoise",
        "Stage 2 Frequency / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2ResonanceLfo1",
        "Stage 2 Resonance / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2ResonanceLfo2",
        "Stage 2 Resonance / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2ResonanceEnv",
        "Stage 2 Resonance / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2ResonanceNoise",
        "Stage 2 Resonance / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2MorphLfo1",
        "Stage 2 Morph / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2MorphLfo2",
        "Stage 2 Morph / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage2MorphEnv", "Stage 2 Morph / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2MorphNoise",
        "Stage 2 Morph / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2PeakGainLfo1",
        "Stage 2 Peak Gain / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2PeakGainLfo2",
        "Stage 2 Peak Gain / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2PeakGainEnv",
        "Stage 2 Peak Gain / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage2PeakGainNoise",
        "Stage 2 Peak Gain / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3AmountLfo1",
        "Stage 3 Amount / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3AmountLfo2",
        "Stage 3 Amount / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3AmountEnv", "Stage 3 Amount / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3AmountNoise",
        "Stage 3 Amount / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3BiasLfo1", "Stage 3 Bias / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3BiasLfo2", "Stage 3 Bias / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3BiasEnv", "Stage 3 Bias / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3BiasNoise", "Stage 3 Bias / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3TrimLfo1", "Stage 3 Level / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3TrimLfo2", "Stage 3 Level / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3TrimEnv", "Stage 3 Level / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3TrimNoise",
        "Stage 3 Level / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3FrequencyLfo1",
        "Stage 3 Frequency / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3FrequencyLfo2",
        "Stage 3 Frequency / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3FrequencyEnv",
        "Stage 3 Frequency / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3FrequencyNoise",
        "Stage 3 Frequency / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3ResonanceLfo1",
        "Stage 3 Resonance / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3ResonanceLfo2",
        "Stage 3 Resonance / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3ResonanceEnv",
        "Stage 3 Resonance / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3ResonanceNoise",
        "Stage 3 Resonance / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3MorphLfo1",
        "Stage 3 Morph / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3MorphLfo2",
        "Stage 3 Morph / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modStage3MorphEnv", "Stage 3 Morph / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3MorphNoise",
        "Stage 3 Morph / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3PeakGainLfo1",
        "Stage 3 Peak Gain / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3PeakGainLfo2",
        "Stage 3 Peak Gain / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3PeakGainEnv",
        "Stage 3 Peak Gain / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modStage3PeakGainNoise",
        "Stage 3 Peak Gain / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackAmountLfo1",
        "Feedback Amount / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackAmountLfo2",
        "Feedback Amount / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackAmountEnv",
        "Feedback Amount / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackAmountNoise",
        "Feedback Amount / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackBandwidthLfo1",
        "Feedback Width / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackBandwidthLfo2",
        "Feedback Width / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackBandwidthEnv",
        "Feedback Width / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackBandwidthNoise",
        "Feedback Width / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackFrequencyLfo1",
        "Feedback Frequency / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackFrequencyLfo2",
        "Feedback Frequency / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackFrequencyEnv",
        "Feedback Frequency / Env",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackFrequencyNoise",
        "Feedback Frequency / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackTimeLfo1",
        "Feedback Time / LFO 1",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackTimeLfo2",
        "Feedback Time / LFO 2",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modFeedbackTimeEnv", "Feedback Time / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous(
        "modFeedbackTimeNoise",
        "Feedback Time / Noise",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )
    .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1MorphLfo1", "LFO 1 Morph / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1MorphLfo2", "LFO 1 Morph / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1MorphEnv", "LFO 1 Morph / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1MorphNoise", "LFO 1 Morph / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1RateLfo1", "LFO 1 Rate / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1RateLfo2", "LFO 1 Rate / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1RateEnv", "LFO 1 Rate / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo1RateNoise", "LFO 1 Rate / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2MorphLfo1", "LFO 2 Morph / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2MorphLfo2", "LFO 2 Morph / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2MorphEnv", "LFO 2 Morph / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2MorphNoise", "LFO 2 Morph / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2RateLfo1", "LFO 2 Rate / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2RateLfo2", "LFO 2 Rate / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2RateEnv", "LFO 2 Rate / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modLfo2RateNoise", "LFO 2 Rate / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modNoiseRateLfo1", "Noise Rate / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modNoiseRateLfo2", "Noise Rate / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modNoiseRateEnv", "Noise Rate / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modNoiseRateNoise", "Noise Rate / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modOutputLfo1", "Output / LFO 1", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modOutputLfo2", "Output / LFO 2", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modOutputEnv", "Output / Env", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
    ParamSpec::continuous("modOutputNoise", "Output / Noise", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Modulation Matrix"),
];

static ALL_SPECS: [ParamSpec; 236] = build_specs();

const fn build_specs() -> [ParamSpec; param::COUNT] {
    let mut all = [blank(); param::COUNT];
    let mut i = 0;
    while i < BASE_SPECS.len() {
        all[i] = BASE_SPECS[i];
        i += 1;
    }
    let mut j = 0;
    while j < MATRIX_SPECS.len() {
        all[i + j] = MATRIX_SPECS[j];
        j += 1;
    }
    all
}

static PARAMS: [ParamInfo; param::COUNT] = params(&ALL_SPECS);

pub static INFO: DeviceInfo = DeviceInfo::new("lion", "Lion", Role::Effect, &PARAMS);

pub(crate) fn param_infos() -> &'static [ParamInfo; param::COUNT] {
    &PARAMS
}
