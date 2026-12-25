//! File move / rename refactoring: reference updates from the language
//! servers, the move itself (one undoable step) and its undo.
use crate::Host;
use ide_command::command;

use ide_core::{IdeResult, RequestId, WorkspaceEdit};
use ide_lsp::types::FileRenameEdits;
use ide_workspace::{FileMove, UndoOutcome};
use std::collections::HashSet;
use std::path::PathBuf;

use super::blocking;

fn pairs(moves: &[FileMove]) -> Vec<(PathBuf, PathBuf)> {
    moves.iter().map(|m| (m.from.to_path_buf(), m.to.to_path_buf())).collect()
}

/// Tells the version control backend of each destination about the moves: a checkout
/// (Subversion) records them so history follows the files, Git moves their index entries when
/// both ends are in the same repository (a nested one owns its files, not the enclosing one).
/// With `only`, Git moves just the selected entries. Returns where those entries went.
pub(crate) fn record_moves(
    project: &crate::Project,
    moves: &[(PathBuf, PathBuf)],
    only: Option<&HashSet<PathBuf>>,
) -> HashSet<PathBuf> {
    let mut moved = HashSet::new();
    for (from, to) in moves {
        let source = project.with_backend_of(from, |r| Ok(r.root().to_path_buf())).ok();
        let Ok(recorded) = project.with_backend_of(to, |r| {
            Ok(match r.as_git() {
                Some(git) if project.is_trusted() && source.as_deref() == Some(r.root()) => {
                    git.move_index_entries(from, to, only)
                }
                Some(_) => Ok(Vec::new()),
                None => r.file_moved(from, to).map(|()| Vec::new()),
            })
        }) else {
            continue;
        };
        match recorded {
            Ok(paths) => moved.extend(paths),
            Err(e) => {
                tracing::warn!("vcs file_moved {} → {}: {e}", from.display(), to.display());
                project.sink.emit(ide_core::IdeEvent::Notify {
                    level: ide_core::event::NotifyLevel::Error,
                    title: "Could not update version control for the moved files".into(),
                    body: Some(e.message),
                });
            }
        }
    }
    moved
}

/// Cancellable `workspace/willRenameFiles` on every interested language server.
#[command(trust = always)]
pub async fn refactor_file_move_edits(
    host: &Host,
    window: &str,
    request: RequestId,
    moves: Vec<FileMove>,
) -> IdeResult<FileRenameEdits> {
    let project = host.project(window)?;
    let token = host.begin_request(request);
    let result = async {
        let mut result = project.lsp.will_rename_files(&pairs(&moves), token.clone()).await?;
        blocking(move || {
            if token.is_cancelled() {
                return Err(ide_core::IdeError::cancelled());
            }
            project.documents.prepare_workspace_edit(&mut result.edit)?;
            Ok(result)
        })
        .await
    }
    .await;
    host.end_request(request);
    result
}

/// Applies `edit` (from [`refactor_file_move_edits`], possibly empty), moves the
/// files and notifies the servers. Returns the id for [`refactor_undo_file_move`].
#[command(trust = always)]
pub async fn refactor_move_files(
    host: &Host,
    window: &str,
    moves: Vec<FileMove>,
    edit: WorkspaceEdit,
    label: String,
) -> IdeResult<u32> {
    let project = host.project(window)?;
    let p = project.clone();
    let moved = moves.clone();
    let primary = pairs(&moves);
    let id = blocking(move || {
        let apply = |e: &WorkspaceEdit| p.documents.apply_file_move_edits(e);
        p.moves.perform(&p.documents, Some(&p.history), &moved, &edit, &label, &apply)
    })
    .await?;
    let p = project.clone();
    blocking(move || {
        let moved = record_moves(&p, &primary, None);
        let mut index_moves = p.index_moves.lock();
        index_moves.insert(id, moved);
        index_moves.retain(|id, _| p.moves.can_undo(*id));
        Ok(())
    })
    .await?;
    project.lsp.did_rename_files(&pairs(&moves));
    Ok(id)
}

/// Undoes a file move: moves back and reverts the reference updates.
#[command(trust = always)]
pub async fn refactor_undo_file_move(host: &Host, window: &str, id: u32) -> IdeResult<UndoOutcome> {
    let project = host.project(window)?;
    let p = project.clone();
    let outcome = blocking(move || {
        let outcome = p.moves.undo(&p.documents, id)?;
        // The moves made to take them back (`from` is where the refactoring put the file). Only
        // the index entries the refactoring carried go back: one already at `from` stays.
        let carried = p.index_moves.lock().remove(&id).unwrap_or_default();
        record_moves(&p, &pairs(&outcome.moves), Some(&carried));
        Ok(outcome)
    })
    .await?;
    project.lsp.did_rename_files(&pairs(&outcome.moves));
    Ok(outcome)
}

/// "Search in comments and strings": textual occurrences of the moved files'
/// names, qualified names and paths (before the move). Cancellable.
#[command(trust = always)]
pub async fn refactor_file_move_text_edits(
    host: &Host,
    window: &str,
    request: RequestId,
    moves: Vec<FileMove>,
) -> IdeResult<WorkspaceEdit> {
    let project = host.project(window)?;
    let token = host.begin_request(request);
    let cancel = token.clone();
    let result = blocking(move || {
        let replacements = ide_workspace::text_refs::move_replacements(&project.root, &project.roots(), &moves);
        let mut edit = ide_workspace::text_refs::find_text_occurrences(
            &project.root,
            &project.exclude_globs(),
            &replacements,
            &|| cancel.is_cancelled(),
        );
        if cancel.is_cancelled() {
            return Err(ide_core::IdeError::cancelled());
        }
        project.documents.prepare_workspace_edit(&mut edit)?;
        Ok(edit)
    })
    .await;
    host.end_request(request);
    result
}

ide_command::domain!(
    refactor:
    refactor_file_move_edits,
    refactor_file_move_text_edits,
    refactor_move_files,
    refactor_undo_file_move,
);
