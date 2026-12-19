//! A three-way comparison of text already supplied by the workbench. No file I/O lives here.
use similar::{DiffTag, TextDiff};
use std::{ops::Range, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Draft,
    Disk,
}

struct Edit {
    side: Side,
    span: Range<usize>,
    replacement: String,
}

pub(super) struct Conflict {
    offset: usize,
    pub line: usize,
    pub old: String,
    pub draft: String,
    pub disk: String,
    pub choice: Option<Side>,
}

#[derive(Default)]
pub(super) struct Proposal {
    shared: String,
    pub conflicts: Vec<Conflict>,
}

// Keep selection and copying available even when producing a patch would monopolize the UI.
fn bounded(source: &str) -> bool {
    source.len() <= 1_048_576 && source.split_inclusive('\n').nth(32_000).is_none()
}

pub(super) fn comparison(old: &str, new: &str) -> Option<String> {
    if !bounded(old) || !bounded(new) {
        return None;
    }
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(40))
        .diff_lines(old, new);
    Some(diff.unified_diff().context_radius(3).to_string())
}

fn changes(base: &[&str], other: &str, side: Side) -> Vec<Edit> {
    let lines: Vec<_> = other.split_inclusive('\n').collect();
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(40))
        .diff_slices(base, &lines);
    diff.ops()
        .iter()
        .filter(|op| op.tag() != DiffTag::Equal)
        .map(|op| Edit {
            side,
            span: op.old_range(),
            replacement: lines[op.new_range()].concat(),
        })
        .collect()
}

fn version(base: &[&str], region: Range<usize>, edits: &[Edit], side: Side) -> String {
    let mut pos = region.start;
    let mut result = String::new();
    for edit in edits.iter().filter(|e| e.side == side) {
        result.extend(base[pos..edit.span.start].iter().copied());
        result.push_str(&edit.replacement);
        pos = edit.span.end;
    }
    result.extend(base[pos..region.end].iter().copied());
    result
}

impl Proposal {
    pub fn build(base: &str, draft: &str, disk: &str) -> Option<Self> {
        if ![base, draft, disk].into_iter().all(bounded) {
            return None;
        }
        let lines: Vec<_> = base.split_inclusive('\n').collect();
        let mut edits = changes(&lines, draft, Side::Draft);
        edits.extend(changes(&lines, disk, Side::Disk));
        edits.sort_by_key(|e| e.span.start);
        let mut merged = Self::default();
        let mut pos = 0;
        let mut rest = edits.as_slice();
        while let Some(first) = rest.first() {
            let mut region = first.span.clone();
            let mut count = 1;
            // Overlap is transitive. At EOF a removed newline and a concurrent append would
            // otherwise join the last two lines without giving the user a choice.
            let unterminated = |e: &Edit| !e.replacement.is_empty() && !e.replacement.ends_with('\n');
            let mut partial = unterminated(first);
            for next in &rest[1..] {
                let at = next.span.start;
                if at > region.end || (at == region.end && at != region.start && !partial) {
                    break;
                }
                region.end = region.end.max(next.span.end);
                partial |= unterminated(next);
                count += 1;
            }
            let group = &rest[..count];
            rest = &rest[count..];
            merged.shared.extend(lines[pos..region.start].iter().copied());
            let mine = version(&lines, region.clone(), group, Side::Draft);
            let theirs = version(&lines, region.clone(), group, Side::Disk);
            let old = lines[region.clone()].concat();
            if mine == old {
                merged.shared.push_str(&theirs);
            } else if theirs == old || mine == theirs {
                merged.shared.push_str(&mine);
            } else {
                merged.conflicts.push(Conflict {
                    offset: merged.shared.len(),
                    line: region.start + 1,
                    old,
                    draft: mine,
                    disk: theirs,
                    choice: None,
                });
            }
            pos = region.end;
        }
        merged.shared.extend(lines[pos..].iter().copied());
        Some(merged)
    }

    pub fn result(&self) -> Option<String> {
        let mut out = String::with_capacity(self.shared.len());
        let mut pos = 0;
        for conflict in &self.conflicts {
            out.push_str(&self.shared[pos..conflict.offset]);
            let replacement = match conflict.choice? {
                Side::Draft => &conflict.draft,
                Side::Disk => &conflict.disk,
            };
            out.push_str(replacement);
            pos = conflict.offset;
        }
        out.push_str(&self.shared[pos..]);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(base: &str, draft: &str, disk: &str, expected: &str) {
        for (left, right) in [(draft, disk), (disk, draft)] {
            let proposal = Proposal::build(base, left, right).unwrap();
            assert_eq!(proposal.conflicts.len(), 0, "{left:?} vs {right:?}");
            assert_eq!(proposal.result().as_deref(), Some(expected));
        }
    }

    #[test]
    fn independent_changes_are_symmetric_and_keep_the_final_line_break_status() {
        clean("a\nb\nc", "A\nb\nc", "a\nb\nC\n", "A\nb\nC\n");
        clean("a\nb\n", "A\nb\n", "a\nB\n", "A\nB\n");
        clean("一\n二\n三\n", "一\n三\n", "序\n一\n二\n三\n", "序\n一\n三\n");
        clean("a\nb\nc\n", "A\nb\nc\n", "a\nb\nc\nx", "A\nb\nc\nx");
        clean("a\nb\nc\n", "a\nb\n", "a\nX\nc\n", "a\nX\n");
        clean("a\nb\nc\n", "a\nb\nc\n", "", "");
    }

    #[test]
    fn identical_concurrent_insertions_are_not_duplicated() {
        clean("a\nb\nc\n", "✨\na\nb\nc\n", "✨\na\nb\nC\n", "✨\na\nb\nC\n");
        clean("a\n", "a\nb", "a\nb", "a\nb");
        clean("", "note", "note", "note");
    }

    #[test]
    fn collisions_require_explicit_choices_per_region_and_can_be_revisited() {
        let base = "一\n二\n三\n四\n五\n六\n";
        let draft = "甲\n二\n三\n四\nA\n六\n";
        let disk = "乙\n二\n三\n四\nB\n六\n尾部";
        let mut proposal = Proposal::build(base, draft, disk).unwrap();
        assert_eq!(proposal.conflicts.len(), 2);
        assert_eq!(proposal.conflicts[0].line, 1);
        assert_eq!(proposal.conflicts[0].old, "一\n");
        assert_eq!(proposal.conflicts[1].line, 5);
        assert!(proposal.result().is_none());
        proposal.conflicts[0].choice = Some(Side::Draft);
        assert!(proposal.result().is_none());
        proposal.conflicts[1].choice = Some(Side::Disk);
        assert_eq!(proposal.result().unwrap(), "甲\n二\n三\n四\nB\n六\n尾部");
        proposal.conflicts[0].choice = Some(Side::Disk);
        assert_eq!(proposal.result().unwrap(), disk);
    }

    #[test]
    fn insertion_deletion_overlap_and_removed_eof_cannot_silently_join_or_erase_lines() {
        for (base, draft, disk) in [
            ("x\ny\n", "x\nA\ny\n", "x\nB\ny\n"),
            ("x\ny\n", "x\n", "x\nY\n"),
            ("x\n", "", "X\n"),
            ("x\n", "x", "x\nmore\n"),
            ("abc\ndef\n", "abc\nq\n", "abc\ndef"),
            ("a\nb\nc\nd\n", "a\nB\nC\nd\n", "a\nb\nY\nD\n"),
            ("a\nb\nc\nd\n", "a\nd\n", "a\nb\nX\nc\nd\n"),
        ] {
            for (left, right) in [(draft, disk), (disk, draft)] {
                let mut proposal = Proposal::build(base, left, right).unwrap();
                assert_eq!(proposal.conflicts.len(), 1, "{left:?} vs {right:?}");
                assert!(proposal.result().is_none());
                proposal.conflicts[0].choice = Some(Side::Draft);
                assert_eq!(proposal.result().unwrap(), left);
                proposal.conflicts[0].choice = Some(Side::Disk);
                assert_eq!(proposal.result().unwrap(), right);
            }
        }
    }

    #[test]
    fn every_pair_of_separated_edits_reconstructs_the_same_unicode_document_in_either_order() {
        let lines = (0..22).map(|i| format!("第 {i} 条记录 🔆\n")).collect::<Vec<_>>();
        let base = lines.concat();
        for i in 0..lines.len() - 2 {
            for j in i + 2..lines.len() {
                let build = |left: bool, right: bool| {
                    let mut data = lines.clone();
                    for (pos, chosen) in [(j, right), (i, left)] {
                        if chosen {
                            match pos % 3 {
                                0 => data.insert(pos, format!("增补 {pos}\n")),
                                1 => data[pos] = format!("更正 {pos}\n"),
                                _ => data[pos].clear(),
                            }
                        }
                    }
                    data.concat()
                };
                clean(&base, &build(true, false), &build(false, true), &build(true, true));
            }
        }
    }

    #[test]
    fn large_inputs_can_only_be_reviewed_as_whole_versions() {
        let body = "\n".repeat(150_000);
        assert!(Proposal::build(&body, "x", "y").is_none());
        assert!(comparison("old", &body).is_none());
        let patch = comparison("财务\n尾行\n", "工程\n尾行").unwrap();
        assert!(patch.contains("-财务\n") && patch.contains("+工程\n"));
        assert!(patch.contains(r"\ No newline at end of file"));
    }
}
