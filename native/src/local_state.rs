//! Serialize short read/compare/replace operations across native windows without blocking a frame.
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

pub(super) fn try_lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: this descriptor belongs to a live File. Closing it releases the advisory lock.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(file)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_second_writer_can_retry_on_release_and_lock_paths_cannot_be_redirected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.lock");
        let first = try_lock(&path).unwrap();
        assert_eq!(try_lock(&path).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        drop(first);
        drop(try_lock(&path).unwrap());
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(path, &link).unwrap();
        assert!(try_lock(&link).is_err());
    }
}
