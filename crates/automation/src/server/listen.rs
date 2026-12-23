// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Audio leaves the attached server only through this tool.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::sync::Weak;

#[derive(Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListenParams {
    pub project: Option<u32>,
    /// Read the active player's recent stereo main output without starting a render.
    pub recent: Option<bool>,
    /// End this many seconds before the latest captured frame (recent mode only).
    pub before: Option<f64>,
    /// Track or group id or name.
    pub track: Option<Value>,
    /// Isolate one arrangement or launcher clip by id or name.
    pub clip: Option<Value>,
    /// Raw audio file inside a read root.
    pub sample: Option<String>,
    /// External reference file inside a read root.
    pub reference: Option<String>,
    pub start: Option<f64>,
    pub seconds: Option<f64>,
}

const DENIED: &str = "Enable Share audio over MCP in Settings > Agents to allow audio responses";

pub(super) async fn prepare(
    app: &AppHost,
    target: Option<u32>,
    params: Value,
    grant: Option<Weak<()>>,
) -> Result<(suhina_session::ExportData, Value), String> {
    let mut request = ExportRequest { target: target.map(ProjectId), params, pending: None };
    app.poll(move |projects, cancelled| {
        if cancelled || grant.as_ref().is_some_and(|g| g.strong_count() == 0) {
            request.cancel(projects);
            return Some(Err("audio request cancelled".into()));
        }
        let Some(id) = request.target.or_else(|| projects.active()) else {
            return Some(Err("no project is open".into()));
        };
        request.target = Some(id);
        let workspace = Files::PerProject.workspace(projects, Some(id));
        let params = match confine(&workspace, "audio.analyze", request.params.clone(), None) {
            Ok(params) => params,
            Err(e) => {
                request.cancel(projects);
                return Some(Err(e));
            }
        };
        match request.gather(projects, id) {
            Ok(None) => None,
            Ok(Some(data)) => Some(Ok((data, params))),
            Err(e) => {
                request.cancel(projects);
                Some(Err(e))
            }
        }
    })
    .await
}

impl SuhinaMcp {
    pub(super) async fn listen(&self, p: ListenParams) -> Result<CallToolResult, String> {
        let Host::App(app) = &self.host else {
            return Err("audio.listen requires an approved desktop connection".into());
        };
        let target = p.project;
        let recent = p.recent.unwrap_or(false);
        let before = p.before.unwrap_or(0.0);
        let seconds = p.seconds.unwrap_or(suhina_session::excerpt::MAX_PREVIEW_SECONDS);
        if recent {
            if p.start.is_some() || p.track.is_some() || p.clip.is_some() || p.sample.is_some() || p.reference.is_some()
            {
                return Err("recent playback only accepts project, seconds and before".into());
            }
            if !(seconds > 0.0 && seconds <= suhina_session::excerpt::MAX_PREVIEW_SECONDS) {
                return Err("request up to four seconds of recent playback".into());
            }
        } else if p.before.is_some() {
            return Err("before requires recent playback".into());
        }
        let mut params = serde_json::to_value(p).map_err(|e| e.to_string())?;
        if let Some(fields) = params.as_object_mut() {
            fields.remove("project");
            fields.remove("recent");
            fields.remove("before");
            fields.retain(|_, v| !v.is_null());
        }
        let (id, grant, playback) = app
            .run(move |projects| {
                let grant = projects.mcp_audio_grant().ok_or(DENIED)?;
                let id = target.map(ProjectId).or_else(|| projects.active()).ok_or("no project is open")?;
                let playback = if recent {
                    let history = projects
                        .recent_playback(id)
                        .ok_or("recent playback requires the active project and an open player")?;
                    Some(history.reader())
                } else {
                    None
                };
                Ok((id, grant, playback))
            })
            .await?;
        let (reply, reader) = if let Some(history) = playback {
            tokio::task::spawn_blocking(move || {
                let (first, rate, samples) = history.read(seconds, before).map_err(String::from)?;
                let frames = (samples.len() / 2) as u64;
                let description = serde_json::json!({
                    "source": {"recent": true, "project": id.0}, "sample_rate": rate,
                    "start": first as f64 / f64::from(rate), "start_frame": first, "end_frame": first + frames,
                    "seconds": frames as f64 / f64::from(rate), "next_start": null,
                    "before": before, "warnings": []
                });
                let reply = encode(suhina_session::excerpt::Preview { rate, samples, description })?;
                Ok::<_, String>((reply, Some(history)))
            })
            .await
            .map_err(|e| format!("preview worker failed: {e}"))??
        } else {
            let (data, params) = prepare(app, Some(id.0), params, Some(grant.clone())).await?;
            let worker = grant.clone();
            let reply = tokio::task::spawn_blocking(move || {
                let preview = suhina_session::excerpt::listen(data, &params, || worker.strong_count() > 0)
                    .map_err(String::from)?;
                encode(preview)
            })
            .await
            .map_err(|e| format!("preview worker failed: {e}"))??;
            (reply, None)
        };
        app.run(move |projects| {
            if projects.get(id).is_none() || (recent && projects.recent_playback(id).is_none()) {
                return Err(DENIED.into());
            }
            Ok(())
        })
        .await?;
        if grant.strong_count() == 0 || reader.is_some_and(|reader| !reader.valid()) {
            return Err(DENIED.into());
        }
        Ok(reply)
    }
}

fn encode(preview: suhina_session::excerpt::Preview) -> Result<CallToolResult, String> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: preview.rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(&mut bytes, spec).map_err(|e| e.to_string())?;
    for sample in preview.samples {
        writer.write_sample((sample.clamp(-1.0, 1.0) * 32768.0).round() as i16).map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())?;
    Ok(CallToolResult::success(vec![
        ContentBlock::text(preview.description.to_string()),
        ContentBlock::audio(STANDARD.encode(bytes.into_inner()), "audio/wav"),
    ]))
}
