//! Per-section working-copy selection, following fileSelection.ts and ChangesPanel.tsx.
use gpui_kit::{App, FocusHandle, Modifiers, ScrollHandle};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct FileGroup {
    paths: Vec<String>,
    handles: HashMap<String, FocusHandle>,
    pub marked: HashSet<String>,
    anchor: Option<String>,
    focused: Option<String>,
    pub scroll: ScrollHandle,
}

impl FileGroup {
    pub fn refresh<'a>(&mut self, paths: impl Iterator<Item = &'a str>, cx: &mut App) {
        let paths: Vec<String> = paths.map(str::to_owned).collect();
        if paths == self.paths {
            return;
        }
        let mut old = std::mem::take(&mut self.handles);
        self.handles = paths
            .iter()
            .map(|p| {
                (
                    p.clone(),
                    old.remove(p).unwrap_or_else(|| cx.focus_handle()),
                )
            })
            .collect();
        self.marked.retain(|p| self.handles.contains_key(p));
        if self
            .focused
            .as_ref()
            .is_some_and(|p| !self.handles.contains_key(p))
        {
            self.focused = None;
        }
        self.paths = paths;
    }
    pub fn handle(&self, path: &str) -> &FocusHandle {
        &self.handles[path]
    }
    pub fn tab_stop(&self, path: &str) -> bool {
        self.focused
            .as_ref()
            .or(self.paths.first())
            .is_some_and(|p| p == path)
    }
    pub fn mark(&mut self, path: &str, mods: Modifiers, space: bool) {
        if mods.shift {
            let anchor = self.anchor.get_or_insert_with(|| path.to_owned());
            let start = self.paths.iter().position(|p| p == anchor);
            let end = self.paths.iter().position(|p| p == path);
            self.marked.clear();
            if let (Some(a), Some(b)) = (start, end) {
                self.marked
                    .extend(self.paths[a.min(b)..=a.max(b)].iter().cloned());
            } else {
                self.marked.insert(path.to_owned());
            }
        } else if mods.control || mods.platform || space {
            if !self.marked.remove(path) {
                self.marked.insert(path.to_owned());
            }
        } else {
            self.marked.clear();
            self.marked.insert(path.to_owned());
            self.anchor = Some(path.to_owned());
        }
        self.focused = Some(path.to_owned());
    }
    pub fn mark_all(&mut self) {
        self.marked = self.paths.iter().cloned().collect();
    }
    pub fn step(&mut self, path: &str, key: &str) -> Option<(String, FocusHandle)> {
        let i = self.paths.iter().position(|p| p == path)?;
        let index = match key {
            "up" => i.saturating_sub(1),
            "down" => (i + 1).min(self.paths.len() - 1),
            "home" => 0,
            "end" => self.paths.len() - 1,
            _ => return None,
        };
        let path = self.paths[index].clone();
        self.focused = Some(path.clone());
        self.scroll.scroll_to_item(index);
        Some((path.clone(), self.handles[&path].clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{FileGroup, Modifiers};
    #[test]
    fn modifiers_keep_the_range_anchor_and_space_toggles_only_the_target() {
        let mut group = FileGroup {
            paths: ["a", "b", "c"].map(str::to_owned).to_vec(),
            ..Default::default()
        };
        group.mark("a", Default::default(), false);
        group.mark(
            "c",
            Modifiers {
                shift: true,
                ..Default::default()
            },
            false,
        );
        assert_eq!(group.marked.len(), 3);
        group.mark("b", Default::default(), true);
        assert!(!group.marked.contains("b"));
        assert_eq!(group.anchor.as_deref(), Some("a"));
        assert!(group.tab_stop("b"));
    }
}
