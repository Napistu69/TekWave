//! Undo/redo. Each step keeps the project as it was before (project.json is small, the
//! audio is never copied), so undo is exact and can never drift.
use crate::edit::{Edit, Outcome};
use crate::error::Result;
use crate::project::Project;

pub const MAX_STEPS: usize = 500;

#[derive(Clone, Debug)]
struct Step {
    label: String,
    before: Project,
}

#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// How many undo steps deep the last save was (None = the saved state is no longer reachable).
    saved_at: Option<usize>,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryState {
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    pub dirty: bool,
    pub steps: usize,
}

impl History {
    pub fn new() -> History {
        History { undo: Vec::new(), redo: Vec::new(), saved_at: Some(0) }
    }

    /// Apply an edit as one undo step. If it fails, the project is left exactly as it was.
    pub fn apply(&mut self, p: &mut Project, e: &Edit) -> Result<Outcome> {
        let before = p.clone();
        match e.apply(p) {
            Ok(o) => {
                if *p != before {
                    self.push_step(before, &e.label());
                }
                Ok(o)
            }
            Err(err) => {
                *p = before;
                Err(err)
            }
        }
    }

    /// Record a change that was made outside apply (e.g. a multi-file import) as one step.
    pub fn push_step(&mut self, before: Project, label: &str) {
        self.undo.push(Step { label: label.to_string(), before });
        if self.saved_at.is_some_and(|s| s > self.undo.len() - 1) {
            self.saved_at = None;
        }
        self.redo.clear();
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
            self.saved_at = self.saved_at.and_then(|s| s.checked_sub(1));
        }
    }

    pub fn undo(&mut self, p: &mut Project) -> Option<String> {
        let step = self.undo.pop()?;
        let label = step.label.clone();
        let now = std::mem::replace(p, step.before);
        self.redo.push(Step { label: step.label, before: now });
        Some(label)
    }

    pub fn redo(&mut self, p: &mut Project) -> Option<String> {
        let step = self.redo.pop()?;
        let label = step.label.clone();
        let now = std::mem::replace(p, step.before);
        self.undo.push(Step { label: step.label, before: now });
        Some(label)
    }

    pub fn mark_saved(&mut self) {
        self.saved_at = Some(self.undo.len());
    }

    pub fn clear(&mut self) {
        *self = History::new();
    }

    pub fn state(&self) -> HistoryState {
        HistoryState {
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            undo_label: self.undo.last().map(|s| s.label.clone()),
            redo_label: self.redo.last().map(|s| s.label.clone()),
            dirty: self.saved_at != Some(self.undo.len()),
            steps: self.undo.len(),
        }
    }
}
