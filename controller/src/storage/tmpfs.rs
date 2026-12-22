// Copyright 2024 Stellar-K8s Contributors
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
use std::fmt;
use std::io::Error as IOError;
use std::path::{Path, PathBuf};

/// Errors that can occur while managing a tmpfs volume.
#[derive(Debug)]
pub enum TmpfsError {
    /// The requested mount point is not an absolute path.
    NotAbsolutePath(PathBuf),
    /// The mount point already exists and is not a directory.
    NotADirectory(PathBuf),
    /// The mount point already exists and is not empty.
    DirectoryNotEmpty(PathBuf),
    /// The underlying filesystem operation failed.
    IOError(IOError),
    /// The mount was attempted with an invalid size limit.
    InvalidSize(u64),
    /// The mount was attempted with an invalid mode.
    InvalidMode(u32),
    /// The mount was attempted with an invalid user or group id.
    InvalidOwnership { uid: u32, gid: u32 },
}

impl fmt::Display for TmpfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TmpfsError::NotAbsolutePath(p) => {
                write!(f, "tmpfs mount point must be absolute: {}", p.display())
            }
            TmpfsError::NotADirectory(p) => {
                write!(f, "tmpfs mount point is not a directory: {}", p.display())
            }
            TmpfsError::DirectoryNotEmpty(p) => {
                write!(f, "tmpfs mount point is not empty: {}", p.display())
            }
            TmpfsError::IOError(e) => write!(f, "tmpfs IO error: {}", e),
            TmpfsError::InvalidSize(s) => {
                write!(f, "tmpfs mount size must be greater than zero, got {}", s)
            }
            TmpfsError::InvalidMode(m) => {
                write!(
                    f,
                    "tmpfs mount mode must be between 0000 and 0777, got {:o}",
                    m
                )
            }
            TmpfsError::InvalidOwnership { uid, gid } => {
                write!(f, "tmpfs mount ownership invalid: uid={} gid={}", uid, gid)
            }
        }
    }
}

impl std::error::Error for TmpfsError {}

impl From<IOError> for TmpfsError {
    fn from(e: IOError) -> Self {
        TmpfsError::IOError(e)
    }
}

/// The default size of an ephemeral tmpfs volume used for secret injection.
/// 16 MiB is enough for validator keys and metadata while keeping the RAM footprint small.
pub const DEFAULT_TMPFS_SIZE_BYTES: u64 = 16 * 1024 * 1024;

/// The default permission mode for the tmpfs mount point.
/// 0700 ensures only the owner can read/write/execute, preventing other containers
/// or users on the host from inspecting the decrypted payload.
pub const DEFAULT_TMPFS_MODE: u32 = 0o700;

/// Represents a tmpfs volume that has been mounted into the node's RAM.
/// The volume is automatically unmounted and cleaned up when this structure is dropped.
#[derive(Debug)]
pub struct TmpfsVolume {
    mount_point: PathBuf,
    size_bytes: u64,
    mode: u32,
    owner_uid: u32,
    owner_gid: u32,
    mounted: bool,
}

impl TmpfsVolume {
    /// Creates and mounts a new ephemeral tmpfs volume at the given path.
    ///
    /// The mount point directory is created if it does not already exist. If it exists,
    /// it must be an empty directory to avoid leaking pre-existing data into the volume.
    pub fn new(
        mount_point: impl AsRef<Path>,
        size_bytes: u64,
        mode: u32,
        owner_uid: u32,
        owner_gid: u32,
    ) -> Result<Self, TmpfsError> {
        let mount_point = mount_point.as_ref().to_path_buf();

        if !mount_point.is_absolute() {
            return Err(TmpfsError::NotAbsolutePath(mount_point));
        }

        if size_bytes == 0 {
            return Err(TmpfsError::InvalidSize(size_bytes));
        }

        if mode > 0o777 {
            return Err(TmpfsError::InvalidMode(mode));
        }

        if owner_uid == 0 && owner_gid == 0 {
            return Err(TmpfsError::InvalidOwnership {
                uid: owner_uid,
                gid: owner_gid,
            });
        }

        if let Ok(metadata) = std::fs::symlink_metadata(&mount_point) {
            if !metadata.is_dir() {
                return Err(TmpfsError::NotADirectory(mount_point));
            }
            let mut entries = std::fs::read_dir(&mount_point)?.peekable();
            if entries.next().is_some() {
                return Err(TmpfsError::DirectoryNotEmpty(mount_point));
            }
        } else {
            std::fs::create_dir_all(&mount_point)?;
        }

        // Set the mount point permissions before mounting so the volume is never
        // accessible with looser permissions.
        set_permissions(&mount_point, mode, owner_uid, owner_gid)?;

        // Mount the tmpfs volume. The `mount` syscall is issued via the `libc`
        // interface.
        mount_tmpfs(&mount_point, size_bytes)?;

        // Re-apply the permissions after mounting. The tmpfs defaults are
        // often 0755 and we want to ensure the configured mode is effective.
        if let Err(err) = set_permissions(&mount_point, mode, owner_uid, owner_gid) {
            let _ = unmount_tmpfs(&mount_point);
            return Err(err);
        }

        Ok(Self {
            mount_point,
            size_bytes,
            mode,
            owner_uid,
            owner_gid,
            mounted: true,
        })
    }

    /// Returns the path where the tmpfs volume is mounted.
    pub fn mount_point(&self) -> &Path {
        &self.mount_point
    }

    /// Returns the configured size of the tmpfs volume in bytes.
    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// Returns the configured permission mode of the tmpfs mount point.
    pub fn mode(&self) -> u32 {
        self.mode
    }

    /// Returns the configured owner UID of the tmpfs mount point.
    pub fn owner_uid(&self) -> u32 {
        self.owner_uid
    }

    /// Returns the configured owner GID of the tmpfs mount point.
    pub fn owner_gid(&self) -> u32 {
        self.owner_gid
    }

    /// Returns true if the volume is currently mounted.
    pub fn is_mounted(&self) -> bool {
        self.mounted
    }

    /// Writes a decrypted payload into the tmpfs volume.
    ///
    /// The file is created with the configured mode and ownership so that only
    /// the intended consumer can read it. The content is written atomically to
    /// avoid leaving a partially written file in the RAM disk.
    pub fn write_payload(&self, name: &str, payload: &[u8]) -> Result<PathBuf, TmpfsError> {
        if name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || name == "."
            || name == ".."
        {
            return Err(TmpfsError::IOError(IOError::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid payload file name: {name}"),
            )));
        }

        if !self.mounted {
            return Err(TmpfsError::IOError(IOError::new(
                std::io::ErrorKind::NotConnected,
                "tmpfs volume is not mounted",
            )));
        }

        let target = self.mount_point.join(name);
        let tmp_target = self.mount_point.join(format!(".{name}.tmp"));

        // Write to a temporary file first, then rename into place. This guarantees
        // that consumers never observe a partially written payload.
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(self.mode)
                .open(&tmp_target)?;
            file.write_all(payload)?;
            file.sync_all()?;
        }

        // Ensure the temporary file has the correct ownership and mode before
        // it is renamed into place.
        set_permissions(&tmp_target, self.mode, self.owner_uid, self.owner_gid)?;

        std::fs::rename(&tmp_target, &target)?;

        Ok(target)
    }

    /// Securely wipes and unmounts the tmpfs volume.
    ///
    /// This is called automatically when the volume is dropped, but may also be
    // called explicitly by the operator during shutdown.
    pub fn unmount(&mut self) -> Result<(), TmpfsError> {
        if !self.mounted {
            return Ok(());
        }

        // Wipe any files that may remain in the volume before unmounting. While
        // tmpfs content is volatile, explicitly zeroing it minimizes the window
        // during which a memory dump could expose the payload.
        wipe_directory(&self.mount_point);

        // Unmount the tmpfs volume.
        unmount_tmpfs(&self.mount_point)?;

        // Remove the now-empty mount point directory.
        let _ = std::fs::remove_dir(&self.mount_point);

        self.mounted = false;
        Ok(())
    }
}

impl Drop for TmpfsVolume {
    fn drop(&mut self) {
        if self.mounted {
            // Best-effort cleanup. Errors are ignored because drop cannot return
            // a result.
            wipe_directory(&self.mount_point);
            if unmount_tmpfs(&self.mount_point).is_ok() {
                let _ = std::fs::remove_dir(&self.mount_point);
            }
            self.mounted = false;
        }
    }
}

/// Sets the permissions and ownership of a path using the posix syscalls.
/// This is necessary because the tmpfs mount must be locked down before and
/// after mounting to prevent access from other containers or host users.
fn set_permissions(path: &Path, mode: u32, uid: u32, gid: u32) -> Result<(), TmpfsError> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    let metadata = std::fs::metadata(path)?;
    let mut perms = metadata.permissions();
    perms.set_mode(mode);
    std::fs::set_permissions(path, perms)?;

    // Change ownership using the libc chown call. We only do this when the
    // current process has the privilege to do so; otherwise we leave the owner
    // as-is and rely on the mode to restrict access.
    let current_uid = unsafe { libc::geteuid() };
    if current_uid == 0 || current_uid == uid {
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|e| IOError::new(std::io::ErrorKind::InvalidInput, e))?;
        let ret = unsafe { libc::chown(c_path.as_ptr(), uid as libc::uid_t, gid as libc::gid_t) };
        if ret != 0 {
            return Err(TmpfsError::IOError(IOError::last_os_error()));
        }
    }

    Ok(())
}

/// Mounts a tmpfs volume at the given path with the specified size limit.
/// The mount is performed using the libc mount(2) syscall with the tmpfs filesystem
/// type and the size option. This ensures the payload is never written to a
/// persistent disk.
fn mount_tmpfs(mount_point: &Path, size_bytes: u64) -> Result<(), TmpfsError> {
    use std::os::unix::ffi::OsStrExt;
    let source = std::ffi::CString::new("tmpfs")
        .map_err(|e| IOError::new(std::io::ErrorKind::InvalidInput, e))?;
    let target = std::ffi::CString::new(mount_point.as_os_str().as_bytes())
        .map_err(|e| IOError::new(std::io::ErrorKind::InvalidInput, e))?;
    let fstype = std::ffi::CString::new("tmpfs")
        .map_err(|e| IOError::new(std::io::ErrorKind::InvalidInput, e))?;
    let options = std::ffi::CString::new(format!("size={},mode=0700", size_bytes))
        .map_err(|e| IOError::new(std::io::ErrorKind::InvalidInput, e))?;

    // Do not permit setuid binaries or device nodes on the secrets filesystem.
    let ret = unsafe {
        libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            fstype.as_ptr(),
            (libc::MS_NOSUID | libc::MS_NODEV) as libc::c_ulong,
            options.as_ptr() as *const libc::c_void,
        )
    };

    if ret != 0 {
        return Err(TmpfsError::IOError(IOError::last_os_error()));
    }

    Ok(())
}

/// Unmounts the tmpfs volume at the given path.
fn unmount_tmpfs(mount_point: &Path) -> Result<(), TmpfsError> {
    use std::os::unix::ffi::OsStrExt;
    let target = std::ffi::CString::new(mount_point.as_os_str().as_bytes())
        .map_err(|e| IOError::new(std::io::ErrorKind::InvalidInput, e))?;

    // Lazy unmount: detach the filesystem from the namespace and clean up
    // once the last reference is dropped.
    let ret = unsafe { libc::umount2(target.as_ptr(), libc::MNT_DETACH) };

    if ret != 0 {
        return Err(TmpfsError::IOError(IOError::last_os_error()));
    }

    Ok(())
}

/// Recursively wipes the contents of a directory by overwriting each file with
/// zeroes before removing it. This minimizes the chance of sensitive data
/// being recovered from a memory dump after the volume is unmounted.
fn wipe_directory(dir: &Path) {
    if !dir.exists() {
        return;
    }

    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            wipe_directory(&path);
            let _ = std::fs::remove_dir(&path);
        } else {
            if file_type.is_file() {
                wipe_file(&path);
            }
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Overwrites a file with zeroes and then truncates it to zero length.
fn wipe_file(path: &Path) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let metadata = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return,
    };

    if !metadata.is_file() {
        return;
    }
    let len = metadata.len() as usize;
    if len == 0 {
        return;
    }

    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(f) => f,
        Err(_) => return,
    };

    // Write zeroes in chunks to avoid allocating a large buffer for big files.
    const CHUNK: usize = 4096;
    let zeros = vec![0u8; CHUNK];
    let mut remaining = len;
    while remaining > 0 {
        let to_write = std::cmp::min(remaining, CHUNK as usize);
        if file.write_all(&zeros[..to_write]).is_err() {
            return;
        }
        remaining -= to_write as usize;
    }

    let _ = file.flush();
    let _ = file.set_len(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn rejects_relative_mount_point() {
        let err = TmpfsVolume::new(
            PathBuf::from("relative/path"),
            DEFAULT_TMPFS_SIZE_BYTES,
            DEFAULT_TMPFS_MODE,
            1000,
            1000,
        )
        .unwrap_err();
        assert!(matches!(err, TmpfsError::NotAbsolutePath(_)));
    }

    #[test]
    fn rejects_zero_size() {
        let err = TmpfsVolume::new(
            PathBuf::from("/tmp/secrets"),
            0,
            DEFAULT_TMPFS_MODE,
            1000,
            1000,
        )
        .unwrap_err();
        assert!(matches!(err, TmpfsError::InvalidSize(0)));
    }

    #[test]
    fn rejects_invalid_mode() {
        let err = TmpfsVolume::new(
            PathBuf::from("/tmp/secrets"),
            DEFAULT_TMPFS_SIZE_BYTES,
            0o1000,
            1000,
            1000,
        )
        .unwrap_err();
        assert!(matches!(err, TmpfsError::InvalidMode(_)));
    }

    #[test]
    fn rejects_root_ownership() {
        let err = TmpfsVolume::new(
            PathBuf::from("/tmp/secrets"),
            DEFAULT_TMPFS_SIZE_BYTES,
            DEFAULT_TMPFS_MODE,
            0,
            0,
        )
        .unwrap_err();
        assert!(matches!(err, TmpfsError::InvalidOwnership { .. }));
    }

    #[test]
    fn rejects_directory_with_content() {
        let dir = tempfile::tempdir().unwrap();
        let mount_point = dir.path().join("mount");
        std::fs::create_dir_all(&mount_point).unwrap();
        std::fs::write(mount_point.join("existing"), b"data").unwrap();

        let err = TmpfsVolume::new(
            &mount_point,
            DEFAULT_TMPFS_SIZE_BYTES,
            DEFAULT_TMPFS_MODE,
            1000,
            1000,
        )
        .unwrap_err();
        assert!(matches!(err, TmpfsError::DirectoryNotEmpty(_)));
    }

    #[test]
    fn rejects_non_directory_mount_point() {
        let dir = tempfile::tempdir().unwrap();
        let mount_point = dir.path().join("not_a_dir");
        std::fs::write(&mount_point, b"data").unwrap();

        let err = TmpfsVolume::new(
            &mount_point,
            DEFAULT_TMPFS_SIZE_BYTES,
            DEFAULT_TMPFS_MODE,
            1000,
            1000,
        )
        .unwrap_err();
        assert!(matches!(err, TmpfsError::NotADirectory(_)));
    }

    #[test]
    fn rejects_payload_name_with_separators() {
        // This test does not actually mount a tmpfs volume, it only exercises
        // the name validation logic via a mocked volume.
        let volume = TmpfsVolume {
            mount_point: PathBuf::from("/tmp/secrets"),
            size_bytes: DEFAULT_TMPFS_SIZE_BYTES,
            mode: DEFAULT_TMPFS_MODE,
            owner_uid: 1000,
            owner_gid: 1000,
            mounted: false,
        };

        assert!(volume.write_payload("../escape", b"data").is_err());
        assert!(volume.write_payload("sub/dir/file", b"data").is_err());
        assert!(volume.write_payload("", b"data").is_err());
    }
}
