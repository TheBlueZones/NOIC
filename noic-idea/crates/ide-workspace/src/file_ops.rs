//! Atomic multi-file moves with conflict detection and rollback.

use crate::FileMove;
use ide_core::{IdeError, IdeResult};
use std::path::{Path, PathBuf};

pub use ide_vfs::{copy, delete, delete_permanently, rename};

fn path_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    return path.to_string_lossy().replace('\\', "/").to_lowercase().into();
    #[cfg(not(windows))]
    path.to_path_buf()
}

pub(crate) fn validate_moves(moves: &[FileMove]) -> IdeResult<()> {
    let mut sources = std::collections::HashSet::new();
    let mut targets = std::collections::HashSet::new();
    for m in moves {
        ide_vfs::validate_rename(&m.from, &m.to)?;
        let from = path_key(&m.from);
        let to = path_key(&m.to);
        if to != from && to.starts_with(&from) {
            return Err(IdeError::invalid("Cannot move a directory into itself"));
        }
        if !sources.insert(from) || !targets.insert(to) {
            return Err(IdeError::invalid("Duplicate source or destination in file operation"));
        }
    }
    Ok(())
}

pub(crate) fn move_files(moves: &[FileMove]) -> IdeResult<()> {
    execute_moves(moves, &ide_vfs::rename)
}

/// Executes an expanded batch. Rollback never overwrites a newly occupied path;
/// failures report where the caller can recover the remaining files.
pub(crate) fn execute_moves(moves: &[FileMove], rename: &dyn Fn(&Path, &Path) -> IdeResult<()>) -> IdeResult<()> {
    validate_moves(moves)?;
    for (i, m) in moves.iter().enumerate() {
        if let Err(mut error) = rename(&m.from, &m.to) {
            for done in moves[..i].iter().rev() {
                if let Err(rollback) =
                    ide_vfs::validate_rename(&done.to, &done.from).and_then(|()| rename(&done.to, &done.from))
                {
                    error.message.push_str(&format!(
                        "; rollback {} -> {} failed: {rollback}",
                        done.to.display(),
                        done.from.display()
                    ));
                }
            }
            return Err(error);
        }
    }
    Ok(())
}
