use serde::{Deserialize, Serialize};
use std::{collections::HashMap, env, io, process::Command};

const SESSION_PROPERTY: &str = "stationpilot.session";

pub struct AudioSession(String);

impl AudioSession {
    pub fn new() -> Self {
        let session = uuid::Uuid::new_v4().simple().to_string();
        let existing = env::var("PULSE_PROP_OVERRIDE").unwrap_or_default();
        env::set_var(
            "PULSE_PROP_OVERRIDE",
            format!("{existing} application.id=org.stationpilot.workstation {SESSION_PROPERTY}={session}")
                .trim(),
        );
        Self(session)
    }
}

#[derive(Deserialize)]
struct PlaybackStream {
    index: u32,
    mute: bool,
    properties: HashMap<String, String>,
}

#[derive(Serialize)]
pub struct OutputMove {
    streams: usize,
    moved: usize,
    muted: bool,
}

fn pactl(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("pactl").args(args).output().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "Install pulseaudio-utils to manage Linux playback streams from Station Pilot.".into()
        } else {
            error.to_string()
        }
    })?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(output.stdout)
}

#[tauri::command]
pub async fn use_linux_default(session: tauri::State<'_, AudioSession>) -> Result<OutputMove, String> {
    let marker = session.0.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<OutputMove, String> {
        let response = pactl(&["--format=json", "list", "sink-inputs"])
            .map_err(|error| format!("Could not open the Linux sound server. {error}"))?;
        let streams: Vec<PlaybackStream> = serde_json::from_slice(&response)
            .map_err(|_| "Could not read Linux playback streams.".to_string())?;
        let mut status = OutputMove { streams: 0, moved: 0, muted: false };
        for stream in streams {
            if stream.properties.get(SESSION_PROPERTY) != Some(&marker) {
                continue;
            }
            status.streams += 1;
            status.muted |= stream.mute;
            if pactl(&["move-sink-input", &stream.index.to_string(), "@DEFAULT_SINK@"]).is_ok() {
                status.moved += 1;
            }
        }
        Ok(status)
    })
    .await
    .map_err(|error| error.to_string())?
}
