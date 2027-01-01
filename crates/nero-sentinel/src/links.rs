//! Links between documents, read from what their author already wrote (ADR-0037).
//!
//! `[[note]]` as in Obsidian, `[text](path)`, `-- Runbook: path`, `@script` and `\i script`.

use std::collections::{BTreeSet, HashMap};

/// Paths named by a document, as written. Addresses on the web are left out.
#[must_use]
pub fn named_in(path: &str, text: &str) -> BTreeSet<String> {
    if is_markdown(path) {
        markdown_links(text)
    } else {
        script_links(text)
    }
}

fn is_markdown(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".md")
}

fn markdown_links(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut fence = None;
    for line in text.lines() {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| start.starts_with(m));
        if let Some(mark) = mark {
            match fence {
                None => fence = Some(mark),
                Some(open) if open == mark => fence = None,
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        for (open, close) in [("[[", "]]"), ("](", ")")] {
            for piece in line.split(open).skip(1) {
                if let Some((inside, _)) = piece.split_once(close) {
                    // `[[note#part|shown text]]`, `](path#part "title")`
                    let target = inside.split(['|', '#']).next().unwrap_or_default();
                    let target = target.split(" \"").next().unwrap_or_default();
                    keep(&mut found, target.trim_matches(['<', '>']));
                }
            }
        }
    }
    found
}

fn script_links(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in text.lines().map(str::trim) {
        let target = line
            .strip_prefix("--")
            .and_then(|c| c.trim_start().strip_prefix("Runbook:"))
            .or_else(|| line.strip_prefix('@').map(|t| t.trim_start_matches('@')))
            .or_else(|| line.strip_prefix("\\ir "))
            .or_else(|| line.strip_prefix("\\i "));
        if let Some(target) = target.and_then(|t| t.split_whitespace().next()) {
            keep(&mut found, target.trim_end_matches(';'));
        }
    }
    found
}

fn keep(found: &mut BTreeSet<String>, target: &str) {
    let target = target.trim().replace("%20", " ").replace('\\', "/");
    if !target.is_empty() && !target.contains(':') {
        found.insert(target);
    }
}

/// The documents of one folder, ready to answer where a name leads.
#[derive(Debug, Default)]
pub struct Directory {
    /// Path in small letters, with and without the ending, to the path as it is.
    by_path: HashMap<String, String>,
    /// Last part of the path. `None` when two documents share it: a guess could be wrong.
    by_name: HashMap<String, Option<String>>,
}

impl Directory {
    #[must_use]
    pub fn new<'a>(paths: impl IntoIterator<Item = &'a str>) -> Self {
        let mut directory = Self::default();
        for path in paths {
            for key in keys(path) {
                let name = key.rsplit('/').next().unwrap_or_default().to_string();
                directory
                    .by_name
                    .entry(name)
                    .and_modify(|known| {
                        if known.as_deref() != Some(path) {
                            *known = None;
                        }
                    })
                    .or_insert_with(|| Some(path.to_string()));
                directory.by_path.insert(key, path.to_string());
            }
        }
        directory
    }

    /// The document that `target`, written in `from`, leads to: seen from its own folder, then
    /// from the top, then by a name that only one document has.
    #[must_use]
    pub fn find(&self, from: &str, target: &str) -> Option<&str> {
        let target = target.to_lowercase();
        let own = from.rsplit_once('/').map_or("", |(folder, _)| folder);
        let found = join(&own.to_lowercase(), &target)
            .and_then(|path| self.by_path.get(&path))
            .or_else(|| join("", &target).and_then(|path| self.by_path.get(&path)))
            .or_else(|| {
                let name = target.rsplit('/').next().unwrap_or_default();
                self.by_name.get(name)?.as_ref()
            })?;
        (found != from).then_some(found.as_str())
    }
}

/// A script is often called without its ending, and a note nearly always.
fn keys(path: &str) -> Vec<String> {
    let path = path.to_lowercase();
    let short = [".md", ".sql"]
        .into_iter()
        .find_map(|end| path.strip_suffix(end));
    short
        .map(str::to_string)
        .into_iter()
        .chain([path.clone()])
        .collect()
}

/// Joins and cleans a path. `None` when it climbs out of the folder.
fn join(folder: &str, target: &str) -> Option<String> {
    let folder = if target.starts_with('/') { "" } else { folder };
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(target.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(path: &str, text: &str) -> Vec<String> {
        named_in(path, text).into_iter().collect()
    }

    #[test]
    fn reads_the_links_of_a_note_but_not_of_its_examples() {
        let note =
            "See [[Locks#Who waits|who waits]] and [the script](../sql/who%20waits.sql \"x\").\n\
                    [web](https://example.com/a.md) ![[plan.png]]\n\
                    ```\n[[not this]]\n```\n[top](#locks) [[Undo]]";
        assert_eq!(
            names("guides/a.md", note),
            ["../sql/who waits.sql", "Locks", "Undo", "plan.png"]
        );
    }

    #[test]
    fn reads_the_links_of_a_script() {
        let script = "-- Title: locks\n-- Runbook: docs/locks.md\n@@header\n@sub/undo.sql;\n\\i c.sql\nselect '[[x]]' from dual;";
        assert_eq!(
            names("a.sql", script),
            ["c.sql", "docs/locks.md", "header", "sub/undo.sql"]
        );
    }

    #[test]
    fn finds_near_documents_first_and_does_not_guess() {
        let all = Directory::new([
            "guides/Locks.md",
            "guides/old/undo.md",
            "sql/undo.sql",
            "sql/who waits.sql",
            "a/readme.md",
            "b/readme.md",
        ]);
        let find = |from, target| all.find(from, target);
        assert_eq!(find("guides/x.md", "locks"), Some("guides/Locks.md"));
        assert_eq!(
            find("guides/x.md", "../sql/who waits.sql"),
            Some("sql/who waits.sql")
        );
        assert_eq!(find("sql/x.sql", "undo"), Some("sql/undo.sql"));
        assert_eq!(find("x.md", "Who Waits"), Some("sql/who waits.sql"));
        assert_eq!(find("x.md", "guides/locks.md"), Some("guides/Locks.md"));
        assert_eq!(find("b/x.md", "readme"), Some("b/readme.md"));
        assert_eq!(find("x.md", "readme"), None, "two have this name");
        assert_eq!(find("x.md", "../../etc/passwd"), None);
        assert_eq!(find("guides/Locks.md", "Locks"), None, "not to itself");
    }
}
