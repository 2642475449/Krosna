use super::Folds;
use crate::Document;

impl Folds {
    /// A transition and its inverse both store patch starts in the resulting
    /// coordinates. Apply line deltas left to right without touching file data.
    pub(in crate::native::view) fn sync_doc(&mut self, doc: &Document) {
        let revision = doc.revision();
        if revision == self.revision {
            return;
        }
        let transition = doc
            .undo
            .last()
            .filter(|c| c.revision == self.revision)
            .or_else(|| doc.redo.last().filter(|c| c.revision == self.revision));
        let Some(change) = transition else {
            // Several changes before a redraw: open stale folds rather than hiding unrelated code.
            self.sync(revision);
            return;
        };
        self.revision = revision;
        if self.closed.is_empty() {
            return;
        }
        let mut changed = false;
        self.closed = std::mem::take(&mut self.closed)
            .into_iter()
            .filter_map(|(mut first, mut last)| {
                for patch in &change.patches {
                    let start = patch.at.lines;
                    if start > last {
                        break;
                    }
                    let removed = patch.inactive.total().lines;
                    if start + removed >= first {
                        changed = true;
                        return None;
                    }
                    let added = patch.active.lines;
                    if removed != added {
                        changed = true;
                        first = first - removed + added;
                        last = last - removed + added;
                    }
                }
                Some((first, last))
            })
            .collect();
        if changed {
            self.rebuild();
        }
    }
}

#[test]
fn unrelated_folds_track_sparse_edits_undo_and_redo() -> crate::native::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("blocks.java");
    std::fs::write(&path, "a\nb\n{\nx\n}\nc\n{\ny\n}\n")?;
    let mut doc = Document::open(path)?;
    let mut folds = Folds::default();
    folds.fold(2, 4);
    folds.fold(6, 8);
    doc.replace_many(&[(0..0, "new\n"), (10..10, "more\n")])?;
    folds.sync_doc(&doc);
    assert_eq!(folds.end(3), Some(5));
    assert_eq!(folds.end(8), Some(10));
    doc.undo()?;
    folds.sync_doc(&doc);
    assert_eq!(folds.end(2), Some(4));
    assert_eq!(folds.end(6), Some(8));
    doc.redo()?;
    folds.sync_doc(&doc);
    let pos = doc.line_start(4)?;
    doc.replace(pos..pos, "a")?;
    folds.sync_doc(&doc);
    assert_eq!(folds.end(3), None);
    assert_eq!(folds.end(8), Some(10));
    Ok(())
}
