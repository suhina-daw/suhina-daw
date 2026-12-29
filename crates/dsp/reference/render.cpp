// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// A Faust architecture that renders one fixed scenario to raw little-endian f32 on standard
// output. It is a development tool for the reference renders in `crates/dsp/tests/golden`: it is
// not part of the Suhina build, and nothing here ships.
//
//   faust -lang cpp -double -a render.cpp -cn suhina_render svf.dsp -o svf.cpp
//   c++ -std=c++17 -O2 -DFAUSTFLOAT=double -I"$(brew --prefix faust)/include" svf.cpp -o svf
//   ./svf --sr 48000 --frames 4096 --input impulse --set cutoff=1000 > impulse.f32
//
// Write your own architecture rather than editing one Faust ships: the architecture section of
// those files may not be modified under their licence.

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <new>
#include <string>
#include <utility>
#include <vector>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

#include "faust/dsp/dsp.h"
#include "faust/gui/MapUI.h"
#include "faust/gui/meta.h"

<<includeIntrinsic>>

/********************END ARCHITECTURE SECTION (part 1/2)****************/

/**************************BEGIN USER SECTION **************************/
<<includeclass>>
/***************************END USER SECTION ***************************/

/*******************BEGIN ARCHITECTURE SECTION (part 2/2)***************/

namespace {

constexpr double kPi = 3.14159265358979323846;

enum class Source { Impulse, Sine, Dc, Noise, Silence };

struct Options {
    int sample_rate = 48'000;
    int frames = 4'096;
    Source source = Source::Impulse;
    double frequency = 1'000.0;
    double amplitude = 1.0;
    std::vector<std::pair<std::string, double>> params;
};

bool parse_int(const char* text, int& out) {
    char* end = nullptr;
    const long value = std::strtol(text, &end, 10);
    if (end == text || *end != '\0' || value <= 0 || value > 1'000'000'000L) {
        return false;
    }
    out = static_cast<int>(value);
    return true;
}

bool parse_double(const char* text, double& out) {
    char* end = nullptr;
    const double value = std::strtod(text, &end);
    if (end == text || *end != '\0' || !std::isfinite(value)) {
        return false;
    }
    out = value;
    return true;
}

bool parse_source(const std::string& text, Source& out) {
    if (text == "impulse") {
        out = Source::Impulse;
    } else if (text == "sine") {
        out = Source::Sine;
    } else if (text == "dc") {
        out = Source::Dc;
    } else if (text == "noise") {
        out = Source::Noise;
    } else if (text == "silence") {
        out = Source::Silence;
    } else {
        return false;
    }
    return true;
}

int usage(const char* name) {
    std::fprintf(stderr,
                 "usage: %s [--sr N] [--frames N] [--input impulse|sine|dc|noise|silence]\n"
                 "          [--freq HZ] [--amp A] [--set /path=value]...\n",
                 name);
    return 2;
}

/// Deterministic white noise: the same samples on every machine and compiler.
double noise(std::uint32_t& state) {
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    return static_cast<double>(state) / 2'147'483'648.0 - 1.0;
}

}  // namespace

int main(int argc, char** argv) {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif

    Options options;
    for (int i = 1; i < argc; ++i) {
        const std::string argument = argv[i];
        auto next = [&]() -> const char* {
            if (i + 1 >= argc) {
                return nullptr;
            }
            return argv[++i];
        };
        const char* value = nullptr;
        if (argument == "--sr") {
            if ((value = next()) == nullptr || !parse_int(value, options.sample_rate)) {
                return usage(argv[0]);
            }
        } else if (argument == "--frames") {
            if ((value = next()) == nullptr || !parse_int(value, options.frames)) {
                return usage(argv[0]);
            }
        } else if (argument == "--input") {
            if ((value = next()) == nullptr || !parse_source(value, options.source)) {
                return usage(argv[0]);
            }
        } else if (argument == "--freq") {
            if ((value = next()) == nullptr || !parse_double(value, options.frequency)) {
                return usage(argv[0]);
            }
        } else if (argument == "--amp") {
            if ((value = next()) == nullptr || !parse_double(value, options.amplitude)) {
                return usage(argv[0]);
            }
        } else if (argument == "--set") {
            if ((value = next()) == nullptr) {
                return usage(argv[0]);
            }
            const std::string setting = value;
            const std::size_t equals = setting.find('=');
            double number = 0.0;
            if (equals == std::string::npos || !parse_double(setting.c_str() + equals + 1, number)) {
                return usage(argv[0]);
            }
            options.params.emplace_back(setting.substr(0, equals), number);
        } else {
            return usage(argv[0]);
        }
    }

    suhina_render processor;
    processor.init(options.sample_rate);

    MapUI ui;
    processor.buildUserInterface(&ui);
    for (const auto& [path, number] : options.params) {
        bool known = false;
        for (int i = 0; i < ui.getParamsCount(); ++i) {
            if (path == ui.getParamAddress(i) || path == ui.getParamShortname(i) || path == ui.getParamLabel(i)) {
                known = true;
                break;
            }
        }
        if (!known) {
            std::fprintf(stderr, "render: no parameter %s; the DSP has:", path.c_str());
            for (int i = 0; i < ui.getParamsCount(); ++i) {
                std::fprintf(stderr, " %s", ui.getParamAddress(i).c_str());
            }
            std::fprintf(stderr, "\n");
            return 2;
        }
        ui.setParamValue(path, static_cast<FAUSTFLOAT>(number));
    }

    const int inputs = processor.getNumInputs();
    const int outputs = processor.getNumOutputs();
    if (outputs <= 0) {
        std::fprintf(stderr, "render: the DSP has no outputs\n");
        return 2;
    }

    // Render in fixed-size blocks so a large --frames does not allocate memory proportional to
    // the whole render, and report an allocation failure rather than aborting.
    constexpr int kBlockFrames = 4'096;
    std::vector<std::vector<FAUSTFLOAT>> input;
    std::vector<std::vector<FAUSTFLOAT>> output;
    std::vector<FAUSTFLOAT*> input_pointers;
    std::vector<FAUSTFLOAT*> output_pointers;
    std::vector<float> interleaved;
    try {
        input.assign(static_cast<std::size_t>(inputs),
                     std::vector<FAUSTFLOAT>(static_cast<std::size_t>(kBlockFrames), 0.0));
        output.assign(static_cast<std::size_t>(outputs),
                      std::vector<FAUSTFLOAT>(static_cast<std::size_t>(kBlockFrames), 0.0));
        input_pointers.resize(static_cast<std::size_t>(inputs));
        output_pointers.resize(static_cast<std::size_t>(outputs));
        for (int channel = 0; channel < inputs; ++channel) {
            input_pointers[static_cast<std::size_t>(channel)] = input[static_cast<std::size_t>(channel)].data();
        }
        for (int channel = 0; channel < outputs; ++channel) {
            output_pointers[static_cast<std::size_t>(channel)] = output[static_cast<std::size_t>(channel)].data();
        }
        interleaved.resize(static_cast<std::size_t>(kBlockFrames) * static_cast<std::size_t>(outputs));
    } catch (const std::bad_alloc&) {
        std::fprintf(stderr, "render: out of memory for %d input and %d output channels\n", inputs, outputs);
        return 2;
    }

    std::uint32_t state = 0x2545F491u;
    for (int start = 0; start < options.frames; start += kBlockFrames) {
        const int remaining = options.frames - start;
        const int block_frames = remaining < kBlockFrames ? remaining : kBlockFrames;
        if (inputs > 0) {
            std::vector<FAUSTFLOAT>& source = input[0];
            for (int offset = 0; offset < block_frames; ++offset) {
                const int frame = start + offset;
                const double phase = 2.0 * kPi * options.frequency * static_cast<double>(frame)
                                     / static_cast<double>(options.sample_rate);
                const double value = [&]() -> double {
                    switch (options.source) {
                        case Source::Impulse:
                            return frame == 0 ? options.amplitude : 0.0;
                        case Source::Sine:
                            return options.amplitude * std::sin(phase);
                        case Source::Dc:
                            return options.amplitude;
                        case Source::Noise:
                            return options.amplitude * noise(state);
                        case Source::Silence:
                            return 0.0;
                    }
                    return 0.0;
                }();
                source[static_cast<std::size_t>(offset)] = static_cast<FAUSTFLOAT>(value);
            }
        }

        processor.compute(block_frames, input_pointers.data(), output_pointers.data());

        for (int frame = 0; frame < block_frames; ++frame) {
            for (int channel = 0; channel < outputs; ++channel) {
                interleaved[static_cast<std::size_t>(frame) * static_cast<std::size_t>(outputs)
                            + static_cast<std::size_t>(channel)] =
                    static_cast<float>(output[static_cast<std::size_t>(channel)][static_cast<std::size_t>(frame)]);
            }
        }
        const std::size_t samples =
            static_cast<std::size_t>(block_frames) * static_cast<std::size_t>(outputs);
        if (std::fwrite(interleaved.data(), sizeof(float), samples, stdout) != samples) {
            std::fprintf(stderr, "render: writing the samples failed\n");
            return 2;
        }
    }
    if (std::fflush(stdout) != 0) {
        std::fprintf(stderr, "render: writing the samples failed\n");
        return 2;
    }
    return 0;
}

/*******************END ARCHITECTURE SECTION (part 2/2)***************/
