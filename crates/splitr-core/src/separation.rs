use crate::{
    audio,
    models::{Model, model_directory},
    settings::Settings,
    tools, worker,
};
use anyhow::{Context, Result};
use std::{
    ffi::OsStr,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
};
use tokio::sync::oneshot;

#[derive(Clone, Copy)]
pub enum Stage {
    Preparing,
    Separating,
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
        if let Some(duration) = metadata
            .duration
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
        {
            let available =
                free_space(output).context("Could not check free space in the output folder")?;
            let estimated = (duration * 44100.0 * 2.0 * 4.0 * 4.0).ceil() as u64;
            anyhow::ensure!(
                available >= estimated,
                "There is insufficient free space in the output folder"
            );
        }
        let format = settings.format.extension();
        let checkpoint_directory = model_directory()?;
        let executable = worker::executable()?;
        let worker = Worker {
            executable: executable.as_os_str(),
            input: &input,
            filename: &model.filename,
            checkpoint_directory: &checkpoint_directory,
            format,
        };
        let staging = worker.run(output, &mut report_stage).await?;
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
}

impl Worker<'_> {
    async fn run(
        &self,
        output: &Path,
        report_stage: &mut impl FnMut(Stage),
    ) -> Result<tempfile::TempDir> {
        report_stage(Stage::Separating);
        let (staging, status, diagnostics) = self.attempt(output, false).await?;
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
        let (staging, cpu_status, cpu_diagnostics) = self.attempt(output, true).await?;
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
    ) -> Result<(tempfile::TempDir, ExitStatus, String)> {
        let staging = tempfile::Builder::new()
            .prefix(".splitr-work-")
            .tempdir_in(output)?;
        let mut log = tempfile::tempfile()?;
        let mut command = tools::command_path(self.executable);
        if cpu_only {
            command.env("CUDA_VISIBLE_DEVICES", "-1");
        }
        let status = command
            .arg(self.input)
            .args(["--model_filename", self.filename, "--model_file_dir"])
            .arg(self.checkpoint_directory)
            .args(["--output_format", self.format, "--output_dir"])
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
            .context("Install Audio Separator and make audio-separator available on PATH")?;
        let mut diagnostics = Vec::new();
        if !status.success() {
            let length = log.metadata()?.len();
            log.seek(SeekFrom::Start(length.saturating_sub(32768)))?;
            log.read_to_end(&mut diagnostics)?;
        }
        Ok((
            staging,
            status,
            String::from_utf8_lossy(&diagnostics).into_owned(),
        ))
    }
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
