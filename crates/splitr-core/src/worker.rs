use crate::{
    models::{InstallProgress, Model},
    tools,
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

const WORKER_VERSION: &str = "0.49.1";

#[derive(Clone, Copy)]
pub enum SetupStage {
    Checking,
    InstallingTools,
    InstallingPython,
    InstallingGpu,
    InstallingCpu,
    DownloadingModel(u64),
    VerifyingModel,
}

#[derive(Clone, Copy)]
enum Profile {
    Gpu,
    Cpu,
}

impl Profile {
    fn directory(self, root: &Path) -> PathBuf {
        let name = match self {
            Self::Gpu => "gpu",
            Self::Cpu => "cpu",
        };
        root.join(format!("{WORKER_VERSION}-{name}"))
    }

    fn executable(self, root: &Path) -> PathBuf {
        self.directory(root)
            .join("bin")
            .join(tools::executable_name("audio-separator"))
    }
}

fn runtime_directory() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .context("No application data directory")?
        .join("splitr/runtime"))
}

pub fn executable() -> Result<PathBuf> {
    let root = runtime_directory()?;
    for profile in [Profile::Gpu, Profile::Cpu] {
        let directory = profile.directory(&root);
        let executable = profile.executable(&root);
        if directory.join("ready").is_file() && executable.is_file() {
            return Ok(executable);
        }
    }
    tools::find("audio-separator").context("Set up the separation engine in SPLITR")
}

pub async fn setup_starter(model: &Model, mut report_stage: impl FnMut(SetupStage)) -> Result<()> {
    setup(&mut report_stage).await?;
    let path = model.path()?;
    match path.symlink_metadata() {
        Ok(_) => {
            report_stage(SetupStage::VerifyingModel);
            model
                .verify(&path)
                .context("The existing starter checkpoint could not be verified")
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            report_stage(SetupStage::DownloadingModel(0));
            let installation = model
                .install_with_progress(None, |progress| {
                    report_stage(match progress {
                        InstallProgress::Downloading(bytes) => SetupStage::DownloadingModel(bytes),
                        InstallProgress::Verifying => SetupStage::VerifyingModel,
                    });
                })
                .await;
            match installation {
                Ok(()) => Ok(()),
                Err(_) if model.verify(&path).is_ok() => Ok(()),
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error.into()),
    }
}

fn prerequisites() -> Vec<&'static str> {
    ["ffmpeg", "ffprobe", "ffplay", "curl", "sqlite3"]
        .into_iter()
        .filter(|name| tools::find(name).is_none())
        .collect()
}

pub fn is_ready() -> bool {
    executable().is_ok() && prerequisites().is_empty()
}

#[cfg(windows)]
pub async fn setup_system_tools() -> Result<()> {
    let root = runtime_directory()?;
    let _lock = setup_lock(&root)?;
    crate::windows_tools::install().await
}

fn setup_lock(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("setup.lock"))?;
    lock.try_lock()
        .context("Another SPLITR window is setting up the separation engine")?;
    Ok(lock)
}

async fn setup(mut report_stage: impl FnMut(SetupStage)) -> Result<()> {
    report_stage(SetupStage::Checking);
    if executable().is_ok() && prerequisites().is_empty() {
        return Ok(());
    }

    ensure!(
        cfg!(any(target_os = "linux", windows)),
        "Managed separation setup is currently available on Linux and Windows"
    );
    let root = runtime_directory()?;
    let _lock = setup_lock(&root)?;
    #[cfg(windows)]
    if !prerequisites().is_empty() || (executable().is_err() && tools::find("uv").is_none()) {
        report_stage(SetupStage::InstallingTools);
        crate::windows_tools::install().await?;
    }
    let mut missing = prerequisites();
    if executable().is_err() && tools::find("uv").is_none() {
        missing.push("uv");
    }
    ensure!(
        missing.is_empty(),
        "Missing runtime tools: {}. See the SPLITR installation instructions.",
        missing.join(", ")
    );
    if executable().is_ok() {
        return Ok(());
    }
    let uv = tools::find("uv").context("SPLITR requires uv for setup")?;
    report_stage(SetupStage::InstallingPython);
    run_logged(
        tools::command_path(&uv)
            .args(["python", "install", "--no-config", "--no-bin", "3.12"])
            .env("UV_PYTHON_INSTALL_DIR", root.join("python"))
            .env("UV_CACHE_DIR", root.join("cache"))
            .env("UV_NO_PROGRESS", "1"),
        "Could not install managed Python",
    )
    .await?;
    install_preferred(&uv, &root, has_nvidia().await, &mut report_stage).await
}

async fn install_preferred(
    uv: &Path,
    root: &Path,
    nvidia: bool,
    report_stage: &mut impl FnMut(SetupStage),
) -> Result<()> {
    if nvidia {
        report_stage(SetupStage::InstallingGpu);
        match install(uv, root, Profile::Gpu).await {
            Ok(()) => return Ok(()),
            Err(gpu_error) => {
                report_stage(SetupStage::InstallingCpu);
                return install(uv, root, Profile::Cpu)
                    .await
                    .with_context(|| format!("GPU setup also failed: {gpu_error:#}"));
            }
        }
    }
    report_stage(SetupStage::InstallingCpu);
    install(uv, root, Profile::Cpu).await
}

async fn has_nvidia() -> bool {
    let mut command = tools::command("nvidia-smi");
    command.arg("-L").kill_on_drop(true);
    matches!(
        tokio::time::timeout(Duration::from_secs(5), command.output()).await,
        Ok(Ok(output)) if output.status.success() && String::from_utf8_lossy(&output.stdout)
            .lines().any(|line| line.starts_with("GPU "))
    )
}

async fn install(uv: &Path, root: &Path, profile: Profile) -> Result<()> {
    let directory = profile.directory(root);
    fs::create_dir_all(&directory)?;
    let ready = directory.join("ready");
    match fs::remove_file(&ready) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let (extra, torch_backend) = match profile {
        Profile::Gpu => ("gpu", "auto"),
        Profile::Cpu => ("cpu", "cpu"),
    };
    run_logged(
        tools::command_path(uv)
            .args([
                "tool",
                "install",
                "--no-config",
                "--force",
                "--managed-python",
                "--python",
                "3.12",
                "--torch-backend",
                torch_backend,
                "--default-index",
                "https://pypi.org/simple",
                "--with",
                "audioread==3.1.0",
            ])
            .arg(format!("audio-separator[{extra}]=={WORKER_VERSION}"))
            .env("UV_TOOL_DIR", directory.join("tools"))
            .env("UV_TOOL_BIN_DIR", directory.join("bin"))
            .env("UV_CACHE_DIR", root.join("cache"))
            .env("UV_PYTHON_INSTALL_DIR", root.join("python"))
            .env("UV_NO_PROGRESS", "1"),
        "Could not install the separation engine",
    )
    .await?;

    let executable = profile.executable(root);
    run_logged(
        tools::command_path(&executable).arg("--env_info"),
        "Could not start the installed separation engine",
    )
    .await?;
    if matches!(profile, Profile::Gpu) {
        let environment = directory.join("tools/audio-separator");
        let python = if cfg!(windows) {
            environment.join("Scripts/python.exe")
        } else {
            environment.join("bin/python")
        };
        run_logged(tools::command_path(python).args(["-I", "-c",
            "import onnxruntime, torch; assert 'CUDAExecutionProvider' in onnxruntime.get_available_providers(); torch.empty(1, device='cuda').zero_(); torch.cuda.synchronize()"]),
            "The installed worker cannot use this CUDA device",
        ).await?;
    }
    tempfile::NamedTempFile::new_in(&directory)?.persist_noclobber(ready)?;
    Ok(())
}

async fn run_logged(command: &mut Command, operation: &str) -> Result<()> {
    let mut log = tempfile::tempfile()?;
    let status = command
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .kill_on_drop(true)
        .status()
        .await
        .with_context(|| operation.to_owned())?;
    if !status.success() {
        let length = log.metadata()?.len();
        log.seek(SeekFrom::Start(length.saturating_sub(2500)))?;
        let mut tail = Vec::new();
        log.read_to_end(&mut tail)?;
        anyhow::bail!("{operation} ({status}). {}", String::from_utf8_lossy(&tail));
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn incompatible_gpu_setup_publishes_only_the_cpu_worker() {
        let directory = tempfile::tempdir().unwrap();
        let uv = directory.path().join("uv");
        fs::write(
            &uv,
            r#"#!/bin/sh
with_audioread=false
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--with" ] && [ "$2" = "audioread==3.1.0" ]; then
    with_audioread=true
  fi
  shift
done
[ "$with_audioread" = true ] || exit 1
mkdir -p "$UV_TOOL_BIN_DIR" || exit 1
printf '#!/bin/sh\n[ "$1" = "--env_info" ]\n' > "$UV_TOOL_BIN_DIR/audio-separator"
chmod +x "$UV_TOOL_BIN_DIR/audio-separator"
case "$UV_TOOL_DIR" in
  *-gpu/tools)
    mkdir -p "$UV_TOOL_DIR/audio-separator/bin" || exit 1
    printf '#!/bin/sh\nexit 1\n' > "$UV_TOOL_DIR/audio-separator/bin/python"
    chmod +x "$UV_TOOL_DIR/audio-separator/bin/python"
    ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&uv, fs::Permissions::from_mode(0o700)).unwrap();
        let mut stages = Vec::new();
        install_preferred(&uv, directory.path(), true, &mut |stage| stages.push(stage))
            .await
            .unwrap();
        assert!(matches!(
            stages.as_slice(),
            [SetupStage::InstallingGpu, SetupStage::InstallingCpu]
        ));
        assert!(
            !Profile::Gpu
                .directory(directory.path())
                .join("ready")
                .exists()
        );
        assert!(
            Profile::Cpu
                .directory(directory.path())
                .join("ready")
                .is_file()
        );
    }
}
