use crate::{
    audio,
    models::Model,
    settings::{Format, Settings, Stems},
    tools, worker,
};
use anyhow::{Context, Result};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
};
use tokio::{io::AsyncReadExt, sync::oneshot};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Preparing,
    Separating,
    ProcessingChunks(u8),
    WritingOutput,
    RetryingOnCpu,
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
        model
            .verify_installation()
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
        if let Some(duration) = metadata
            .duration
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
        {
            let available =
                free_space(output).context("Could not check free space in the output folder")?;
            let streams = if model.is_demucs() { 6.0 } else { 4.0 };
            let estimated = (duration * 44100.0 * 2.0 * 4.0 * streams).ceil() as u64;
            anyhow::ensure!(
                available >= estimated,
                "There is insufficient free space in the output folder"
            );
        }
        let checkpoint_directory = model.directory()?;
        let executable = worker::executable()?;
        let worker = Worker {
            executable: executable.as_os_str(),
            input: &input,
            filename: &model.filename,
            checkpoint_directory: &checkpoint_directory,
            format: "wav",
            demucs: model.is_demucs(),
            single_stem: (settings.stems == Stems::Vocals
                && (model.is_demucs() || !model.is_worker_model()))
            .then_some("Vocals")
            .or_else(|| {
                (settings.stems == Stems::Instrumental && !model.is_worker_model())
                    .then_some("Instrumental")
            }),
        };
        let staging = worker.run(output, &mut report_stage).await?;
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
        let suffix = staging
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(".splitr-work-"))
            .context("Could not name the output folder")?;
        let destination = output.join(format!("{title} - Stems - {suffix}"));
        let pending = staging.path().join("export");
        fs::create_dir(&pending)?;
        report_stage(Stage::WritingOutput);
        let mut names = Vec::new();
        for &stem in settings.stems.labels() {
            let inputs = if model.is_demucs() && stem == "Instrumental" {
                &["Bass", "Drums", "Other"][..]
            } else {
                std::slice::from_ref(&stem)
            };
            let name = format!("{stem}.{}", settings.format.extension());
            encode_stem(
                staging.path(),
                inputs,
                &pending.join(&name),
                settings.format,
            )
            .await?;
            names.push(name);
        }
        report_stage(Stage::CheckingOutput);
        for name in &names {
            audio::inspect(&pending.join(name))
                .await
                .context("A generated stem is unreadable")?;
        }
        anyhow::ensure!(!destination.exists(), "The export folder already exists");
        fs::rename(pending, &destination).context("Could not publish the exported stems")?;
        Ok(names.iter().map(|name| destination.join(name)).collect())
    };
    tokio::select! {
        biased;
        _ = &mut cancel => anyhow::bail!("Cancelled"),
        result = backend => result,
    }
}

async fn encode_stem(
    directory: &Path,
    stems: &[&str],
    output: &Path,
    format: Format,
) -> Result<()> {
    let mut ffmpeg = tools::command("ffmpeg");
    ffmpeg.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    for stem in stems {
        ffmpeg.arg("-i").arg(directory.join(format!("{stem}.wav")));
    }
    if stems.len() > 1 {
        ffmpeg.args([
            "-filter_complex",
            "amix=inputs=3:normalize=0:dropout_transition=0",
        ]);
    }
    ffmpeg.args([
        "-c:a",
        match format {
            Format::Wav => "pcm_s16le",
            Format::Flac => "flac",
        },
    ]);
    let result = ffmpeg
        .arg(output)
        .kill_on_drop(true)
        .output()
        .await
        .context("Could not start FFmpeg for stem export")?;
    anyhow::ensure!(
        result.status.success(),
        "Stem export failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

#[cfg(unix)]
fn free_space(directory: &Path) -> std::io::Result<u64> {
    let space = rustix::fs::statvfs(directory)?;
    Ok(space.f_bavail.saturating_mul(space.f_frsize))
}

#[cfg(windows)]
fn free_space(directory: &Path) -> std::io::Result<u64> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut path = directory
        .canonicalize()?
        .as_os_str()
        .encode_wide()
        .collect::<Vec<_>>();
    if path.last() != Some(&(b'\\' as u16)) {
        path.push(b'\\' as u16);
    }
    path.push(0);
    let mut available = 0;
    let success =
        unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, null_mut(), null_mut()) };
    if success == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(available)
}

struct Worker<'a> {
    executable: &'a OsStr,
    input: &'a Path,
    filename: &'a str,
    checkpoint_directory: &'a Path,
    format: &'a str,
    demucs: bool,
    single_stem: Option<&'a str>,
}

impl Worker<'_> {
    async fn run(
        &self,
        output: &Path,
        report_stage: &mut impl FnMut(Stage),
    ) -> Result<tempfile::TempDir> {
        report_stage(Stage::Separating);
        let (staging, status, diagnostics) = self.attempt(output, false, report_stage).await?;
        if status.success() {
            return Ok(staging);
        }
        if !is_cuda_failure(&diagnostics) {
            anyhow::bail!(
                "The inference worker failed ({status}). {}",
                diagnostic_tail(&diagnostics)
            );
        }

        drop(staging);
        report_stage(Stage::RetryingOnCpu);
        let (staging, cpu_status, cpu_diagnostics) =
            self.attempt(output, true, report_stage).await?;
        anyhow::ensure!(
            cpu_status.success(),
            "GPU inference failed ({status}). {}\nCPU retry failed ({cpu_status}). {}",
            diagnostic_tail(&diagnostics),
            diagnostic_tail(&cpu_diagnostics),
        );
        Ok(staging)
    }

    async fn attempt(
        &self,
        output: &Path,
        cpu_only: bool,
        report_stage: &mut impl FnMut(Stage),
    ) -> Result<(tempfile::TempDir, ExitStatus, String)> {
        let staging = tempfile::Builder::new()
            .prefix(".splitr-work-")
            .tempdir_in(output)?;
        let mut command = tools::command_path(self.executable);
        if let Some(cache) = dirs::cache_dir() {
            command.env("NUMBA_CACHE_DIR", cache.join("splitr/numba"));
        }
        if cpu_only {
            command.env("CUDA_VISIBLE_DEVICES", "-1");
        }
        if let Some(stem) = self.single_stem {
            command.args(["--single_stem", stem]);
        }
        let names = if self.demucs {
            r#"{"Vocals":"Vocals","Bass":"Bass","Drums":"Drums","Other":"Other"}"#
        } else {
            r#"{"Vocals":"Vocals","Instrumental":"Instrumental","Other":"Instrumental"}"#
        };
        let mut child = command
            .arg(self.input)
            .args(["--model_filename", self.filename, "--model_file_dir"])
            .arg(self.checkpoint_directory)
            .args(["--output_format", self.format, "--output_dir"])
            .arg(staging.path())
            .args(["--custom_output_names", names])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("Install Audio Separator and make audio-separator available on PATH")?;
        let mut stderr = child
            .stderr
            .take()
            .context("Could not read the separation worker status")?;
        let mut buffer = [0; 4096];
        let mut diagnostics = Vec::new();
        let mut line = Vec::new();
        let mut previous = None;
        loop {
            let count = stderr.read(&mut buffer).await?;
            if count == 0 {
                break;
            }
            diagnostics.extend_from_slice(&buffer[..count]);
            if diagnostics.len() > 32768 {
                diagnostics.drain(..diagnostics.len() - 32768);
            }
            for &byte in &buffer[..count] {
                if matches!(byte, b'\r' | b'\n') {
                    if let Some(update) = worker_progress(&line)
                        && previous != Some(update)
                    {
                        report_stage(update);
                        previous = Some(update);
                    }
                    line.clear();
                } else if line.len() < 4096 {
                    line.push(byte);
                }
            }
        }
        if let Some(update) = worker_progress(&line)
            && previous != Some(update)
        {
            report_stage(update);
        }
        let status = child.wait().await?;
        Ok((
            staging,
            status,
            String::from_utf8_lossy(&diagnostics).into_owned(),
        ))
    }
}

fn worker_progress(line: &[u8]) -> Option<Stage> {
    let line = std::str::from_utf8(line).ok()?.trim();
    if line.contains("Saving Vocals stem") || line.contains("Saving Instrumental stem") {
        return Some(Stage::WritingOutput);
    }
    let (percent, _) = line.split_once("%|")?;
    let percent: u8 = percent.trim().parse().ok()?;
    (percent <= 100).then_some(Stage::ProcessingChunks(percent))
}

fn is_cuda_failure(diagnostics: &str) -> bool {
    diagnostics.lines().any(|line| {
        let line = line.to_ascii_lowercase();
        if [
            "cuda error",
            "cuda failure",
            "cuda out of memory",
            "torch.cuda.outofmemoryerror",
            "cudaexecutionprovider not available",
            "cuda driver version is insufficient",
            "failed to initialize cuda",
            "failed to create cuda",
            "no cuda gpus are available",
            "found no nvidia driver",
            "no kernel image is available for execution on the device",
            "cudnn_status_",
            "cublas_status_",
            "libonnxruntime_providers_cuda",
        ]
        .iter()
        .any(|message| line.contains(message))
        {
            return true;
        }
        line.contains("cuda")
            && (line.contains("failed to load") || line.contains("not compatible"))
    })
}

fn diagnostic_tail(diagnostics: &str) -> &str {
    let start = diagnostics.len().saturating_sub(2000);
    &diagnostics[diagnostics.ceil_char_boundary(start)..]
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn stub(directory: &Path, body: &str) -> PathBuf {
        let path = directory.join("worker");
        fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[tokio::test]
    async fn ffmpeg_exports_pcm16_and_combines_demucs_instrumental() {
        let directory = tempfile::tempdir().unwrap();
        for stem in ["Bass", "Drums", "Other"] {
            let status = tools::command("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=0.25",
                    "-ac",
                    "2",
                    "-c:a",
                    "pcm_s32le",
                ])
                .arg(directory.path().join(format!("{stem}.wav")))
                .status()
                .await
                .unwrap();
            assert!(status.success());
        }
        let output = directory.path().join("Instrumental.wav");
        encode_stem(
            directory.path(),
            &["Bass", "Drums", "Other"],
            &output,
            Format::Wav,
        )
        .await
        .unwrap();
        let info = audio::inspect(&output).await.unwrap();
        assert_eq!(info.codec_name, "pcm_s16le");
        assert_eq!(info.channels, 2);
        assert_eq!(info.sample_rate, "44100");
        assert_eq!(info.duration.as_deref(), Some("0.250000"));
        assert!(
            fs::metadata(output).unwrap().len()
                < fs::metadata(directory.path().join("Bass.wav"))
                    .unwrap()
                    .len()
        );
    }

    #[tokio::test]
    async fn worker_reports_carriage_return_progress_and_export() {
        let directory = tempfile::tempdir().unwrap();
        let executable = stub(
            directory.path(),
            r#"printf '\r 20%%| first chunk\r 20%%| repeated\r 73%%| later chunk\nSaving Vocals stem to a file\n' >&2"#,
        );
        let worker = Worker {
            executable: executable.as_os_str(),
            input: directory.path(),
            filename: "model.onnx",
            checkpoint_directory: directory.path(),
            format: "wav",
            demucs: false,
            single_stem: None,
        };
        let mut stages = Vec::new();
        worker
            .run(directory.path(), &mut |stage| stages.push(stage))
            .await
            .unwrap();
        assert!(matches!(
            stages.as_slice(),
            [
                Stage::Separating,
                Stage::ProcessingChunks(20),
                Stage::ProcessingChunks(73),
                Stage::WritingOutput
            ]
        ));
    }

    #[tokio::test]
    async fn cuda_failure_retries_once_in_clean_cpu_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let executable = stub(
            directory.path(),
            r#"
attempts="$1"
while [ "$#" -gt 1 ] && [ "$1" != "--output_dir" ]; do shift; done
output="$2"
if [ ! -e "$attempts" ]; then
    echo first > "$attempts"
    touch "$output/partial.wav"
    echo "RuntimeError: CUDA out of memory" >&2
    exit 1
fi
echo retry >> "$attempts"
[ "$CUDA_VISIBLE_DEVICES" = "-1" ] || exit 2
[ ! -e "$output/partial.wav" ] || exit 3
touch "$output/Vocals.wav"
"#,
        );
        let attempts = directory.path().join("attempts");
        let worker = Worker {
            executable: executable.as_os_str(),
            input: &attempts,
            filename: "model.onnx",
            checkpoint_directory: directory.path(),
            format: "wav",
            demucs: false,
            single_stem: None,
        };
        let mut stages = Vec::new();
        let result = worker
            .run(directory.path(), &mut |stage| stages.push(stage))
            .await
            .unwrap();
        assert!(result.path().join("Vocals.wav").is_file());
        assert_eq!(fs::read_to_string(attempts).unwrap(), "first\nretry\n");
        assert!(matches!(
            stages.as_slice(),
            [Stage::Separating, Stage::RetryingOnCpu]
        ));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 3);
    }

    #[tokio::test]
    async fn ordinary_worker_failure_does_not_retry() {
        let directory = tempfile::tempdir().unwrap();
        let executable = stub(
            directory.path(),
            r#"
echo "Input audio could not be decoded" >&2
exit 1
"#,
        );
        let worker = Worker {
            executable: executable.as_os_str(),
            input: directory.path(),
            filename: "model.onnx",
            checkpoint_directory: directory.path(),
            format: "wav",
            demucs: false,
            single_stem: None,
        };
        let mut stages = Vec::new();
        let error = worker
            .run(directory.path(), &mut |stage| stages.push(stage))
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Input audio could not be decoded")
        );
        assert!(matches!(stages.as_slice(), [Stage::Separating]));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
