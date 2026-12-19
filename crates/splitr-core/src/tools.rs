use std::{
    env,
    ffi::{OsStr, OsString},
    path::PathBuf,
};
use tokio::process::Command;

#[cfg(windows)]
pub(crate) fn managed_directory() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("splitr/runtime/windows-x64-tools-v1"))
}

pub(crate) fn executable_name(name: &str) -> OsString {
    if cfg!(windows) {
        format!("{name}.exe").into()
    } else {
        name.into()
    }
}

pub fn find(name: &str) -> Option<PathBuf> {
    let filename = executable_name(name);
    #[cfg(windows)]
    {
        if let Some(path) = managed_directory().map(|directory| directory.join(&filename))
            && path.is_file()
        {
            return Some(path);
        }
        if let Some(root) = env::var_os("SystemRoot").map(PathBuf::from) {
            let path = root.join("System32").join(&filename);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&filename))
        .find(|path| path.is_file())
}

pub fn command(name: &str) -> Command {
    match find(name) {
        Some(path) => command_path(path),
        None => command_path(executable_name(name)),
    }
}

pub(crate) fn command_path(executable: impl AsRef<OsStr>) -> Command {
    let command = Command::new(executable);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        if let Some(directory) = managed_directory() {
            let inherited = env::var_os("PATH").unwrap_or_default();
            if let Ok(path) =
                env::join_paths(std::iter::once(directory).chain(env::split_paths(&inherited)))
            {
                command.env("PATH", path);
            }
        }
        command
    }
    #[cfg(not(windows))]
    command
}
