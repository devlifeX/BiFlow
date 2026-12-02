//! Decides which `OpenVPN` executable the helper may run as root or SYSTEM.
//!
//! The path arrives over IPC from an unprivileged desktop process. Running
//! whatever it names would hand that user's account full control of the
//! machine, so only an administrator-installed `openvpn` is accepted: the file
//! and every directory above it must be writable by administrators alone
//! (ADR 0141).

use super::HelperServiceError;
use std::path::{Path, PathBuf};

/// Returns the canonical path of a configured executable, or why it is refused.
pub(crate) fn trusted_openvpn(path: &Path) -> Result<PathBuf, HelperServiceError> {
    let refuse = |reason: &str| Err(HelperServiceError::SideTunnel(reason.to_owned()));
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return refuse("the openvpn executable is unreadable");
    };
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return refuse("the openvpn executable must be a regular, non-symlink file");
    }
    let Ok(canonical) = path.canonicalize() else {
        return refuse("the openvpn executable is unreadable");
    };
    if !has_openvpn_name(&canonical) {
        return refuse("the openvpn executable must be named openvpn");
    }
    if !administrators_only(&canonical) {
        return refuse(
            "the openvpn executable must be installed where only an administrator can change it",
        );
    }
    Ok(canonical)
}

fn has_openvpn_name(path: &Path) -> bool {
    let expected = if cfg!(windows) {
        "openvpn.exe"
    } else {
        "openvpn"
    };
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case(expected)
            } else {
                name == expected
            }
        })
}

#[cfg(unix)]
fn administrators_only(canonical: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    canonical.ancestors().all(|part| {
        std::fs::symlink_metadata(part)
            .is_ok_and(|metadata| root_controlled(metadata.uid(), metadata.mode()))
    })
}

/// A sticky world-writable directory such as `/tmp` still lets its owner swap
/// the entry, so the sticky bit does not make it acceptable.
#[cfg(unix)]
fn root_controlled(uid: u32, mode: u32) -> bool {
    uid == 0 && mode & 0o022 == 0
}

#[cfg(windows)]
fn administrators_only(canonical: &Path) -> bool {
    under_program_files(&canonical.to_string_lossy())
}

/// `Program Files` grants ordinary users read and execute only. The roots are
/// literal because the helper must not take them from a caller's environment.
#[cfg(any(windows, test))]
fn under_program_files(canonical: &str) -> bool {
    let path = canonical
        .strip_prefix(r"\\?\")
        .unwrap_or(canonical)
        .to_ascii_lowercase();
    [r"c:\program files\", r"c:\program files (x86)\"]
        .iter()
        .any(|root| path.starts_with(root))
        && !path.split('\\').any(|part| part == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_files_is_the_only_windows_location() {
        assert!(under_program_files(
            r"\\?\C:\Program Files\OpenVPN\bin\openvpn.exe"
        ));
        assert!(under_program_files(
            r"C:\Program Files (x86)\OpenVPN\bin\openvpn.exe"
        ));
        for path in [
            r"\\?\C:\Users\me\openvpn.exe",
            r"C:\ProgramData\openvpn.exe",
            r"C:\Program Files Evil\openvpn.exe",
            r"C:\Program Files\..\Users\me\openvpn.exe",
            r"\\server\share\Program Files\openvpn.exe",
        ] {
            assert!(!under_program_files(path), "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_user_writable_file_or_directory_is_not_trusted() {
        assert!(root_controlled(0, 0o100_755));
        assert!(!root_controlled(1_000, 0o100_755));
        assert!(!root_controlled(0, 0o100_775));
        assert!(!root_controlled(0, 0o041_777));
        let directory = tempfile::tempdir().expect("tempdir");
        let file = directory.path().join("openvpn");
        std::fs::write(&file, b"fixture").expect("fixture");
        let error = trusted_openvpn(&file).expect_err("user-owned file refused");
        assert!(error.to_string().contains("only an administrator"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn another_system_program_is_not_openvpn() {
        let shell = Path::new("/usr/bin/env");
        if shell.is_file() && !shell.is_symlink() {
            let error = trusted_openvpn(shell).expect_err("wrong program");
            assert!(error.to_string().contains("named openvpn"));
        }
    }
}
