use crate::tools;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};

struct Archive {
    url: &'static str,
    sha256: &'static str,
    executables: &'static [&'static str],
}

const ARCHIVES: &[Archive] = &[
    Archive {
        url: "https://github.com/GyanD/codexffmpeg/releases/download/9.0.2/ffmpeg-9.0.2-essentials_build.zip",
        sha256: "60f467265b1e312373dbcd92200c2618a74850f98d3d078e94296bb3fa2047ba",
        executables: &["ffmpeg", "ffprobe", "ffplay"],
    },
    Archive {
        url: "https://www.sqlite.org/2026/sqlite-tools-win-x64-3530400.zip",
        sha256: "f46ee2475de4cbe287e6e5f7d43c838796b14e7379cd216bdb28d391429f9fc",
        executables: &["sqlite3"],
    },
    Archive {
        url: "https://github.com/astral-sh/uv/releases/download/0.13.13/uv-x86_64-pc-windows-msvc.zip",
        sha256: "b656d0fee47bfac6d2656743c74131b248aaadcfa7359fa0b0c05b07d8ed576a",
        executables: &["uv"],
    },
];

const EXTRACT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($env:SPLITR_ARCHIVE_FILE)
try {
    foreach ($name in $env:SPLITR_ARCHIVE_EXECUTABLES.Split(',')) {
        $entries = @($archive.Entries | Where-Object { $_.Name -ceq $name })
        if ($entries.Count -ne 1 -or $entries[0].Length -gt 200MB) {
            throw "Unexpected archive entry for $name"
        }
        $destination = Join-Path $env:SPLITR_ARCHIVE_OUTPUT $name
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entries[0], $destination)
    }
} finally {
    $archive.Dispose()
}
"#;

pub(crate) async fn install() -> Result<()> {
    ensure!(
        cfg!(target_arch = "x86_64"),
        "Automatic Windows setup requires an x64 build"
    );
    let directory = tools::managed_directory().context("No Windows application data directory")?;
    fs::create_dir_all(&directory)?;
    for archive in ARCHIVES {
        if archive
            .executables
            .iter()
            .any(|name| tools::find(name).is_none())
        {
            install_archive(archive, &directory).await?;
        }
    }
    Ok(())
}

async fn install_archive(archive: &Archive, directory: &Path) -> Result<()> {
    let staging = tempfile::tempdir_in(directory)?;
    let downloaded = staging.path().join("download.zip");
    let result = tools::command("curl")
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-filesize",
            "160000000",
            "--connect-timeout",
            "20",
            "--output",
        ])
        .arg(&downloaded)
        .arg(archive.url)
        .kill_on_drop(true)
        .output()
        .await
        .context("Could not start Windows curl")?;
    ensure!(
        result.status.success(),
        "Tool download failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    let expected = archive.sha256;
    let verified = downloaded.clone();
    tokio::task::spawn_blocking(move || verify(&verified, expected)).await??;
    let powershell = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .context("Could not locate Windows PowerShell")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let filenames = archive
        .executables
        .iter()
        .map(|name| format!("{name}.exe"))
        .collect::<Vec<_>>();
    let result = tools::command_path(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", EXTRACT])
        .env("SPLITR_ARCHIVE_FILE", &downloaded)
        .env("SPLITR_ARCHIVE_OUTPUT", staging.path())
        .env("SPLITR_ARCHIVE_EXECUTABLES", filenames.join(","))
        .kill_on_drop(true)
        .output()
        .await
        .context("Could not start Windows archive extraction")?;
    ensure!(
        result.status.success(),
        "Tool extraction failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    for name in filenames {
        let destination = directory.join(&name);
        if !destination.exists() {
            fs::rename(staging.path().join(name), destination)?;
        }
    }
    Ok(())
}

fn verify(path: &Path, expected: &str) -> Result<()> {
    let mut input = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let actual = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    ensure!(
        actual == expected,
        "A downloaded Windows tool did not match its published checksum"
    );
    Ok(())
}
