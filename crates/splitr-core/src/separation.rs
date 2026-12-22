use crate::{
    audio,
    ensemble::{self, Algorithm},
    models::Model,
    settings::{Format, Preset, Settings, Stems, Tuning},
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
    /// Starting the worker for the model at this index.
    Separating(usize),
    ProcessingChunks(u8),
    RetryingOnCpu,
    WritingOutput,
    CheckingOutput,
}

pub struct Request<'a> {
    pub input: &'a Path,
    /// More than one model is an ensemble: their stems are averaged.
    pub models: &'a [Model],
    pub settings: &'a Settings,
    /// Only separate this many seconds starting here.
    pub excerpt: Option<(f64, f64)>,
}

pub struct Separated {
    pub files: Vec<PathBuf>,
    pub labels: Vec<String>,
    /// Largest resident memory the worker reached, where it can be measured.
    pub peak_memory: Option<u64>,
}

/// Stems that a request will export.
fn requested_stems(models: &[Model], stems: Stems) -> Result<Vec<&'static str>> {
    let first = models.first().context("Choose a model")?;
    Ok(match stems {
        Stems::Vocals => vec!["Vocals"],
        Stems::Instrumental => vec!["Instrumental"],
        Stems::Both => vec!["Vocals", "Instrumental"],
        Stems::All => {
            anyhow::ensure!(
                models.iter().all(|model| model.stems() == first.stems()),
                "To export every stem, combine only models with the same stems"
            );
            first.stems().to_vec()
        }
    })
}

/// The stem file name from the user's template, safe to use as one path component.
fn file_name(template: &str, song: &str, stem: &str, model: &str) -> String {
    let mut name: String = template
        .replace("{song}", song)
        .replace("{stem}", stem)
        .replace("{model}", model)
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    name = shorten(name.trim().trim_start_matches('.'), 180);
    // Every stem needs its own file.
    if !template.contains("{stem}") {
        name = if name.is_empty() {
            stem.into()
        } else {
            format!("{name} - {stem}")
        };
    }
    name
}

fn shorten(text: &str, bytes: usize) -> String {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

pub async fn separate(
    request: Request<'_>,
    mut cancel: oneshot::Receiver<()>,
    mut report_stage: impl FnMut(Stage),
) -> Result<Separated> {
    let backend = async {
        let Request {
            input,
            models,
            settings,
            excerpt,
        } = request;
        report_stage(Stage::Preparing);
        let stems = requested_stems(models, settings.stems)?;
        for model in models {
            model
                .verify_installation()
                .context("Install a verified checkpoint in Settings")?;
        }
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
        if let Some(duration) = metadata.seconds() {
            let available =
                free_space(output).context("Could not check free space in the output folder")?;
            // stems on disk at once, per model
            let streams: usize = models.iter().map(|m| m.stems().len() + 2).sum();
            let estimated = (duration * 44100.0 * 2.0 * 4.0 * streams as f64).ceil() as u64;
            anyhow::ensure!(
                available >= estimated,
                "There is insufficient free space in the output folder"
            );
        }
        let scratch = tempfile::Builder::new()
            .prefix(".splitr-work-")
            .tempdir_in(output)?;
        // The worker writes stems at the input's bit depth, so raise it first.
        let source = if excerpt.is_some() || settings.format.is_high_resolution() {
            let prepared = scratch.path().join("source.wav");
            let mut ffmpeg = quiet_ffmpeg();
            if let Some((start, length)) = excerpt {
                ffmpeg.args(["-ss", &start.to_string(), "-t", &length.to_string()]);
            }
            ffmpeg
                .arg("-i")
                .arg(&input)
                .args(["-map", "0:a:0", "-c:a"])
                .arg(if settings.format.is_high_resolution() {
                    "pcm_f32le"
                } else {
                    "pcm_s16le"
                })
                .arg(&prepared);
            run_ffmpeg(ffmpeg).await?;
            prepared
        } else {
            input.clone()
        };
        let executable = worker::executable()?;
        let mut produced = Vec::new();
        let mut peak_memory = None;
        for (index, model) in models.iter().enumerate() {
            report_stage(Stage::Separating(index));
            let checkpoint_directory = model.directory()?;
            let single = models.len() == 1 && (model.is_demucs() || !model.is_worker_model());
            let mut arguments = worker_arguments(
                model,
                settings.preset,
                &settings.tuning.resolved(model.recommended.as_ref()),
            );
            if settings.format.is_high_resolution() {
                arguments.push("--use_soundfile".into());
            }
            let worker = Worker {
                executable: executable.as_os_str(),
                input: &source,
                filename: &model.filename,
                checkpoint_directory: &checkpoint_directory,
                format: "wav",
                stems: model.stems(),
                single_stem: match settings.stems {
                    Stems::Vocals if single => Some("Vocals"),
                    Stems::Instrumental if single && !model.is_demucs() => Some("Instrumental"),
                    _ => None,
                },
                arguments,
            };
            let finished = worker.run(scratch.path(), &mut report_stage).await?;
            peak_memory = peak_memory.max(finished.peak_memory);
            produced.push((finished.directory, model));
        }

        let song = shorten(
            input
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("Audio"),
            140,
        );
        let model_name = models
            .iter()
            .map(|model| model.name.as_str())
            .collect::<Vec<_>>()
            .join(" + ");
        let suffix = scratch
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(".splitr-work-"))
            .context("Could not name the output folder")?;
        let destination = output.join(format!("{song} - Stems - {suffix}"));
        let pending = scratch.path().join("export");
        fs::create_dir(&pending)?;
        report_stage(Stage::WritingOutput);
        let mut names = Vec::new();
        for &stem in &stems {
            // For each model, the files that add up to this stem.
            let parts: Vec<Vec<PathBuf>> = produced
                .iter()
                .map(|(directory, model)| {
                    let wanted: Vec<&str> = if stem == "Instrumental" && model.is_demucs() {
                        model
                            .stems()
                            .iter()
                            .copied()
                            .filter(|&s| s != "Vocals")
                            .collect()
                    } else {
                        vec![stem]
                    };
                    wanted
                        .iter()
                        .map(|name| directory.path().join(format!("{name}.wav")))
                        .collect()
                })
                .collect();
            let name = format!(
                "{}.{}",
                file_name(&settings.template, &song, stem, &model_name),
                settings.format.extension()
            );
            let weights: Vec<u32> = produced
                .iter()
                .map(|(_, model)| settings.ensemble.weight(&model.id))
                .collect();
            encode_stem(
                &parts,
                &weights,
                settings.ensemble.algorithm,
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
        Ok(Separated {
            files: names.iter().map(|name| destination.join(name)).collect(),
            labels: stems.iter().map(|&stem| stem.to_owned()).collect(),
            peak_memory,
        })
    };
    tokio::select! {
        biased;
        _ = &mut cancel => anyhow::bail!("Cancelled"),
        result = backend => result,
    }
}

fn preset_arguments(model: &Model, preset: Preset) -> Vec<String> {
    let (flag, value) = match preset {
        Preset::Balanced => return Vec::new(),
        Preset::Fast if model.is_demucs() => ("--demucs_shifts", "1"),
        Preset::Best if model.is_demucs() => ("--demucs_shifts", "5"),
        Preset::Fast if model.filename.ends_with(".onnx") => ("--mdx_overlap", "0.1"),
        Preset::Best if model.filename.ends_with(".onnx") => ("--mdx_overlap", "0.6"),
        Preset::Fast => ("--mdxc_overlap", "2"),
        Preset::Best => ("--mdxc_overlap", "16"),
    };
    vec![flag.into(), value.into()]
}

/// The preset's flag, replaced by any value that was tuned directly.
fn worker_arguments(model: &Model, preset: Preset, tuning: &Tuning) -> Vec<String> {
    let mut pairs: Vec<(String, String)> = preset_arguments(model, preset)
        .chunks(2)
        .map(|pair| (pair[0].clone(), pair[1].clone()))
        .collect();
    let mut switches = Vec::new();
    let mut set = |flag: &str, value: Option<String>| {
        if let Some(value) = value {
            pairs.retain(|(existing, _)| existing != flag);
            pairs.push((flag.to_owned(), value));
        }
    };
    let overlap = tuning.overlap.map(|v| format!("{v:.2}"));
    let segment = tuning.segment_size.map(|v| v.to_string());
    let batch = tuning.batch_size.map(|v| v.to_string());
    if model.is_demucs() {
        set("--demucs_shifts", tuning.shifts.map(|v| v.to_string()));
        set("--demucs_overlap", overlap);
    } else if model.filename.ends_with(".onnx") {
        set("--mdx_segment_size", segment);
        set("--mdx_overlap", overlap);
        set("--mdx_batch_size", batch);
        if tuning.denoise == Some(true) {
            switches.push("--mdx_enable_denoise".to_owned());
        }
    } else {
        // Only an explicit segment size may override the model's own window.
        if segment.is_some() {
            switches.push("--mdxc_override_model_segment_size".to_owned());
        }
        set("--mdxc_segment_size", segment);
        set(
            "--mdxc_overlap",
            tuning.overlap_windows.map(|v| v.to_string()),
        );
        set("--mdxc_batch_size", batch);
    }
    pairs
        .into_iter()
        .flat_map(|(flag, value)| [flag, value])
        .chain(switches)
        .collect()
}

fn quiet_ffmpeg() -> tokio::process::Command {
    let mut ffmpeg = tools::command("ffmpeg");
    ffmpeg.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    ffmpeg
}

async fn run_ffmpeg(mut ffmpeg: tokio::process::Command) -> Result<()> {
    let result = ffmpeg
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

/// Adds the files within each model's group, then merges the groups.
async fn encode_stem(
    parts: &[Vec<PathBuf>],
    weights: &[u32],
    algorithm: Algorithm,
    output: &Path,
    format: Format,
) -> Result<()> {
    if parts.len() > 1 && !algorithm.is_average() {
        return encode_merged(parts, weights, algorithm, output, format).await;
    }
    let mut ffmpeg = quiet_ffmpeg();
    for file in parts.iter().flatten() {
        ffmpeg.arg("-i").arg(file);
    }
    if parts.iter().map(Vec::len).sum::<usize>() > 1 {
        let mut filter = String::new();
        let mut input = 0;
        for (group, files) in parts.iter().enumerate() {
            for _ in files {
                filter += &format!("[{input}:a]");
                input += 1;
            }
            filter += &format!(
                "amix=inputs={}:normalize=0:dropout_transition=0[g{group}];",
                files.len()
            );
        }
        for group in 0..parts.len() {
            filter += &format!("[g{group}]");
        }
        let weights: Vec<String> = weights.iter().map(u32::to_string).collect();
        filter += &format!(
            "amix=inputs={}:weights={}:dropout_transition=0[out]",
            parts.len(),
            weights.join(" ")
        );
        ffmpeg.args(["-filter_complex", &filter, "-map", "[out]"]);
    }
    ffmpeg.args(format.encoder()).arg(output);
    run_ffmpeg(ffmpeg).await
}

/// Decodes every group to float stereo, merges them in memory and encodes the result.
async fn encode_merged(
    parts: &[Vec<PathBuf>],
    weights: &[u32],
    algorithm: Algorithm,
    output: &Path,
    format: Format,
) -> Result<()> {
    let mut decoded = Vec::new();
    for files in parts {
        let mut ffmpeg = quiet_ffmpeg();
        for file in files {
            ffmpeg.arg("-i").arg(file);
        }
        if files.len() > 1 {
            let inputs: String = (0..files.len()).map(|i| format!("[{i}:a]")).collect();
            ffmpeg.args([
                "-filter_complex",
                &format!(
                    "{inputs}amix=inputs={}:normalize=0:dropout_transition=0[out]",
                    files.len()
                ),
                "-map",
                "[out]",
            ]);
        }
        ffmpeg.args(["-f", "f32le", "-ar", "44100", "-ac", "2", "-"]);
        let result = ffmpeg
            .kill_on_drop(true)
            .output()
            .await
            .context("Could not start FFmpeg to read a model's stem")?;
        anyhow::ensure!(
            result.status.success(),
            "Reading a stem failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        decoded.push(
            result
                .stdout
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect::<Vec<f32>>(),
        );
    }
    let merged = tokio::task::spawn_blocking({
        let weights = weights.to_vec();
        move || ensemble::combine(&decoded, &weights, algorithm)
    })
    .await?;
    let raw = output.with_extension("raw");
    fs::write(
        &raw,
        merged
            .iter()
            .flat_map(|value| value.clamp(-1., 1.).to_le_bytes())
            .collect::<Vec<u8>>(),
    )?;
    let mut ffmpeg = quiet_ffmpeg();
    ffmpeg
        .args(["-f", "f32le", "-ar", "44100", "-ac", "2", "-i"])
        .arg(&raw)
        .args(format.encoder())
        .arg(output);
    let result = run_ffmpeg(ffmpeg).await;
    let _ = fs::remove_file(&raw);
    result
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
    stems: &'a [&'a str],
    single_stem: Option<&'a str>,
    arguments: Vec<String>,
}

struct Attempt {
    directory: tempfile::TempDir,
    status: ExitStatus,
    diagnostics: String,
    peak_memory: Option<u64>,
}

/// High-water mark of the process's resident memory (Linux only).
fn resident_peak(process: Option<u32>) -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let status = fs::read_to_string(format!("/proc/{}/status", process?)).ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024)
}

impl Worker<'_> {
    async fn run(&self, output: &Path, report_stage: &mut impl FnMut(Stage)) -> Result<Attempt> {
        let first = self.attempt(output, false, report_stage).await?;
        if first.status.success() {
            return Ok(first);
        }
        let status = first.status;
        let diagnostics = first.diagnostics.clone();
        if !is_cuda_failure(&diagnostics) {
            anyhow::bail!(
                "The inference worker failed ({status}). {}",
                diagnostic_tail(&diagnostics)
            );
        }

        drop(first);
        report_stage(Stage::RetryingOnCpu);
        let second = self.attempt(output, true, report_stage).await?;
        anyhow::ensure!(
            second.status.success(),
            "GPU inference failed ({status}). {}\nCPU retry failed ({}). {}",
            diagnostic_tail(&diagnostics),
            second.status,
            diagnostic_tail(&second.diagnostics),
        );
        Ok(second)
    }

    async fn attempt(
        &self,
        output: &Path,
        cpu_only: bool,
        report_stage: &mut impl FnMut(Stage),
    ) -> Result<Attempt> {
        let staging = tempfile::Builder::new()
            .prefix(".splitr-model-")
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
        command.args(&self.arguments);
        let mut names: Vec<String> = self
            .stems
            .iter()
            .map(|stem| format!("\"{stem}\":\"{stem}\""))
            .collect();
        // Two-stem models may call their second stem "Other".
        if self.stems == ["Vocals", "Instrumental"] {
            names.push("\"Other\":\"Instrumental\"".into());
        }
        let mut child = command
            .arg(self.input)
            .args(["--model_filename", self.filename, "--model_file_dir"])
            .arg(self.checkpoint_directory)
            .args(["--output_format", self.format, "--output_dir"])
            .arg(staging.path())
            .arg("--custom_output_names")
            .arg(format!("{{{}}}", names.join(",")))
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
        let mut peak_memory = None;
        loop {
            let count = stderr.read(&mut buffer).await?;
            if count == 0 {
                break;
            }
            peak_memory = peak_memory.max(resident_peak(child.id()));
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
        Ok(Attempt {
            directory: staging,
            status: child.wait().await?,
            diagnostics: String::from_utf8_lossy(&diagnostics).into_owned(),
            peak_memory,
        })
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
        let group: Vec<PathBuf> = ["Bass", "Drums", "Other"]
            .map(|stem| directory.path().join(format!("{stem}.wav")))
            .into();
        // Two identical "models" average back to one.
        encode_stem(
            &[group.clone(), group],
            &[1, 1],
            Algorithm::Average,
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

    #[test]
    fn tuning_flags_match_the_model_kind() {
        let catalog = crate::models::catalog().unwrap();
        let find = |wanted: fn(&Model) -> bool| catalog.iter().find(|m| wanted(m)).unwrap();
        let tuning = Tuning {
            overlap: Some(0.5),
            overlap_windows: Some(4),
            shifts: Some(3),
            denoise: Some(true),
            ..Tuning::default()
        };
        let run = |model: &Model| worker_arguments(model, Preset::Best, &tuning);
        let mdx = run(find(|m| m.filename.ends_with(".onnx")));
        assert!(mdx.windows(2).any(|p| p == ["--mdx_overlap", "0.50"]));
        assert!(mdx.contains(&"--mdx_enable_denoise".to_owned()));
        // The preset's own overlap is replaced, not repeated.
        assert_eq!(mdx.iter().filter(|a| *a == "--mdx_overlap").count(), 1);
        let demucs = run(find(Model::is_demucs));
        assert!(demucs.windows(2).any(|p| p == ["--demucs_shifts", "3"]));
        let roformer = run(find(|m| !m.is_demucs() && !m.filename.ends_with(".onnx")));
        assert!(roformer.windows(2).any(|p| p == ["--mdxc_overlap", "4"]));
        assert!(
            !roformer
                .iter()
                .any(|a| a.contains("override") || a.starts_with("--mdx_"))
        );
    }

    #[test]
    fn your_tuning_beats_the_models_recommendation() {
        let recommended = Tuning {
            segment_size: Some(512),
            overlap: Some(0.5),
            ..Tuning::default()
        };
        let mine = Tuning {
            overlap: Some(0.1),
            ..Tuning::default()
        };
        let resolved = mine.resolved(Some(&recommended));
        assert_eq!(
            (resolved.segment_size, resolved.overlap),
            (Some(512), Some(0.1))
        );
    }

    #[test]
    fn templates_stay_inside_the_output_folder() {
        assert_eq!(file_name("{stem}", "Song", "Vocals", "M"), "Vocals");
        assert_eq!(
            file_name("../{song}/{stem}", "a:b", "Vocals", "M"),
            "_a_b_Vocals"
        );
        assert_eq!(file_name("{song}", "Song", "Bass", "M"), "Song - Bass");
        assert_eq!(file_name("", "Song", "Bass", "M"), "Bass");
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
            stems: &["Vocals", "Instrumental"],
            single_stem: None,
            arguments: Vec::new(),
        };
        let mut stages = Vec::new();
        worker
            .run(directory.path(), &mut |stage| stages.push(stage))
            .await
            .unwrap();
        assert!(matches!(
            stages.as_slice(),
            [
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
            stems: &["Vocals", "Instrumental"],
            single_stem: None,
            arguments: Vec::new(),
        };
        let mut stages = Vec::new();
        let result = worker
            .run(directory.path(), &mut |stage| stages.push(stage))
            .await
            .unwrap();
        assert!(result.directory.path().join("Vocals.wav").is_file());
        assert_eq!(fs::read_to_string(attempts).unwrap(), "first\nretry\n");
        assert!(matches!(stages.as_slice(), [Stage::RetryingOnCpu]));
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
            stems: &["Vocals", "Instrumental"],
            single_stem: None,
            arguments: Vec::new(),
        };
        let mut stages = Vec::new();
        let error = worker
            .run(directory.path(), &mut |stage| stages.push(stage))
            .await
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("Input audio could not be decoded")
        );
        assert!(stages.is_empty());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
