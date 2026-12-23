use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::Disk;

/// An operating system Sapu supports, and everything that differs between their engines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Windows,
    Linux,
}

/// Something Sapu asks the engine to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Status,
    Analyze(PathBuf),
    /// Lists what [`Request::Clean`] would remove, without removing anything.
    Preview,
    Clean,
}

/// A process to start, as plain data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(&'static str, OsString)>,
    /// The engine file this command depends on.
    pub needs: PathBuf,
}

/// Windows PowerShell writes redirected output in the console's legacy code page, which would turn
/// the engine's symbols into question marks. The script path arrives in the environment so that no
/// quoting is needed.
const POWERSHELL_PREVIEW: &str = "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); \
    & $env:SAPU_ENGINE_SCRIPT -DryRun; exit $LASTEXITCODE";
const POWERSHELL_CLEAN: &str = "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); \
    & $env:SAPU_ENGINE_SCRIPT; exit $LASTEXITCODE";

impl Os {
    pub const CURRENT: Os = if cfg!(target_os = "macos") {
        Os::MacOs
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };

    /// The process that carries out `request` with the engine in `root`.
    pub fn command(self, root: &Path, request: &Request) -> CommandSpec {
        let mut spec = match self {
            Os::MacOs | Os::Linux => {
                let program = root.join("mole");
                let args: Vec<OsString> = match request {
                    Request::Status => vec!["status".into(), "--json".into()],
                    Request::Analyze(path) => vec!["analyze".into(), "--json".into(), path.into()],
                    Request::Preview => vec!["clean".into(), "--dry-run".into()],
                    Request::Clean => vec!["clean".into()],
                };
                CommandSpec { needs: program.clone(), program, args, env: Vec::new() }
            }
            Os::Windows => {
                let bin = root.join("bin");
                match request {
                    // The .ps1 wrappers may download these helpers, so run the bundled ones directly.
                    Request::Status => helper(bin.join("status.exe"), vec!["--json".into()]),
                    Request::Analyze(path) => {
                        helper(bin.join("analyze.exe"), vec!["--json".into(), path.into()])
                    }
                    Request::Preview => powershell(bin.join("clean.ps1"), POWERSHELL_PREVIEW),
                    Request::Clean => powershell(bin.join("clean.ps1"), POWERSHELL_CLEAN),
                }
            }
        };
        spec.env.push(("NO_COLOR", "1".into()));
        spec.env.push(("TERM", "dumb".into()));
        spec
    }

    /// Folders to search for tools before the inherited `PATH`. Apps opened from Finder start with
    /// a minimal one that lacks Homebrew.
    pub fn extra_path(self) -> &'static [&'static str] {
        match self {
            Os::MacOs => &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"],
            Os::Windows | Os::Linux => &[],
        }
    }

    /// Whether a disk belongs to the user, as opposed to a volume the system manages for itself.
    pub fn shows_disk(self, disk: &Disk) -> bool {
        let mount = disk.mount.as_str();
        match self {
            Os::MacOs => mount == "/" || mount.starts_with("/Volumes/"),
            Os::Windows => true,
            Os::Linux => {
                mount == "/"
                    || mount == "/home"
                    || ["/media/", "/mnt/", "/run/media/"].iter().any(|p| mount.starts_with(p))
            }
        }
    }

    pub fn disk_name(self, disk: &Disk) -> String {
        match self {
            Os::MacOs | Os::Linux if disk.mount == "/" => "Startup disk".into(),
            Os::MacOs => disk.mount.trim_start_matches("/Volumes/").into(),
            _ => disk.mount.clone(),
        }
    }

    pub fn trash_name(self) -> &'static str {
        match self {
            Os::MacOs | Os::Linux => "Trash",
            Os::Windows => "Recycle Bin",
        }
    }

    pub fn reveal_label(self) -> &'static str {
        match self {
            Os::MacOs => "Reveal in Finder",
            Os::Windows => "Show in Explorer",
            Os::Linux => "Show in File Manager",
        }
    }

    /// Formats a size the way the system's own file manager does: Explorer counts in 1024s.
    pub fn format_bytes(self, bytes: u64) -> String {
        let step = if self == Os::Windows { 1024.0 } else { 1000.0 };
        let mut value = bytes as f64;
        let mut unit = 0;
        const UNITS: [&str; 6] = ["bytes", "KB", "MB", "GB", "TB", "PB"];
        while value >= step && unit < UNITS.len() - 1 {
            value /= step;
            unit += 1;
        }
        let decimals = match unit {
            0 | 1 => 0,
            _ if value >= 100.0 => 0,
            _ => 1,
        };
        format!("{value:.decimals$} {}", UNITS[unit])
    }
}

fn helper(program: PathBuf, args: Vec<OsString>) -> CommandSpec {
    CommandSpec { needs: program.clone(), program, args, env: Vec::new() }
}

fn powershell(script: PathBuf, command: &str) -> CommandSpec {
    let args =
        ["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", command];
    CommandSpec {
        program: "powershell.exe".into(),
        args: args.iter().map(OsString::from).collect(),
        env: vec![("SAPU_ENGINE_SCRIPT", script.clone().into())],
        needs: script,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Os; 3] = [Os::MacOs, Os::Windows, Os::Linux];

    #[test]
    fn only_a_preview_asks_for_a_dry_run() {
        for os in ALL {
            let is_dry = |request| {
                let spec = os.command(Path::new("engine"), &request);
                spec.args.iter().any(|arg| {
                    let arg = arg.to_string_lossy();
                    arg.contains("--dry-run") || arg.contains("-DryRun")
                })
            };
            assert!(is_dry(Request::Preview), "{os:?}");
            assert!(!is_dry(Request::Clean), "{os:?}");
        }
    }

    #[test]
    fn a_folder_is_passed_as_one_argument() {
        for os in ALL {
            let folder = PathBuf::from("My Files; rm -rf & 'x'");
            let spec = os.command(Path::new("engine"), &Request::Analyze(folder.clone()));
            assert_eq!(spec.args.last().unwrap(), folder.as_os_str(), "{os:?}");
        }
    }

    #[test]
    fn hides_system_volumes() {
        let disk = |mount: &str| Disk { mount: mount.into(), ..Disk::default() };
        assert!(Os::MacOs.shows_disk(&disk("/Volumes/USB")));
        assert!(!Os::MacOs.shows_disk(&disk("/Library/Developer/CoreSimulator/Volumes/iOS")));
        assert!(Os::Linux.shows_disk(&disk("/run/media/me/USB")));
        assert!(!Os::Linux.shows_disk(&disk("/boot/efi")));
        assert!(Os::Windows.shows_disk(&disk("D:")));
    }

    #[test]
    fn formats_sizes_like_the_file_manager() {
        assert_eq!(Os::MacOs.format_bytes(999), "999 bytes");
        assert_eq!(Os::MacOs.format_bytes(1_500_000_000), "1.5 GB");
        assert_eq!(Os::Windows.format_bytes(1_610_612_736), "1.5 GB");
        assert_eq!(Os::Linux.format_bytes(494_380_000_000), "494 GB");
    }
}
