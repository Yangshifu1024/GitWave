//! The History inspector groups directories before files at each level.
use icu_collator::{Collator, CollatorBorrowed};
use icu_locale_core::Locale;
use indexmap::IndexMap;
use std::{collections::HashSet, sync::OnceLock};

fn collation_locale(tag: &str) -> Option<Locale> {
    // WebKitGTK maps the C locale (also C.UTF-8) to ICU's US POSIX tailoring.
    let tag = if matches!(tag, "C" | "POSIX") {
        "en-US-posix"
    } else {
        tag
    };
    tag.parse().ok()
}

fn file_collator() -> &'static CollatorBorrowed<'static> {
    static COLLATOR: OnceLock<CollatorBorrowed<'static>> = OnceLock::new();
    COLLATOR.get_or_init(|| {
        let locale = sys_locale::get_locales().find_map(|s| collation_locale(&s));
        let prefs = locale.map(Into::into).unwrap_or_default();
        Collator::try_new(prefs, Default::default())
            .or_else(|_| Collator::try_new(Default::default(), Default::default()))
            .expect("root collation is included in the compiled ICU data")
    })
}

#[derive(Default)]
pub struct Directory {
    folders: IndexMap<String, Directory>,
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
        tree.sort(file_collator());
        tree
    }

    fn sort(&mut self, collator: &CollatorBorrowed) {
        self.folders.sort_by(|a, _, b, _| collator.compare(a, b));
        self.files.sort_by(|a, b| collator.compare(a, b));
        for folder in self.folders.values_mut() {
            folder.sort(collator);
        }
    }

    pub fn has_folders(&self) -> bool {
        !self.folders.is_empty()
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
    fn locale_order_matches_english_and_swedish_locale_compare() {
        // Reference orders from ["z", "ä", "a", "å"].sort((a,b) => a.localeCompare(b, locale)).
        for (locale, expected) in [("en", ["a", "å", "ä", "z"]), ("sv", ["a", "z", "å", "ä"])] {
            let collator =
                Collator::try_new(locale.parse::<Locale>().unwrap().into(), Default::default())
                    .unwrap();
            let mut tree = Directory::build(["z", "ä", "a", "å"].into_iter());
            tree.sort(&collator);
            assert_eq!(tree.files, expected);
        }
    }
    #[test]
    fn c_locale_uses_the_webkitgtk_posix_order() {
        let collator =
            Collator::try_new(collation_locale("C").unwrap().into(), Default::default()).unwrap();
        let mut names = ["alpha", "Apple", "étude", "zebra", "Zoo"];
        names.sort_by(|a, b| collator.compare(a, b));
        assert_eq!(names, ["Apple", "Zoo", "alpha", "étude", "zebra"]);
    }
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
