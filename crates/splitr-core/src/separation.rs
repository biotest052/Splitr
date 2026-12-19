use crate::{
    audio,
    models::{Model, model_directory},
    settings::Settings,
};
use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{process::Command, sync::oneshot};

#[derive(Clone, Copy)]
pub enum Stage {
    Preparing,
    Separating,
    CheckingOutput,
}

pub async fn separate(
    input: &Path,
    model: &Model,
    settings: &Settings,
    mut cancel: oneshot::Receiver<()>,
    mut report_stage: impl FnMut(Stage),
) -> Result<Vec<PathBuf>> {
    let backend = async {
        report_stage(Stage::Preparing);
        let checkpoint = model.path()?;
        model
            .verify(&checkpoint)
            .context("Install a verified checkpoint in Models")?;
        let input = input
            .canonicalize()
            .context("Input audio is no longer available")?;
        let metadata = audio::inspect(&input).await?;
        let output = settings
            .output
            .as_deref()
            .or_else(|| input.parent())
            .context("Choose an output folder")?;
        fs::create_dir_all(output)?;
        #[cfg(unix)]
        if let Some(duration) = metadata
            .duration
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
        {
            let space = rustix::fs::statvfs(output)
                .context("Could not check free space in the output folder")?;
            let available = space.f_bavail.saturating_mul(space.f_frsize);
            let estimated = (duration * 44100.0 * 2.0 * 4.0 * 4.0).ceil() as u64;
            anyhow::ensure!(
                available >= estimated,
                "There is insufficient free space in the output folder"
            );
        }
        let staging = tempfile::Builder::new()
            .prefix(".splitr-work-")
            .tempdir_in(output)?;
        let format = settings.format.extension();
        let log = tempfile::tempfile()?;
        report_stage(Stage::Separating);
        let status = Command::new("audio-separator")
            .arg(&input)
            .args(["--model_filename", &model.filename, "--model_file_dir"])
            .arg(model_directory()?)
            .args(["--output_format", format, "--output_dir"])
            .arg(staging.path())
            .args([
                "--custom_output_names",
                r#"{"Vocals":"Vocals","Instrumental":"Instrumental"}"#,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log.try_clone()?)
            .kill_on_drop(true)
            .status()
            .await
            .context("Install the audio-separator CPU worker and make it available on PATH")?;
        if !status.success() {
            use std::io::{Read, Seek, SeekFrom};
            let mut log = log;
            let length = log.metadata()?.len();
            log.seek(SeekFrom::Start(length.saturating_sub(2000)))?;
            let mut tail = Vec::new();
            log.read_to_end(&mut tail)?;
            anyhow::bail!(
                "The inference worker failed ({status}). {}",
                String::from_utf8_lossy(&tail)
            );
        }
        report_stage(Stage::CheckingOutput);
        let names = [format!("Vocals.{format}"), format!("Instrumental.{format}")];
        for name in &names {
            audio::inspect(&staging.path().join(name))
                .await
                .context("A generated stem is missing or unreadable")?;
        }
        let title = input
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Audio")
            .chars()
            .scan(0, |bytes, character| {
                *bytes += character.len_utf8();
                (*bytes <= 140).then_some(character)
            })
            .collect::<String>();
        let destination = tempfile::Builder::new()
            .prefix(&format!("{title} - Stems - "))
            .rand_bytes(6)
            .tempdir_in(output)?;
        for name in &names {
            fs::rename(staging.path().join(name), destination.path().join(name))?;
        }
        let destination = destination.keep();
        Ok(names.iter().map(|name| destination.join(name)).collect())
    };
    tokio::select! {
        biased;
        _ = &mut cancel => anyhow::bail!("Cancelled"),
        result = backend => result,
    }
}
