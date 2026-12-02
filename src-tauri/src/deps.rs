#![allow(clippy::module_name_repetitions)]

use flate2::read::GzDecoder;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use thiserror::Error;
use tracing::{info, warn};

const USER_AGENT: &str = concat!("BiFlow/", env!("CARGO_PKG_VERSION"));
const MAX_DOWNLOAD_BYTES: usize = 180 * 1024 * 1024;
const HIDDIFY_VERSION: &str = "v5.9.15";
const HIDDIFY_LINUX_APPIMAGE: &str = "Hiddify-Linux-x64.AppImage";
const HIDDIFY_MACOS_DMG: &str = "Hiddify-MacOS.dmg";
/// Where the portable Windows build keeps subscriptions and settings.
const HIDDIFY_PORTABLE_DATA: &str = "hiddify_portable_data";
const HIDDIFY_LINUX_SHA256: &str =
    "07e6565e8479a6789ca6456924a91ce886e7167f83864f0ba20bc328e9b6e4cb";
const HIDDIFY_WINDOWS_ZIP_SHA256: &str =
    "3b1b15ba141dfc6103a6f0b11c11c845bcb3aad6fb0644376433006a31c9bcef";
const HIDDIFY_WINDOWS_SETUP_SHA256: &str =
    "817bf87f2d0c268f4b5c1169784ac19c5acd60d59a006e928a8c44b685997164";
static HIDDIFY_INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const MIHOMO_VERSION: &str = "v1.19.29";
const MIHOMO_LINUX_SHA256: &str =
    "9c397be7489538628fae781bc005e4c5b8cd7b0961b8bb2ca815c8150f193577";
const MIHOMO_LINUX_ARCHIVE_SHA256: &str =
    "60de76a35e6cbf7b4fa4a20f5c257c24345d1d635ab1aa3877022a1997ef413c";
const MIHOMO_WINDOWS_ZIP_SHA256: &str =
    "1a8520cfe425441eba3eba8623b27b985020031243fe1ecaa1af2b92358a03f9";
const MIHOMO_WINDOWS_SHA256: &str =
    "4316ff91fecec2fca9acb5612d7400ba228c069ffd325b1f17f46f1d4ef7e0cd";
const MIHOMO_MACOS_SHA256: &str =
    "ec66e3e883bdc3fca06753784e324e08921e13239f8e945587cb1bfbf4c6b936";
const MIHOMO_MACOS_ARCHIVE_SHA256: &str =
    "4dc25df9e899f14161911302a8ee5fc9e202ed9c976fc405bf82c50ff27466ca";
const WINTUN_WINDOWS_SHA256: &str =
    "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce";

#[derive(Debug, Error)]
pub enum DepsError {
    #[error("dependency I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("download failed: {0}")]
    Fetch(String),
    #[error("downloaded file failed integrity checks: {0}")]
    Integrity(String),
    #[error("installation failed: {0}")]
    Install(String),
    #[error("could not open external link: {0}")]
    OpenLink(String),
    #[error("unknown dependency: {0}")]
    Unknown(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyId {
    Hiddify,
    Mihomo,
}

impl DependencyId {
    pub fn parse(value: &str) -> Result<Self, DepsError> {
        match value {
            "hiddify" => Ok(Self::Hiddify),
            "mihomo" => Ok(Self::Mihomo),
            other => Err(DepsError::Unknown(other.into())),
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hiddify => "hiddify",
            Self::Mihomo => "mihomo",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DependencyStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallGuide {
    pub id: &'static str,
    pub title: String,
    pub download_url: String,
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallResult {
    pub id: &'static str,
    pub installed: bool,
    pub path: Option<String>,
    pub guide: InstallGuide,
}

#[must_use]
pub fn hiddify_candidates(data: &Path) -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        return macos_hiddify_candidates(data, dirs::home_dir().as_deref());
    }
    linux_windows_hiddify_candidates(data)
}

/// Kept separate so every host can test it; macOS never uses this list.
fn linux_windows_hiddify_candidates(data: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![
        data.join("bin").join("hiddify"),
        data.join("bin").join("hiddify-app"),
        data.join("apps").join("Hiddify.AppImage"),
        data.join("apps").join("Hiddify").join("Hiddify.exe"),
        data.join("apps").join("Hiddify").join("hiddify.exe"),
        PathBuf::from("/usr/bin/hiddify"),
        PathBuf::from("/usr/bin/hiddify-app"),
        PathBuf::from("/usr/local/bin/hiddify"),
        PathBuf::from("/usr/local/bin/hiddify-app"),
        PathBuf::from("/opt/Hiddify/Hiddify"),
        PathBuf::from("/opt/hiddify/hiddify"),
        PathBuf::from("/opt/hiddify/hiddify-app"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        candidates.push(home.join(".local").join("bin").join("hiddify"));
        candidates.push(home.join(".local").join("bin").join("hiddify-app"));
        candidates.push(
            home.join(".local")
                .join("share")
                .join("Hiddify")
                .join("hiddify"),
        );
        candidates.extend(appimages_matching(&home.join("Applications"), "hiddify"));
        candidates.extend(appimages_matching(
            &home
                .join(".local")
                .join("share")
                .join("biflow")
                .join("apps"),
            "hiddify",
        ));
    }
    candidates.extend(appimages_matching(&data.join("apps"), "hiddify"));
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("Hiddify").join("Hiddify.exe"));
        candidates.push(local.join("Hiddify").join("hiddify.exe"));
        candidates.push(local.join("Programs").join("Hiddify").join("Hiddify.exe"));
    }
    if let Some(programs) = std::env::var_os("ProgramFiles") {
        let programs = PathBuf::from(programs);
        candidates.push(programs.join("Hiddify").join("Hiddify.exe"));
        candidates.push(programs.join("HiddifyNext").join("Hiddify.exe"));
    }
    candidates.extend(lookup_on_path(&["hiddify", "hiddify-app", "Hiddify"]));
    candidates
}

/// Hiddify on macOS is an application bundle. A plain binary in the managed
/// folder is accepted only when it is a macOS program: an earlier release
/// stored the Linux `AppImage` there (ADR 0141).
fn macos_hiddify_candidates(data: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let inner = |bundle: PathBuf| bundle.join("Contents").join("MacOS").join("Hiddify");
    let mut bundles = vec![
        data.join("apps").join("Hiddify.app"),
        PathBuf::from("/Applications").join("Hiddify.app"),
    ];
    if let Some(home) = home {
        bundles.push(home.join("Applications").join("Hiddify.app"));
    }
    let mut candidates: Vec<PathBuf> = bundles.into_iter().map(inner).collect();
    candidates.extend(
        [
            data.join("bin").join("hiddify"),
            PathBuf::from("/usr/local/bin/hiddify"),
            PathBuf::from("/opt/homebrew/bin/hiddify"),
        ]
        .into_iter()
        .filter(|path| starts_like_macos_program(path)),
    );
    candidates
}

fn starts_like_macos_program(path: &Path) -> bool {
    let mut magic = [0_u8; 4];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok_and(|()| is_macho(&magic))
}

#[must_use]
pub fn mihomo_candidates(data: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    // A dev session vendors its own Mihomo; without this the dependency
    // card claims Mihomo is missing and offers a pointless install.
    // The override comes from the resolved profile, never from a second
    // environment read (ADR 0115).
    candidates.extend(crate::profile::dev_mihomo_binary().map(PathBuf::from));
    candidates.extend([
        mihomo_install_path(data),
        data.join("bin").join("clash-meta"),
        PathBuf::from("/usr/lib/biflow/mihomo"),
        PathBuf::from("/opt/biflow/mihomo"),
        PathBuf::from("/opt/iran-split/mihomo"),
        PathBuf::from("/usr/local/bin/mihomo"),
        PathBuf::from("/usr/local/bin/clash-meta"),
        PathBuf::from("/usr/bin/mihomo"),
        PathBuf::from("/usr/bin/clash-meta"),
    ]);
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        candidates.push(home.join(".local").join("bin").join("mihomo"));
        candidates.push(home.join(".local").join("bin").join("clash-meta"));
    }
    #[cfg(target_os = "macos")]
    {
        // Homebrew installs Mihomo under these prefixes on Apple Silicon and
        // Intel Macs respectively.
        candidates.push(PathBuf::from("/opt/homebrew/bin/mihomo"));
        candidates.push(PathBuf::from("/usr/local/bin/mihomo"));
    }
    candidates.extend(lookup_on_path(&["mihomo", "clash-meta"]));
    candidates
}

fn lookup_on_path(names: &[&str]) -> Vec<PathBuf> {
    files_named_in(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        names,
    )
}

pub(crate) fn known_openvpn_binary() -> Option<PathBuf> {
    first_existing(&openvpn_candidates(std::env::consts::OS))
}

pub(crate) fn openvpn_binary_installed() -> bool {
    let name = if cfg!(windows) {
        "openvpn.exe"
    } else {
        "openvpn"
    };
    known_openvpn_binary().is_some() || !lookup_on_path(&[name]).is_empty()
}

// Desktop discovery only. The privileged helper has its own executable policy.
fn openvpn_candidates(platform: &str) -> Vec<PathBuf> {
    const UNIX: &[&str] = &[
        "/usr/sbin/openvpn",
        "/usr/bin/openvpn",
        "/sbin/openvpn",
        "/bin/openvpn",
    ];
    const HOMEBREW: &[&str] = &[
        "/opt/homebrew/opt/openvpn/sbin/openvpn",
        "/usr/local/opt/openvpn/sbin/openvpn",
        "/opt/homebrew/sbin/openvpn",
        "/usr/local/sbin/openvpn",
    ];
    if platform == "windows" {
        return ["ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|root| {
                PathBuf::from(root)
                    .join("OpenVPN")
                    .join("bin")
                    .join("openvpn.exe")
            })
            .chain([
                PathBuf::from(r"C:\Program Files\OpenVPN\bin\openvpn.exe"),
                PathBuf::from(r"C:\Program Files (x86)\OpenVPN\bin\openvpn.exe"),
            ])
            .collect();
    }
    let platform_paths = if platform == "macos" { HOMEBREW } else { &[] };
    platform_paths
        .iter()
        .chain(UNIX)
        .map(PathBuf::from)
        .collect()
}

#[cfg(any(windows, test))]
fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
}

fn files_named_in(dirs: impl IntoIterator<Item = PathBuf>, names: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for dir in dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                found.push(candidate);
            }
            #[cfg(windows)]
            {
                if !has_extension(name, "exe") {
                    let exe = dir.join(format!("{name}.exe"));
                    if exe.is_file() {
                        found.push(exe);
                    }
                }
            }
        }
    }
    found
}

fn appimages_matching(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        let lower = name.to_ascii_lowercase();
                        lower.starts_with(prefix) && lower.ends_with(".appimage")
                    })
        })
        .collect()
}

#[must_use]
pub fn first_existing(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

#[must_use]
pub fn dependency_status(data: &Path) -> Vec<DependencyStatus> {
    vec![
        status_for(
            "hiddify",
            "Hiddify",
            first_existing(&hiddify_candidates(data)),
        ),
        status_for("mihomo", "Mihomo", first_existing(&mihomo_candidates(data))),
    ]
}

fn status_for(id: &'static str, name: &'static str, path: Option<PathBuf>) -> DependencyStatus {
    DependencyStatus {
        id,
        name,
        installed: path.is_some(),
        version: None,
        path: path.map(|value| value.to_string_lossy().into_owned()),
    }
}

#[must_use]
pub fn install_guide(id: DependencyId) -> InstallGuide {
    match (id, std::env::consts::OS) {
        (DependencyId::Hiddify, "windows") => InstallGuide {
            id: id.as_str(),
            title: "Install Hiddify on Windows".into(),
            download_url: hiddify_windows_setup_url(),
            steps: vec![
                "Open the official Hiddify release page and download Hiddify-Windows-Setup-x64.exe.".into(),
                "Run the installer and accept the Windows permission prompt.".into(),
                "Finish setup, then restart BiFlow and press Connect.".into(),
            ],
        },
        (DependencyId::Hiddify, "macos") => InstallGuide {
            id: id.as_str(),
            title: "Install Hiddify on macOS".into(),
            download_url: hiddify_macos_url(),
            steps: vec![
                format!("Download {HIDDIFY_MACOS_DMG} from the official GitHub release."),
                "Open it and drag Hiddify into Applications.".into(),
                "Open Hiddify once, then return to BiFlow and press Connect.".into(),
            ],
        },
        (DependencyId::Hiddify, _) => InstallGuide {
            id: id.as_str(),
            title: "Install Hiddify on Linux".into(),
            download_url: hiddify_linux_appimage_url(),
            steps: vec![
                format!("Download {HIDDIFY_LINUX_APPIMAGE} from the official GitHub release."),
                format!("Make it executable: chmod +x {HIDDIFY_LINUX_APPIMAGE}"),
                "Move it to ~/.local/share/biflow/apps/Hiddify.AppImage".into(),
                "Restart BiFlow and press Connect.".into(),
            ],
        },
        (DependencyId::Mihomo, "windows") => InstallGuide {
            id: id.as_str(),
            title: "Install Mihomo on Windows".into(),
            download_url: mihomo_windows_url(),
            steps: vec![
                "Download mihomo-windows-amd64 zip from the MetaCubeX GitHub release.".into(),
                "Extract mihomo.exe into %LOCALAPPDATA%\\biflow\\bin\\mihomo.exe".into(),
                "Restart BiFlow and press Connect.".into(),
            ],
        },
        (DependencyId::Mihomo, "macos") => InstallGuide {
            id: id.as_str(),
            title: "Install Mihomo on macOS".into(),
            download_url: mihomo_macos_url(),
            steps: vec![
                "Download mihomo-darwin-arm64 gzip from the MetaCubeX GitHub release.".into(),
                "Decompress it: gzip -dc mihomo-darwin-arm64-*.gz > ~/.local/share/biflow/bin/mihomo".into(),
                "Make it executable: chmod +x ~/.local/share/biflow/bin/mihomo".into(),
                "Restart BiFlow and press Connect.".into(),
            ],
        },
        (DependencyId::Mihomo, _) => InstallGuide {
            id: id.as_str(),
            title: "Install Mihomo on Linux".into(),
            download_url: mihomo_linux_url(),
            steps: vec![
                "Download mihomo-linux-amd64 gzip from the MetaCubeX GitHub release.".into(),
                "Decompress it: gzip -dc mihomo-linux-amd64-*.gz > ~/.local/share/biflow/bin/mihomo".into(),
                "Make it executable: chmod +x ~/.local/share/biflow/bin/mihomo".into(),
                "Restart BiFlow and press Connect.".into(),
            ],
        },
    }
}

pub async fn install_dependency(
    id: DependencyId,
    data: &Path,
    bundled_dependencies: &Path,
) -> Result<InstallResult, DepsError> {
    info!(
        event = "dependency.install_started",
        section = "dependencies",
        initiator = "dependency_installer",
        cause = "user_request",
        trace_route = "tauri_command->dependency_installer->bundled_or_network_source",
        dependency_id = id.as_str(),
        "dependency installation started"
    );
    fs::create_dir_all(data.join("bin"))?;
    fs::create_dir_all(data.join("apps"))?;
    if id == DependencyId::Hiddify && cfg!(target_os = "macos") {
        // The publisher ships a disk image the user drags into Applications.
        // The guide opens it; there is nothing BiFlow can install by itself.
        warn!(
            event = "dependency.manual_install_required",
            section = "dependencies",
            initiator = "dependency_installer",
            cause = "macos_disk_image",
            trace_route = "tauri_command->dependency_installer->install_guide",
            dependency_id = "hiddify",
            "Hiddify must be installed by hand on macOS"
        );
        return Ok(InstallResult {
            id: id.as_str(),
            installed: false,
            path: None,
            guide: install_guide(id),
        });
    }
    let path = match id {
        DependencyId::Hiddify => install_hiddify(data).await?,
        DependencyId::Mihomo => install_mihomo(data, bundled_dependencies).await?,
    };
    let result = InstallResult {
        id: id.as_str(),
        installed: path.is_file(),
        path: Some(path.to_string_lossy().into_owned()),
        guide: install_guide(id),
    };
    info!(
        event = "dependency.install_completed",
        section = "dependencies",
        initiator = "dependency_installer",
        cause = "none",
        trace_route = "tauri_command->dependency_installer->installed_binary",
        dependency_id = id.as_str(),
        installed = result.installed,
        "dependency installation completed"
    );
    Ok(result)
}

async fn install_hiddify(data: &Path) -> Result<PathBuf, DepsError> {
    let _install_guard = HIDDIFY_INSTALL_LOCK.lock().await;
    if cfg!(target_os = "windows") {
        install_hiddify_windows(data).await
    } else {
        install_hiddify_linux(data).await
    }
}

async fn install_hiddify_linux(data: &Path) -> Result<PathBuf, DepsError> {
    let bytes = download(&hiddify_linux_appimage_url()).await?;
    verify_sha256(&bytes, HIDDIFY_LINUX_SHA256)?;
    if !is_elf(&bytes) {
        return Err(DepsError::Integrity(
            "Hiddify AppImage is not an ELF binary".into(),
        ));
    }
    let appimage = data.join("apps").join("Hiddify.AppImage");
    let staged = tempfile::NamedTempFile::new_in(data.join("apps"))?;
    write_executable(staged.path(), &bytes)?;
    staged.persist(&appimage).map_err(|error| error.error)?;
    let link = data.join("bin").join("hiddify");
    if let Err(cause) = fs::remove_file(&link) {
        if cause.kind() != std::io::ErrorKind::NotFound {
            return Err(cause.into());
        }
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&appimage, &link)?;
    }
    #[cfg(not(unix))]
    {
        fs::copy(&appimage, &link)?;
    }
    Ok(appimage)
}

async fn install_hiddify_windows(data: &Path) -> Result<PathBuf, DepsError> {
    let portable_error = match download(&hiddify_windows_portable_url()).await {
        Ok(bytes) => {
            verify_sha256(&bytes, HIDDIFY_WINDOWS_ZIP_SHA256)?;
            return install_hiddify_portable(&bytes, &data.join("apps"));
        }
        Err(cause) => cause,
    };
    warn!(
        event = "dependency.portable_download_failed",
        section = "dependencies",
        initiator = "dependency_installer",
        cause = %portable_error,
        trace_route = "dependency_installer->hiddify_setup_fallback",
        dependency_id = "hiddify",
        "portable Hiddify download failed; fetching the setup executable"
    );
    let bytes = download(&hiddify_windows_setup_url()).await?;
    verify_sha256(&bytes, HIDDIFY_WINDOWS_SETUP_SHA256)?;
    if !is_pe(&bytes) {
        return Err(DepsError::Integrity(
            "Hiddify installer is not a Windows executable".into(),
        ));
    }
    let installer = data.join("apps").join("Hiddify-Setup.exe");
    fs::write(&installer, bytes)?;
    let status = tokio::process::Command::new(&installer)
        .args(["/VERYSILENT", "/NORESTART", "/SUPPRESSMSGBOXES"])
        .status()
        .await
        .map_err(|error| DepsError::Install(error.to_string()))?;
    if !status.success() {
        std::process::Command::new(&installer).spawn().map_err(|cause| {
            DepsError::Install(format!(
                "silent Hiddify setup failed with {status}, and its interactive fallback could not start: {cause}"
            ))
        })?;
        warn!(
            event = "dependency.interactive_installer_started",
            section = "dependencies",
            initiator = "dependency_installer",
            cause = %status,
            trace_route = "tauri_command->dependency_installer->hiddify_setup_fallback",
            dependency_id = "hiddify",
            "silent setup failed, so the interactive installer was started"
        );
        return Err(DepsError::Install(
            "silent Hiddify setup did not finish; the installer window was opened instead".into(),
        ));
    }
    first_existing(&hiddify_candidates(data)).ok_or_else(|| {
        DepsError::Install("Hiddify installed but the executable was not found".into())
    })
}

fn install_hiddify_portable(bytes: &[u8], apps: &Path) -> Result<PathBuf, DepsError> {
    let staging = tempfile::tempdir_in(apps)?;
    extract_zip(bytes, staging.path())?;
    let incoming = staging.path().join("Hiddify");
    if !incoming.join("Hiddify.exe").is_file() {
        return Err(DepsError::Install(
            "Hiddify portable archive did not contain Hiddify/Hiddify.exe".into(),
        ));
    }

    let destination = apps.join("Hiddify");
    let backup = staging.path().join("previous");
    let backed_up = match fs::rename(&destination, &backup) {
        Ok(()) => true,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => false,
        Err(cause) => return Err(cause.into()),
    };
    if let Err(cause) = fs::rename(incoming, &destination) {
        if backed_up {
            if let Err(restore_error) = fs::rename(backup, &destination) {
                let _retained_backup_directory = staging.keep();
                warn!(
                    event = "dependency.portable_restore_failed",
                    section = "dependencies",
                    initiator = "dependency_installer",
                    cause = %restore_error.kind(),
                    trace_route = "dependency_installer->hiddify_portable->restore_previous",
                    dependency_id = "hiddify",
                    "could not restore the previous Hiddify directory; retained the staged backup"
                );
            }
        }
        return Err(cause.into());
    }
    if backed_up {
        if let Err(cause) = carry_portable_data(&backup, &destination) {
            warn!(
                event = "dependency.portable_data_kept_in_backup",
                section = "dependencies",
                initiator = "dependency_installer",
                cause = %cause.kind(),
                trace_route = "dependency_installer->hiddify_portable->carry_data",
                dependency_id = "hiddify",
                "Hiddify's own data could not be moved; the previous folder is restored"
            );
            return Err(restore_previous_portable(
                staging,
                &destination,
                &backup,
                cause,
            ));
        }
    }
    if let Err(cause) = staging.close() {
        warn!(
            event = "dependency.staging_cleanup_failed",
            section = "dependencies",
            initiator = "dependency_installer",
            cause = %cause.kind(),
            trace_route = "dependency_installer->hiddify_portable->staging_cleanup",
            dependency_id = "hiddify",
            "Hiddify was installed but its staging directory could not be removed"
        );
    }
    Ok(destination.join("Hiddify.exe"))
}

/// Moves subscriptions and settings from the replaced folder into the new one.
/// They sit beside the executable, or one level deeper after the old installer
/// extracted the archive into a nested folder.
fn carry_portable_data(previous: &Path, installed: &Path) -> std::io::Result<()> {
    let sources = [
        previous.join(HIDDIFY_PORTABLE_DATA),
        previous.join("Hiddify").join(HIDDIFY_PORTABLE_DATA),
    ];
    let mut names = [
        HIDDIFY_PORTABLE_DATA.to_owned(),
        format!("{HIDDIFY_PORTABLE_DATA}.nested"),
    ]
    .into_iter();
    for source in sources.iter().filter(|source| source.is_dir()) {
        let Some(name) = names.next() else { break };
        fs::rename(source, installed.join(name))?;
    }
    Ok(())
}

/// Puts the previous folder back after its data could not be carried over.
fn restore_previous_portable(
    staging: tempfile::TempDir,
    destination: &Path,
    backup: &Path,
    cause: std::io::Error,
) -> DepsError {
    let rejected = staging.path().join("rejected");
    let restored = carry_portable_data(destination, backup)
        .and_then(|()| fs::rename(destination, rejected))
        .and_then(|()| fs::rename(backup, destination));
    if restored.is_err() {
        // Everything stays on disk: neither copy of the data may be deleted.
        let _retained_backup_directory = staging.keep();
    }
    cause.into()
}

async fn install_mihomo(data: &Path, bundled_dependencies: &Path) -> Result<PathBuf, DepsError> {
    let dest = mihomo_install_path(data);
    if cfg!(target_os = "windows") {
        let bundled = bundled_dependencies.join("mihomo.exe");
        if bundled.is_file() {
            let bytes = fs::read(bundled)?;
            install_windows_mihomo_bytes(&dest, &bytes, MIHOMO_WINDOWS_SHA256)?;
            install_windows_wintun(dest.parent().unwrap_or(data), bundled_dependencies)?;
            return Ok(dest);
        }
        let bytes = download_first(&[mihomo_windows_url()]).await?;
        verify_sha256(&bytes, MIHOMO_WINDOWS_ZIP_SHA256)?;
        let staging = data.join("apps").join("mihomo-extract");
        extract_zip(&bytes, &staging)?;
        let found = find_file(&staging, "mihomo.exe")
            .ok_or_else(|| DepsError::Install("Mihomo zip did not contain mihomo.exe".into()))?;
        fs::create_dir_all(dest.parent().unwrap_or(data))?;
        let executable = fs::read(found)?;
        install_windows_mihomo_bytes(&dest, &executable, MIHOMO_WINDOWS_SHA256)?;
        install_windows_wintun(dest.parent().unwrap_or(data), bundled_dependencies)?;
        if let Err(cause) = fs::remove_dir_all(staging) {
            warn!(
                event = "dependency.staging_cleanup_failed",
                section = "dependencies",
                initiator = "dependency_installer",
                cause = %cause,
                trace_route = "tauri_command->dependency_installer->mihomo_staging_cleanup",
                dependency_id = "mihomo",
                "Mihomo was installed but its staging directory could not be removed"
            );
        }
    } else if cfg!(target_os = "macos") {
        let bundled = bundled_dependencies.join("mihomo");
        if bundled.is_file() {
            let bytes = fs::read(bundled)?;
            install_macos_mihomo_bytes(&dest, &bytes, MIHOMO_MACOS_SHA256)?;
            return Ok(dest);
        }
        let bytes = download_first(&[mihomo_macos_url()]).await?;
        verify_sha256(&bytes, MIHOMO_MACOS_ARCHIVE_SHA256)?;
        let decoded = gunzip(&bytes)?;
        install_macos_mihomo_bytes(&dest, &decoded, MIHOMO_MACOS_SHA256)?;
    } else {
        let bundled = bundled_dependencies.join("mihomo");
        if bundled.is_file() {
            let bytes = fs::read(bundled)?;
            install_linux_mihomo_bytes(&dest, &bytes, MIHOMO_LINUX_SHA256)?;
            return Ok(dest);
        }
        let bytes = download_first(&[mihomo_linux_url()]).await?;
        verify_sha256(&bytes, MIHOMO_LINUX_ARCHIVE_SHA256)?;
        let decoded = gunzip(&bytes)?;
        install_linux_mihomo_bytes(&dest, &decoded, MIHOMO_LINUX_SHA256)?;
    }
    Ok(dest)
}

fn install_linux_mihomo_bytes(
    destination: &Path,
    bytes: &[u8],
    expected_sha256: &str,
) -> Result<(), DepsError> {
    verify_sha256(bytes, expected_sha256)?;
    if !is_elf(bytes) {
        return Err(DepsError::Integrity("Mihomo is not an ELF binary".into()));
    }
    write_executable(destination, bytes)
}

fn install_macos_mihomo_bytes(
    destination: &Path,
    bytes: &[u8],
    expected_sha256: &str,
) -> Result<(), DepsError> {
    verify_sha256(bytes, expected_sha256)?;
    if !is_macho(bytes) {
        return Err(DepsError::Integrity(
            "Mihomo is not a macOS Mach-O binary".into(),
        ));
    }
    write_executable(destination, bytes)
}

fn install_windows_mihomo_bytes(
    destination: &Path,
    bytes: &[u8],
    expected_sha256: &str,
) -> Result<(), DepsError> {
    verify_sha256(bytes, expected_sha256)?;
    if !is_pe(bytes) {
        return Err(DepsError::Integrity(
            "Mihomo is not a Windows executable".into(),
        ));
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(destination, bytes)?;
    Ok(())
}

fn install_windows_wintun(
    destination_dir: &Path,
    bundled_dependencies: &Path,
) -> Result<(), DepsError> {
    let bundled = bundled_dependencies.join("wintun.dll");
    if !bundled.is_file() {
        return Ok(());
    }
    let bytes = fs::read(bundled)?;
    verify_sha256(&bytes, WINTUN_WINDOWS_SHA256)?;
    fs::create_dir_all(destination_dir)?;
    fs::write(destination_dir.join("wintun.dll"), bytes)?;
    Ok(())
}

fn mihomo_install_path(data: &Path) -> PathBuf {
    data.join("bin").join(mihomo_file_name())
}

fn mihomo_file_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "mihomo.exe"
    } else {
        "mihomo"
    }
}

fn hiddify_linux_appimage_url() -> String {
    format!(
        "https://github.com/hiddify/hiddify-app/releases/download/{HIDDIFY_VERSION}/{HIDDIFY_LINUX_APPIMAGE}"
    )
}

fn hiddify_macos_url() -> String {
    format!(
        "https://github.com/hiddify/hiddify-app/releases/download/{HIDDIFY_VERSION}/{HIDDIFY_MACOS_DMG}"
    )
}

fn hiddify_windows_setup_url() -> String {
    format!(
        "https://github.com/hiddify/hiddify-app/releases/download/{HIDDIFY_VERSION}/Hiddify-Windows-Setup-x64.exe"
    )
}

fn hiddify_windows_portable_url() -> String {
    format!(
        "https://github.com/hiddify/hiddify-app/releases/download/{HIDDIFY_VERSION}/Hiddify-Windows-Portable-x64.zip"
    )
}

fn mihomo_linux_url() -> String {
    format!(
        "https://github.com/MetaCubeX/mihomo/releases/download/{MIHOMO_VERSION}/mihomo-linux-amd64-{MIHOMO_VERSION}.gz"
    )
}

fn mihomo_windows_url() -> String {
    format!(
        "https://github.com/MetaCubeX/mihomo/releases/download/{MIHOMO_VERSION}/mihomo-windows-amd64-{MIHOMO_VERSION}.zip"
    )
}

fn mihomo_macos_url() -> String {
    format!(
        "https://github.com/MetaCubeX/mihomo/releases/download/{MIHOMO_VERSION}/mihomo-darwin-arm64-{MIHOMO_VERSION}.gz"
    )
}

fn url_allowed(url: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "https://github.com/hiddify/hiddify-app/releases/",
        "https://github.com/MetaCubeX/mihomo/releases/",
    ];
    PREFIXES.iter().any(|prefix| url.starts_with(prefix))
}

async fn download_first(urls: &[String]) -> Result<Vec<u8>, DepsError> {
    let mut last = DepsError::Fetch("no allowlisted download URL succeeded".into());
    for url in urls {
        match download(url).await {
            Ok(bytes) => return Ok(bytes),
            Err(error) => last = error,
        }
    }
    Err(last)
}

async fn download(url: &str) -> Result<Vec<u8>, DepsError> {
    if !url_allowed(url) {
        return Err(DepsError::Fetch("download URL is not allowlisted".into()));
    }
    match download_with_client(url, false).await {
        Ok(bytes) => Ok(bytes),
        Err(proxy_error) => {
            warn!(
                event = "dependency.proxy_download_failed",
                section = "dependencies",
                initiator = "dependency_downloader",
                cause = %proxy_error,
                trace_route = "dependency_downloader->proxy_aware_client->direct_retry",
                "proxy-aware dependency download failed; retrying directly"
            );
            download_with_client(url, true)
                .await
                .map_err(|direct_error| {
                    DepsError::Fetch(format!(
                        "proxy-aware request failed ({proxy_error}); direct retry failed ({direct_error})"
                    ))
                })
        }
    }
}

async fn download_with_client(url: &str, direct: bool) -> Result<Vec<u8>, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::limited(8));
    if direct {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(download_error)?;
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(download_error)?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_DOWNLOAD_BYTES as u64)
    {
        return Err("download exceeded the size limit".into());
    }
    let bytes = response.bytes().await.map_err(download_error)?;
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err("download exceeded the size limit".into());
    }
    Ok(bytes.to_vec())
}

/// Keeps the reason (DNS, TLS, refused) and leaves the address out.
fn download_error(error: reqwest::Error) -> String {
    use std::error::Error as _;
    let error = error.without_url();
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, DepsError> {
    let mut decoder = GzDecoder::new(bytes);
    let mut output = Vec::new();
    decoder
        .read_to_end(&mut output)
        .map_err(|error| DepsError::Integrity(error.to_string()))?;
    Ok(output)
}

fn extract_zip(bytes: &[u8], dest: &Path) -> Result<(), DepsError> {
    fs::create_dir_all(dest)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| DepsError::Integrity(error.to_string()))?;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|error| DepsError::Integrity(error.to_string()))?;
        let Some(relative) = file.enclosed_name() else {
            continue;
        };
        let out = dest.join(relative);
        if file.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut target = fs::File::create(&out)?;
        std::io::copy(&mut file, &mut target)?;
    }
    Ok(())
}

fn find_file(root: &Path, file_name: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|name| name == file_name) {
                return Some(path);
            }
        }
    }
    None
}

fn write_executable(path: &Path, bytes: &[u8]) -> Result<(), DepsError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn verify_sha256(bytes: &[u8], expected: &str) -> Result<(), DepsError> {
    let actual = hex::encode(Sha256::digest(bytes));
    if actual == expected {
        Ok(())
    } else {
        Err(DepsError::Integrity(format!(
            "SHA-256 mismatch: expected {expected}, got {actual}"
        )))
    }
}

fn is_elf(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[0] == 0x7f && bytes[1] == b'E' && bytes[2] == b'L' && bytes[3] == b'F'
}

fn is_pe(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == b'M' && bytes[1] == b'Z'
}

fn is_macho(bytes: &[u8]) -> bool {
    // Mach-O 64-bit little-endian magic (MH_MAGIC_64): 0xfeedfacf
    bytes.len() >= 4 && bytes[0] == 0xcf && bytes[1] == 0xfa && bytes[2] == 0xed && bytes[3] == 0xfe
}

const WINDOWS_URL_ENV: &str = "BIFLOW_EXTERNAL_URL";
const WINDOWS_OPEN_URL_SCRIPT: &str = concat!(
    "$ErrorActionPreference = 'Stop'; ",
    "$start = New-Object System.Diagnostics.ProcessStartInfo; ",
    "$start.FileName = $env:BIFLOW_EXTERNAL_URL; ",
    "$start.UseShellExecute = $true; ",
    "[void][System.Diagnostics.Process]::Start($start)"
);

fn external_url_opener(platform: &str) -> &'static str {
    match platform {
        "macos" => "/usr/bin/open",
        "windows" => "powershell.exe",
        _ => "xdg-open",
    }
}

pub(super) fn external_url_opener_available() -> bool {
    let program = external_url_opener(std::env::consts::OS);
    if Path::new(program).is_absolute() {
        Path::new(program).is_file()
    } else {
        !lookup_on_path(&[program]).is_empty()
    }
}

fn external_url_command(url: &str, platform: &str) -> Result<tokio::process::Command, DepsError> {
    if !open_url_allowed(url) {
        return Err(DepsError::Fetch("URL is not allowlisted".into()));
    }
    let mut command = tokio::process::Command::new(external_url_opener(platform));
    if platform == "windows" {
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                WINDOWS_OPEN_URL_SCRIPT,
            ])
            .env(WINDOWS_URL_ENV, url);
        #[cfg(windows)]
        command.creation_flags(crate::helper_install::CREATE_NO_WINDOW);
    } else {
        command.arg(url);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    Ok(command)
}

pub async fn open_allowlisted_url(url: &str) -> Result<(), DepsError> {
    let platform = std::env::consts::OS;
    let mut command = external_url_command(url, platform)?;
    wait_for_browser_handoff(&mut command, platform, browser_handoff_limit(platform)).await
}

/// Windows starts `PowerShell` for the handoff, and a cold start behind a virus
/// scanner can take far longer than the handoff itself.
fn browser_handoff_limit(platform: &str) -> Duration {
    Duration::from_secs(if platform == "windows" { 30 } else { 5 })
}

async fn wait_for_browser_handoff(
    command: &mut tokio::process::Command,
    platform: &str,
    limit: Duration,
) -> Result<(), DepsError> {
    // On Linux xdg-open can become the browser process. A successful launch
    // may therefore outlive the wait, so leave a running process alone.
    let may_outlive_handoff = platform == "linux";
    match tokio::time::timeout(limit, command.kill_on_drop(!may_outlive_handoff).status()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(DepsError::OpenLink(status.to_string())),
        Ok(Err(error)) => Err(DepsError::OpenLink(error.kind().to_string())),
        Err(_) if may_outlive_handoff => {
            info!(
                event = "dependency.url_opener_still_running",
                section = "dependencies",
                initiator = "open_external_url",
                cause = "linux_opener_outlived_handoff_wait",
                trace_route = "open_external_url->xdg_open",
                "Linux URL opener is still running after the handoff wait"
            );
            Ok(())
        }
        Err(_) => Err(DepsError::OpenLink("browser handoff timed out".into())),
    }
}

fn open_url_allowed(url: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "https://github.com/hiddify/hiddify-app/releases/",
        "https://github.com/MetaCubeX/mihomo/releases/",
        "https://github.com/devlifeX/BiFlow",
        "https://raw.githubusercontent.com/devlifeX/BiFlow/",
    ];
    if PREFIXES.iter().any(|prefix| url.starts_with(prefix)) {
        return true;
    }
    // Catalog download pages are part of the shipped preset table, so the
    // allowlist can never drift from the buttons that use it.
    iran_split_config::PresetId::all().iter().any(|preset| {
        let downloads = preset.spec().downloads;
        url == downloads.linux || url == downloads.windows || url == downloads.macos
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_finds_homebrew_openvpn_without_path() {
        let mac = openvpn_candidates("macos");
        let linux = openvpn_candidates("linux");
        for expected in [
            "/opt/homebrew/opt/openvpn/sbin/openvpn",
            "/usr/local/opt/openvpn/sbin/openvpn",
            "/opt/homebrew/sbin/openvpn",
            "/usr/local/sbin/openvpn",
        ] {
            assert!(mac.iter().any(|path| path == Path::new(expected)));
            assert!(!linux.iter().any(|path| path == Path::new(expected)));
            let fixture = tempfile::tempdir().unwrap();
            let candidates: Vec<_> = mac
                .iter()
                .map(|path| fixture.path().join(path.strip_prefix("/").unwrap()))
                .collect();
            assert_eq!(first_existing(&candidates), None);
            let cli = fixture.path().join(expected.trim_start_matches('/'));
            fs::create_dir_all(cli.parent().unwrap()).unwrap();
            fs::write(&cli, "synthetic installation").unwrap();
            assert_eq!(first_existing(&candidates), Some(cli));
        }
    }

    #[test]
    fn zip_extraction_keeps_nested_files_inside_destination() {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["nested/mihomo.exe", "../outside.exe"] {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .expect("start ZIP entry");
            archive.write_all(b"payload").expect("write ZIP entry");
        }
        let bytes = archive.finish().expect("finish ZIP").into_inner();
        let root = tempfile::tempdir().expect("temporary root");
        let destination = root.path().join("extracted");

        extract_zip(&bytes, &destination).expect("extract ZIP");

        assert_eq!(
            fs::read(destination.join("nested/mihomo.exe")).expect("nested executable"),
            b"payload"
        );
        assert!(!root.path().join("outside.exe").exists());
    }

    #[test]
    fn catalogs_only_allow_official_release_hosts() {
        assert!(url_allowed(&hiddify_linux_appimage_url()));
        assert!(url_allowed(&mihomo_linux_url()));
        assert!(!url_allowed("https://example.com/hiddify"));
    }

    #[test]
    fn hiddify_downloads_and_manual_guide_use_5_9_15() {
        let release = "https://github.com/hiddify/hiddify-app/releases/download/v5.9.15";
        assert_eq!(
            hiddify_linux_appimage_url(),
            format!("{release}/Hiddify-Linux-x64.AppImage")
        );
        assert_eq!(
            hiddify_windows_portable_url(),
            format!("{release}/Hiddify-Windows-Portable-x64.zip")
        );
        assert_eq!(
            hiddify_windows_setup_url(),
            format!("{release}/Hiddify-Windows-Setup-x64.exe")
        );
        let guide = install_guide(DependencyId::Hiddify);
        assert_eq!(
            guide.download_url,
            if cfg!(target_os = "windows") {
                hiddify_windows_setup_url()
            } else if cfg!(target_os = "macos") {
                hiddify_macos_url()
            } else {
                hiddify_linux_appimage_url()
            }
        );
    }

    #[test]
    fn hiddify_portable_publishes_official_archive_layout_and_preserves_a_working_install() {
        let archive = |entries: &[&str]| {
            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for entry in entries {
                writer
                    .start_file(*entry, zip::write::SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(b"fixture").unwrap();
            }
            writer.finish().unwrap().into_inner()
        };
        let root = tempfile::tempdir().unwrap();
        let apps = root.path().join("apps");
        let destination = apps.join("Hiddify");
        let misplaced = destination.join("Hiddify").join("Hiddify.exe");
        fs::create_dir_all(misplaced.parent().unwrap()).unwrap();
        fs::write(&misplaced, b"old nested executable").unwrap();
        let bytes = archive(&["Hiddify/Hiddify.exe", "Hiddify/data/icudtl.dat"]);
        let installed = install_hiddify_portable(&bytes, &apps).unwrap();
        assert_eq!(installed, destination.join("Hiddify.exe"));
        assert_eq!(
            first_existing(&linux_windows_hiddify_candidates(root.path())),
            Some(installed.clone())
        );
        assert!(destination.join("data").join("icudtl.dat").is_file());
        assert!(!misplaced.exists());

        assert!(install_hiddify_portable(&archive(&["Hiddify/unrelated.exe"]), &apps).is_err());
        assert_eq!(fs::read(installed).unwrap(), b"fixture");
    }

    fn portable_archive() -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(
                "Hiddify/Hiddify.exe",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(b"new").unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn reinstalling_portable_hiddify_keeps_the_users_subscriptions() {
        for nested in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let apps = root.path().join("apps");
            let destination = apps.join("Hiddify");
            let owner = if nested {
                destination.join("Hiddify")
            } else {
                destination.clone()
            };
            let data = owner.join(HIDDIFY_PORTABLE_DATA);
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("db.sqlite"), b"subscriptions").unwrap();
            install_hiddify_portable(&portable_archive(), &apps).unwrap();
            let kept = destination.join(HIDDIFY_PORTABLE_DATA).join("db.sqlite");
            assert_eq!(fs::read(kept).unwrap(), b"subscriptions", "nested={nested}");
            assert_eq!(fs::read(destination.join("Hiddify.exe")).unwrap(), b"new");
        }
    }

    #[test]
    fn both_portable_data_folders_survive_a_reinstall() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("Hiddify");
        for (folder, text) in [
            (destination.clone(), "outer"),
            (destination.join("Hiddify"), "inner"),
        ] {
            let data = folder.join(HIDDIFY_PORTABLE_DATA);
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("db.sqlite"), text).unwrap();
        }
        install_hiddify_portable(&portable_archive(), root.path()).unwrap();
        for (folder, text) in [
            (HIDDIFY_PORTABLE_DATA.to_owned(), "outer"),
            (format!("{HIDDIFY_PORTABLE_DATA}.nested"), "inner"),
        ] {
            let kept = destination.join(folder).join("db.sqlite");
            assert_eq!(fs::read_to_string(kept).unwrap(), text);
        }
    }

    #[test]
    fn a_failed_data_move_restores_the_previous_folder() {
        let staging = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("Hiddify");
        let backup = staging.path().join("previous");
        fs::create_dir_all(destination.join(HIDDIFY_PORTABLE_DATA)).unwrap();
        fs::write(
            destination.join(HIDDIFY_PORTABLE_DATA).join("db.sqlite"),
            b"subscriptions",
        )
        .unwrap();
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join("old.txt"), b"old").unwrap();
        let cause = std::io::Error::other("locked");
        restore_previous_portable(staging, &destination, &backup, cause);
        assert!(destination.join("old.txt").is_file());
        assert!(destination
            .join(HIDDIFY_PORTABLE_DATA)
            .join("db.sqlite")
            .is_file());
    }

    #[test]
    fn macos_finds_the_application_and_ignores_a_stored_linux_file() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let home = root.path().join("home");
        fs::create_dir_all(data.join("bin")).unwrap();
        fs::write(data.join("bin").join("hiddify"), b"\x7fELF linux").unwrap();
        let binary = home
            .join("Applications")
            .join("Hiddify.app")
            .join("Contents")
            .join("MacOS")
            .join("Hiddify");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(&binary, b"app").unwrap();
        let candidates = macos_hiddify_candidates(&data, Some(&home));
        assert!(candidates.contains(&binary));
        assert!(!candidates.contains(&data.join("bin").join("hiddify")));
        assert!(candidates
            .iter()
            .all(|path| !path.to_string_lossy().contains("AppImage")));
        fs::write(
            data.join("bin").join("hiddify"),
            [0xcf, 0xfa, 0xed, 0xfe, 0, 0],
        )
        .unwrap();
        assert!(macos_hiddify_candidates(&data, Some(&home))
            .contains(&data.join("bin").join("hiddify")));
    }

    #[test]
    fn windows_gets_time_to_start_powershell() {
        assert!(browser_handoff_limit("windows") >= Duration::from_secs(20));
        assert_eq!(browser_handoff_limit("linux"), Duration::from_secs(5));
    }

    #[tokio::test]
    async fn a_failed_download_names_its_reason_but_not_the_address() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let url = format!("http://{address}/private-path");
        let error = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(&url)
            .send()
            .await
            .expect_err("nothing listens");
        let message = download_error(error);
        assert!(!message.contains("private-path"), "{message}");
        assert!(message.contains(": "), "{message}");
    }

    #[test]
    fn opens_biflow_repository_links() {
        assert!(open_url_allowed("https://github.com/devlifeX/BiFlow"));
        assert!(open_url_allowed(
            "https://github.com/devlifeX/BiFlow/releases/latest"
        ));
        assert!(!open_url_allowed("https://github.com/example/not-biflow"));
    }

    #[test]
    fn opens_the_platform_openvpn_download_with_the_native_launcher() {
        let downloads = iran_split_config::PresetId::Openvpn.spec().downloads;
        assert_eq!(downloads.macos, "https://formulae.brew.sh/formula/openvpn");
        assert_eq!(
            downloads.linux,
            "https://openvpn.net/community-docs/installing-openvpn/"
        );
        assert_eq!(downloads.windows, "https://openvpn.net/community/");
        for (platform, program, url) in [
            ("macos", "/usr/bin/open", downloads.macos),
            ("linux", "xdg-open", downloads.linux),
            ("windows", "powershell.exe", downloads.windows),
        ] {
            let command = external_url_command(url, platform).expect("catalog URL is allowed");
            assert_eq!(command.as_std().get_program(), program);
            if platform == "windows" {
                assert!(command.as_std().get_args().eq([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    WINDOWS_OPEN_URL_SCRIPT,
                ]));
                assert!(command.as_std().get_envs().any(|(name, value)| {
                    name == WINDOWS_URL_ENV && value.is_some_and(|value| value == url)
                }));
            } else {
                assert!(command.as_std().get_args().eq([url]));
            }
            assert!(external_url_command("https://example.com/openvpn", platform).is_err());
        }
    }

    #[tokio::test]
    async fn browser_handoff_reports_a_nonzero_exit_status() {
        let mut command = if cfg!(windows) {
            let mut command = tokio::process::Command::new("powershell.exe");
            command.args(["-NoProfile", "-NonInteractive", "-Command", "exit 7"]);
            command
        } else {
            let mut command = tokio::process::Command::new("sh");
            command.args(["-c", "exit 7"]);
            command
        };
        let failure =
            wait_for_browser_handoff(&mut command, std::env::consts::OS, Duration::from_secs(5))
                .await
                .unwrap_err();
        assert!(matches!(failure, DepsError::OpenLink(status) if status.contains('7')));
    }

    #[test]
    fn macos_happ_download_opens_the_publishers_universal_dmg() {
        let url = "https://github.com/Happ-proxy/happ-desktop/releases/latest/download/Happ.macOS.universal.dmg";
        assert_eq!(
            iran_split_config::PresetId::Happ.spec().downloads.macos,
            url
        );
        let command = external_url_command(url, "macos").expect("Happ DMG is allowlisted");
        assert_eq!(command.as_std().get_program(), "/usr/bin/open");
        assert!(command.as_std().get_args().eq([url]));
    }

    #[test]
    fn executable_extensions_are_case_insensitive() {
        assert!(has_extension("Hiddify.exe", "exe"));
        assert!(has_extension("Hiddify.EXE", "exe"));
        assert!(!has_extension("Hiddify.exe.zip", "exe"));
    }

    #[test]
    fn linux_install_paths_are_under_user_data() {
        let data = PathBuf::from("/tmp/biflow-user");
        let hiddify = linux_windows_hiddify_candidates(&data);
        assert!(hiddify.iter().any(|path| path.ends_with("Hiddify.AppImage")
            && path.parent().is_some_and(|parent| parent.ends_with("apps"))));
        assert_eq!(mihomo_candidates(&data)[0], mihomo_install_path(&data));
    }

    #[test]
    fn install_guides_name_biflow_paths() {
        let hiddify = install_guide(DependencyId::Hiddify);
        assert!(hiddify
            .download_url
            .starts_with("https://github.com/hiddify/hiddify-app/releases/"));
        assert!(!hiddify.steps.is_empty());
        let mihomo = install_guide(DependencyId::Mihomo);
        assert!(mihomo.download_url.contains("MetaCubeX/mihomo"));
        assert!(hiddify
            .steps
            .iter()
            .any(|step| step.contains("biflow") || step.contains("Hiddify")));
    }

    #[test]
    fn unknown_dependency_id_is_rejected() {
        assert!(DependencyId::parse("wireguard").is_err());
        assert_eq!(
            DependencyId::parse("hiddify").expect("id").as_str(),
            "hiddify"
        );
    }

    #[test]
    fn existing_binaries_in_data_dir_hide_install() {
        let directory = tempfile::tempdir().expect("dependency fixture");
        let data = directory.path();
        let hiddify = data.join(match std::env::consts::OS {
            "macos" => "apps/Hiddify.app/Contents/MacOS/Hiddify",
            "windows" => "apps/Hiddify/Hiddify.exe",
            _ => "apps/Hiddify.AppImage",
        });
        let mihomo = mihomo_install_path(data);
        fs::create_dir_all(hiddify.parent().expect("Hiddify directory")).expect("apps");
        fs::create_dir_all(mihomo.parent().expect("Mihomo directory")).expect("bin");
        fs::write(&hiddify, b"fixture").expect("hiddify");
        fs::write(mihomo, b"fixture").expect("mihomo");
        let status = dependency_status(data);
        let hiddify_status = status
            .iter()
            .find(|item| item.id == "hiddify")
            .expect("Hiddify status");
        assert!(hiddify_status.installed);
        assert_eq!(
            hiddify_status.path.as_deref().map(Path::new),
            Some(hiddify.as_path())
        );
        assert!(status
            .iter()
            .any(|item| item.id == "mihomo" && item.installed));
    }

    #[test]
    fn files_on_a_search_path_count_as_installed() {
        let dir = std::env::temp_dir().join(format!("biflow-path-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        fs::write(dir.join("hiddify"), b"ok").expect("hiddify");
        fs::write(dir.join("mihomo"), b"ok").expect("mihomo");
        let found = files_named_in(std::iter::once(dir.clone()), &["hiddify", "mihomo"]);
        fs::remove_dir_all(&dir).expect("cleanup path fixture");
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn bundled_wintun_is_optional_and_integrity_checked() {
        let directory = tempfile::tempdir().expect("tempdir");
        let bundled = directory.path().join("bundled");
        let dest = directory.path().join("bin");
        fs::create_dir_all(&bundled).expect("bundled");
        install_windows_wintun(&dest, &bundled).expect("missing wintun is skipped");
        assert!(!dest.join("wintun.dll").is_file());
        fs::write(bundled.join("wintun.dll"), b"not-wintun").expect("write");
        assert!(install_windows_wintun(&dest, &bundled).is_err());
    }

    #[test]
    fn bundled_linux_mihomo_is_verified_before_install() {
        let directory = tempfile::tempdir().expect("tempdir");
        let destination = directory.path().join("bin").join("mihomo");
        let bytes = b"\x7fELF bundled mihomo fixture";
        let expected = hex::encode(Sha256::digest(bytes));

        install_linux_mihomo_bytes(&destination, bytes, &expected).expect("install");

        assert_eq!(fs::read(destination).expect("installed bytes"), bytes);
    }

    #[test]
    fn dependency_paths_join_components_separately() {
        let data = PathBuf::from("data");
        assert_eq!(
            mihomo_install_path(&data),
            data.join("bin").join(mihomo_file_name())
        );
        let source = include_str!("deps.rs");
        assert!(!source.contains(".join(\"bin/"));
        assert!(!source.contains(".join(\"apps/"));
        assert!(!source.contains(".join(\"Hiddify/"));
        assert!(!source.contains(".join(\".local/"));
        assert!(!source.contains(".join(\"Programs/"));
    }
}
