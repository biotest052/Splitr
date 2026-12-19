use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::path::Path;
use tokio::process::Command;

#[derive(Debug, Deserialize)]
pub struct AudioInfo {
    pub sample_rate: String,
    pub channels: u16,
    pub codec_name: String,
    pub duration: Option<String>,
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<AudioInfo>,
    format: Container,
}

#[derive(Deserialize)]
struct Container {
    duration: Option<String>,
}

pub async fn inspect(path: &Path) -> Result<AudioInfo> {
    ensure!(path.is_file(), "Choose a regular audio file");
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name,sample_rate,channels,duration:format=duration",
            "-of",
            "json",
            "-i",
        ])
        .arg(path)
        .kill_on_drop(true)
        .output()
        .await
        .context("Install FFmpeg to inspect audio files")?;
    ensure!(output.status.success(), "This audio file could not be read");
    let probe: Probe = serde_json::from_slice(&output.stdout)?;
    let mut stream = probe
        .streams
        .into_iter()
        .next()
        .context("No audio track found")?;
    stream.duration = stream.duration.or(probe.format.duration);
    Ok(stream)
}
