//! The History inspector groups directories before files at each level.
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub struct Directory {
    folders: BTreeMap<String, Directory>,
    files: Vec<String>,
}

pub struct Entry<'a> {
    pub name: &'a str,
    pub path: String,
    pub directory: bool,
    pub depth: usize,
}

impl Directory {
    pub fn build<'a>(paths: impl Iterator<Item = &'a str>) -> Self {
        let mut tree = Self::default();
        for path in paths {
            let mut dir = &mut tree;
            let mut parts = path.split('/').peekable();
            while let Some(part) = parts.next() {
                if parts.peek().is_none() {
                    dir.files.push(part.to_owned());
                } else {
                    dir = dir.folders.entry(part.to_owned()).or_default();
                }
            }
        }
        tree.sort();
        tree
    }

    fn sort(&mut self) {
        self.files.sort();
        for folder in self.folders.values_mut() {
            folder.sort();
        }
    }

    pub fn rows(&self, expanded: &HashSet<String>) -> Vec<Entry<'_>> {
        let mut entries = Vec::new();
        self.visit("", 0, Some(expanded), &mut entries);
        entries
    }

    pub fn all(&self) -> Vec<Entry<'_>> {
        let mut entries = Vec::new();
        self.visit("", 0, None, &mut entries);
        entries
    }

    fn visit<'a>(
        &'a self,
        prefix: &str,
        depth: usize,
        expanded: Option<&HashSet<String>>,
        entries: &mut Vec<Entry<'a>>,
    ) {
        for (name, folder) in &self.folders {
            let path = format!("{prefix}{name}");
            let open = expanded.is_none_or(|set| set.contains(&path));
            entries.push(Entry {
                name,
                path: path.clone(),
                directory: true,
                depth,
            });
            if open {
                folder.visit(&format!("{path}/"), depth + 1, expanded, entries);
            }
        }
        entries.extend(self.files.iter().map(|name| Entry {
            name,
            path: format!("{prefix}{name}"),
            directory: false,
            depth,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_file_is_nested_and_collapsing_preserves_full_paths() {
        let tree =
            Directory::build(["README.md", "docs/greeting.txt", "other/greeting.txt"].into_iter());
        assert_eq!(
            tree.all().into_iter().find(|e| !e.directory).unwrap().path,
            "docs/greeting.txt"
        );
        let rows: Vec<_> = tree
            .rows(&HashSet::from(["other".into()]))
            .into_iter()
            .map(|e| e.path)
            .collect();
        assert_eq!(rows, ["docs", "other", "other/greeting.txt", "README.md"]);
    }
}
