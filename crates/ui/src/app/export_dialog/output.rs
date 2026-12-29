// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Destination, format-specific controls and processing shared by immediate and queued jobs.
use super::*;

const DEPTHS: [(&str, &str); 3] = [("32-bit float", "32f"), ("24-bit PCM", "24"), ("16-bit PCM", "16")];
const MP3: [(&str, &str); 6] = [
    ("320 kbps", "320"),
    ("256 kbps", "256"),
    ("192 kbps", "192"),
    ("128 kbps", "128"),
    ("VBR V0", "v0"),
    ("VBR V2", "v2"),
];
const TAILS: [(&str, &str); 4] =
    [("Hard cut", "cut"), ("Extra playback", "extra"), ("Effects decay", "decay"), ("Wrap decay", "wrap")];

#[derive(Debug, Clone)]
pub(super) struct Codec {
    label: &'static str,
    ext: &'static str,
    enabled: bool,
    rate: u32,
    depth: usize,
    dither: bool,
    bitrate: usize,
}

impl Codec {
    fn new(label: &'static str, ext: &'static str, hz: u32) -> Self {
        let rate = if ext == "mp3" && !matches!(hz, 32000 | 44100 | 48000) { 48000 } else { hz };
        Self { label, ext, enabled: ext == "wav", rate, depth: usize::from(ext == "flac"), dither: true, bitrate: 0 }
    }
    fn pcm(&self) -> bool {
        matches!(self.ext, "flac" | "wav")
    }
    fn settings(&self) -> Value {
        let mut v = json!({"format":self.ext,"sampleRate":self.rate});
        if self.pcm() {
            v["bitDepth"] = json!(DEPTHS[self.depth].1);
            if self.depth > 0 {
                v["dither"] = json!(self.dither);
            }
        } else if self.ext == "mp3" {
            v["mp3Rate"] = json!(MP3[self.bitrate].1);
        }
        v
    }
    fn bytes_per_second(&self, mono: bool) -> f64 {
        match self.ext {
            "mp3" => {
                f64::from(MP3[self.bitrate].1.parse::<u32>().unwrap_or(if self.bitrate == 4 { 245 } else { 190 }))
                    * 125.0
            }
            "ogg" => {
                if mono {
                    12000.0
                } else {
                    24000.0
                }
            }
            _ => f64::from(self.rate) * [4.0, 3.0, 2.0][self.depth] * if mono { 1.0 } else { 2.0 },
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        let rates = if self.ext == "mp3" {
            vec![32_000, 44_100, 48_000]
        } else {
            vec![32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000]
        };
        let mut options = rates.into_iter().map(|rate| (format!("{rate} Hz"), rate)).collect::<Vec<_>>();
        if !options.iter().any(|(_, rate)| *rate == self.rate) {
            options.push((format!("{} Hz", self.rate), self.rate));
        }
        row(ui, "Sample rate", |ui, width| {
            if let Some(rate) = combo(ui, "Sample rate", &format!("{} Hz", self.rate), width, |ui| {
                options.into_iter().find_map(|(name, n)| item(ui, &name, n == self.rate).then_some(n))
            }) {
                self.rate = rate;
            }
        });
        if self.pcm() {
            row(ui, "Bit depth", |ui, width| {
                if let Some(depth) = combo(ui, "Bit depth", DEPTHS[self.depth].0, width, |ui| {
                    DEPTHS
                        .iter()
                        .enumerate()
                        .skip(usize::from(self.ext == "flac"))
                        .find_map(|(i, (text, _))| item(ui, text, i == self.depth).then_some(i))
                }) {
                    self.depth = depth;
                }
            });
        } else if self.ext == "mp3" {
            row(ui, "MP3 rate", |ui, width| {
                if let Some(rate) = combo(ui, "MP3 rate", MP3[self.bitrate].0, width, |ui| {
                    MP3.iter().enumerate().find_map(|(i, (text, _))| item(ui, text, i == self.bitrate).then_some(i))
                }) {
                    self.bitrate = rate;
                }
            });
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Output {
    pub folder: String,
    pub file: String,
    pub pattern: String,
    pub prefix: String,
    pub suffix: String,
    codecs: [Codec; 4],
    primary: usize,
    auto: bool,
    normalize: bool,
    mono: bool,
    returns: bool,
    main_fx: bool,
    tail_mode: usize,
    tail: String,
}

impl Output {
    pub fn new(path: &Path, hz: u32) -> Self {
        let mut out = Self {
            folder: path.parent().unwrap_or_else(|| Path::new(".")).display().to_string(),
            file: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            pattern: "{source} - {range}".into(),
            prefix: String::new(),
            suffix: String::new(),
            codecs: [
                Codec::new("WAV", "wav", hz),
                Codec::new("FLAC", "flac", hz),
                Codec::new("Ogg Vorbis", "ogg", hz),
                Codec::new("MP3", "mp3", hz),
            ],
            primary: 0,
            auto: true,
            normalize: false,
            mono: false,
            returns: false,
            main_fx: false,
            tail_mode: 0,
            tail: "4".into(),
        };
        out.follow_extension();
        out
    }

    pub fn from_queue(job: &Value) -> Self {
        let m = &job["matrix"];
        let mut out = Self::new(Path::new(""), 48000);
        out.folder = job["path"].as_str().unwrap_or_default().into();
        out.pattern = m["pattern"].as_str().unwrap_or("{range} - {source}").into();
        out.prefix = m["prefix"].as_str().unwrap_or_default().into();
        out.suffix = m["suffix"].as_str().unwrap_or_default().into();
        out.normalize = m["normalize"] == true;
        out.mono = m["mono"] == true;
        out.returns = m["returns"] == true;
        out.main_fx = m["mainFx"] == true;
        out.tail_mode = TAILS.iter().position(|(_, v)| m["tailMode"] == *v).unwrap_or(0);
        out.tail = m["tail"].as_f64().unwrap_or(4.0).to_string();
        for c in &mut out.codecs {
            let settings = m["formats"].as_array().and_then(|list| list.iter().find(|f| f["format"] == c.ext));
            c.enabled = settings.is_some();
            if let Some(f) = settings {
                c.rate = f["sampleRate"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(48000);
                c.depth = DEPTHS.iter().position(|(_, v)| f["bitDepth"] == *v).unwrap_or(c.depth);
                c.dither = f["dither"].as_bool().unwrap_or(true);
                c.bitrate = MP3.iter().position(|(_, v)| f["mp3Rate"] == *v).unwrap_or(0);
            }
        }
        out.primary = out.codecs.iter().position(|c| c.enabled).unwrap_or(0);
        out
    }

    pub fn pick(&mut self, path: &Path, matrix: bool) {
        if let Some(parent) = path.parent() {
            self.folder = parent.display().to_string();
        }
        if !matrix {
            self.file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.follow_extension();
            self.auto = false;
        }
    }
    fn follow_extension(&mut self) {
        if let Some(ext) = Path::new(&self.file).extension().and_then(|e| e.to_str())
            && let Some(chosen) = self.codecs.iter().position(|c| c.ext.eq_ignore_ascii_case(ext))
        {
            self.primary = chosen;
        }
    }

    pub fn enter_matrix(&mut self) {
        if self.codecs.iter().filter(|c| c.enabled).count() <= 1 {
            for (i, c) in self.codecs.iter_mut().enumerate() {
                c.enabled = i == self.primary;
            }
        }
    }

    pub fn rename(&mut self, stem: &str) {
        self.file = format!("{stem}.{}", self.codecs[self.primary].ext);
    }
    pub fn compact(&mut self) {
        let ext = self.codecs[self.primary].ext;
        self.file = with_extension(&self.file, ext);
    }

    pub fn inspector(&mut self, ui: &mut Ui, matrix: bool, focus: &mut bool) -> Option<ExportChoice> {
        controls::heading(ui, "Destination");
        let mut browse = None;
        row(ui, "Folder", |ui, width| {
            field(ui, "Export folder", &mut self.folder, (width - 64.0).max(56.0));
            if controls::button_named(ui, "Browse…", "Browse for the export folder").clicked() {
                browse = Some(ExportChoice::BrowseFolder);
            }
        });
        if matrix {
            row(ui, "Pattern", |ui, width| {
                field(ui, "File name pattern", &mut self.pattern, width);
            });
            ui.horizontal_wrapped(|ui| {
                if let Some(token) = combo(ui, "Insert field", "Insert field…", 108.0, |ui| {
                    [
                        "{project}",
                        "{source}",
                        "{tracknumber}",
                        "{range}",
                        "{format}",
                        "{samplerate}",
                        "{date}",
                        "{counter}",
                        "/",
                    ]
                    .into_iter()
                    .find(|s| item(ui, s, false))
                }) {
                    self.pattern.push_str(token);
                }
                controls::note(ui, "Use / for subfolders.");
            });
        } else {
            row(ui, "File name", |ui, width| {
                let r = field(ui, "File to export to", &mut self.file, (width - 34.0).max(56.0));
                if controls::button_named(ui, "…", "Browse for the file to export to").clicked() {
                    browse = Some(ExportChoice::Browse);
                }
                if std::mem::take(focus) && ui.is_enabled() {
                    r.request_focus();
                }
                if r.changed() {
                    if Path::new(&self.file).is_absolute() {
                        let file = PathBuf::from(&self.file);
                        self.pick(&file, false);
                        self.auto = true;
                    } else if self.auto {
                        self.follow_extension();
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - 94.0) * 0.5).max(56.0);
            for (name, value) in [("Prefix", &mut self.prefix), ("Suffix", &mut self.suffix)] {
                controls::text(ui, name);
                field(ui, name, value, width)
                    .on_hover_text("Applies to each file, before the extension. Fields such as {date} also work.");
            }
        });
        controls::separator(ui);
        controls::heading(ui, "Audio format");
        if matrix {
            ui.horizontal_wrapped(|ui| {
                for (i, c) in self.codecs.iter_mut().enumerate() {
                    if controls::check_box(ui, c.label, c.enabled).clicked() {
                        c.enabled = !c.enabled;
                        if c.enabled {
                            self.primary = i;
                        }
                    }
                }
            });
        }
        row(ui, if matrix { "Settings for" } else { "Format" }, |ui, width| {
            let shown = if !matrix && self.auto { "From the file name" } else { self.codecs[self.primary].label };
            if let Some(chosen) = combo(ui, "Format", shown, width, |ui| {
                if !matrix && item(ui, "From the file name", self.auto) {
                    return Some(None);
                }
                self.codecs.iter().enumerate().find_map(|(i, c)| item(ui, c.label, c.label == shown).then_some(Some(i)))
            }) {
                self.auto = chosen.is_none();
                if let Some(index) = chosen {
                    self.primary = index;
                    if !matrix {
                        self.compact();
                    }
                } else {
                    self.follow_extension();
                }
            }
        });
        let c = &mut self.codecs[self.primary];
        c.controls(ui);
        ui.horizontal_wrapped(|ui| {
            check(ui, "Normalize", &mut self.normalize).on_hover_text("Normalize each file separately to −0.3 dBFS.");
            if c.pcm() && c.depth > 0 {
                check(ui, "Dither", &mut c.dither).on_hover_text("Seeded triangular dither for integer PCM.");
            }
            check(ui, "Mono", &mut self.mono);
        });
        let details = if c.pcm() {
            format!(", {}", DEPTHS[c.depth].0)
        } else if c.ext == "mp3" {
            format!(", {}", MP3[c.bitrate].0)
        } else {
            String::new()
        };
        controls::note(ui, &format!("{} at {} Hz{details}", c.ext.to_uppercase(), c.rate));
        browse
    }

    pub fn processing(&mut self, ui: &mut Ui, stems: bool) {
        controls::separator(ui);
        controls::heading(ui, "Rendering");
        row(ui, "End behavior", |ui, width| {
            if let Some(mode) = combo(ui, "End behavior", TAILS[self.tail_mode].0, width, |ui| {
                TAILS.iter().enumerate().find_map(|(i, (text, _))| item(ui, text, i == self.tail_mode).then_some(i))
            }) {
                self.tail_mode = mode;
            }
        });
        if self.tail_mode > 0 {
            row(ui, "Tail in beats", |ui, width| {
                field(ui, "Tail in beats", &mut self.tail, width);
            });
            let hint = match self.tail_mode {
                1 => "Keep playing the arrangement.",
                2 => "Let effects ring without starting new notes.",
                _ => "Fold the decay into the start of the loop.",
            };
            controls::note(ui, hint);
        }
        if stems {
            ui.horizontal_wrapped(|ui| {
                check(ui, "Include returns", &mut self.returns);
                check(ui, "Main effects", &mut self.main_fx);
            });
            controls::note(ui, "Main always keeps its full chain.");
            if self.normalize || self.main_fx {
                controls::note(ui, "Separate compression or normalization");
                controls::note(ui, "can prevent stems from summing to Main.");
            }
        }
    }

    fn tail(&self) -> Result<f64, String> {
        if self.tail_mode == 0 {
            return Ok(0.0);
        }
        self.tail
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| "Enter a positive tail in beats.".into())
    }

    pub fn extra(&self) -> f64 {
        if self.tail_mode == 3 { 0.0 } else { self.tail().unwrap_or_default() }
    }

    fn enabled(&self, matrix: bool) -> impl Iterator<Item = &Codec> {
        self.codecs
            .iter()
            .enumerate()
            .filter(move |(i, c)| if matrix { c.enabled } else { *i == self.primary })
            .map(|(_, c)| c)
    }
    pub fn count(&self, matrix: bool) -> usize {
        self.enabled(matrix).count()
    }
    pub fn bytes_per_second(&self, matrix: bool) -> f64 {
        self.enabled(matrix).map(|c| c.bytes_per_second(self.mono)).sum()
    }

    pub fn settings(&self, matrix: bool) -> Result<Value, String> {
        if self.folder.trim().is_empty() {
            return Err("Choose an export folder.".into());
        }
        let pattern = if matrix {
            &self.pattern
        } else {
            let ext = self.codecs[self.primary].ext;
            let file = self.file.trim();
            match file.rsplit_once('.') {
                Some((name, e)) if e.eq_ignore_ascii_case(ext) => name,
                Some(_) if self.auto => return Err("Use .wav, .flac, .ogg or .mp3.".into()),
                _ => file,
            }
        };
        let formats: Vec<_> = self.enabled(matrix).map(Codec::settings).collect();
        let mut settings = json!({"pattern":pattern,"formats":formats,"mono":self.mono,"normalize":self.normalize,
            "returns":self.returns,"mainFx":self.main_fx,"tailMode":TAILS[self.tail_mode].1,"tail":self.tail()?});
        for (key, value) in [("prefix", &self.prefix), ("suffix", &self.suffix)] {
            if !value.is_empty() {
                settings[key] = json!(value);
            }
        }
        Ok(settings)
    }
}

fn check(ui: &mut Ui, name: &str, on: &mut bool) -> egui::Response {
    let r = controls::check_box(ui, name, *on);
    if r.clicked() {
        *on = !*on;
    }
    r
}

fn row(ui: &mut Ui, label: &str, show: impl FnOnce(&mut Ui, f32)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(72.0, theme::ROW), Sense::hover());
        widgets::text_in(
            ui.painter(),
            r,
            Align2::LEFT_CENTER,
            label,
            theme::ui_font(theme::TEXT_SMALL),
            crate::kit::element::caption_ink(),
        );
        let width = (ui.available_width() - 5.0).max(70.0);
        show(ui, width);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_setting_per_encoder_and_dither_only_for_reduced_pcm() {
        let mut output = Output::new(Path::new("/mixes/Song.wav"), 96000);
        for c in &mut output.codecs {
            c.enabled = true;
        }
        let v = output.settings(true).unwrap();
        assert_eq!(
            v["formats"],
            json!([
                {"format":"wav","sampleRate":96000,"bitDepth":"32f"},
                {"format":"flac","sampleRate":96000,"bitDepth":"24","dither":true},
                {"format":"ogg","sampleRate":96000},
                {"format":"mp3","sampleRate":48000,"mp3Rate":"320"}
            ])
        );
        output.codecs[0].depth = 2;
        output.codecs[0].dither = false;
        output.codecs[3].bitrate = 5;
        let v = output.settings(true).unwrap();
        assert_eq!(v["formats"][0]["dither"], false);
        assert_eq!(v["formats"][0]["bitDepth"], "16");
        assert_eq!(v["formats"][3]["mp3Rate"], "v2");
        assert_eq!(Output::from_queue(&json!({"path":"/mixes","matrix":v})).settings(true).unwrap(), v);
    }

    #[test]
    fn the_file_picker_swaps_formats_without_resetting_the_other_encoders() {
        let mut out = Output::new(Path::new("/mixes/song.WAV"), 48000);
        out.pick(Path::new("/other/title.FLAC"), false);
        assert_eq!(out.settings(false).unwrap()["formats"][0]["bitDepth"], "24");
        assert_eq!(out.file, "title.FLAC");
        out.pick(Path::new("/other/title.ogg"), false);
        assert_eq!(out.settings(false).unwrap()["formats"][0], json!({"format":"ogg","sampleRate":48000}));
        out.pick(Path::new("/other/title.mp3"), false);
        assert_eq!(out.settings(false).unwrap()["formats"][0]["mp3Rate"], "320");
        out.pick(Path::new("/other/title.wav"), false);
        assert_eq!(out.settings(false).unwrap()["formats"][0]["bitDepth"], "32f");
    }
}
