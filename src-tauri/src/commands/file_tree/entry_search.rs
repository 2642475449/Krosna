use super::{
    compare_entries, display_path, FileTreeEntry, FileTreeEntryKind, MatchIndices,
    ProjectEntrySearchEntry, ProjectEntrySearchResults, MAX_SEARCH_RESULTS,
};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Component, Path};

pub(super) fn search(
    connection: &Connection,
    root: &Path,
    query: &str,
    files_only: bool,
) -> Result<ProjectEntrySearchResults, String> {
    let keyword: Vec<_> = query
        .trim()
        .chars()
        .map(|ch| if ch == '\\' { '/' } else { fold(ch) })
        .collect();
    if keyword.is_empty() {
        return Ok(Default::default());
    }

    let mut ranked = Vec::<RankedEntry>::new();
    let mut directories = HashMap::<String, bool>::new();
    let mut total = 0;
    let mut matcher = EntryMatcher::default();
    let mut consider = |relative: &str, kind: FileTreeEntryKind, ignored: bool| {
        let (parent, name) = relative.rsplit_once('/').unwrap_or(("", relative));
        let Some((tier, cost, match_indices)) =
            match_entry(&mut matcher, name, relative, parent, &keyword)
        else {
            return;
        };
        total += 1;
        let depth = relative.matches('/').count();
        let score = (tier, cost + if ignored { 12 } else { 0 }, depth);
        if ranked.len() == MAX_SEARCH_RESULTS && ranked.last().is_some_and(|row| row.score < score)
        {
            return;
        }
        let candidate = RankedEntry {
            score,
            result: ProjectEntrySearchEntry {
                entry: FileTreeEntry {
                    name: name.to_owned(),
                    path: display_path(&root.join(relative)),
                    has_children: matches!(kind, FileTreeEntryKind::Directory),
                    kind,
                    ignored,
                },
                relative_path: relative.to_owned(),
                match_indices,
            },
        };
        let position = ranked.partition_point(|row| {
            row.score
                .cmp(&candidate.score)
                .then_with(|| compare_entries(&row.result.entry, &candidate.result.entry))
                .then_with(|| {
                    row.result
                        .relative_path
                        .cmp(&candidate.result.relative_path)
                })
                .is_le()
        });
        if position < MAX_SEARCH_RESULTS {
            ranked.insert(position, candidate);
            ranked.truncate(MAX_SEARCH_RESULTS);
        }
    };

    let mut statement = connection
        .prepare("SELECT relative_path, is_ignored FROM indexed_files")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
        })
        .map_err(|error| error.to_string())?;
    for row in rows {
        let (relative, ignored) = row.map_err(|error| error.to_string())?;
        if relative.is_empty()
            || relative.contains('\\')
            || !Path::new(&relative)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            continue;
        }
        consider(&relative, FileTreeEntryKind::File, ignored);
        if !files_only {
            let mut parent = relative.as_str();
            while let Some((directory, _)) = parent.rsplit_once('/') {
                if let Some(all_ignored) = directories.get_mut(directory) {
                    if !*all_ignored || ignored {
                        break;
                    }
                    *all_ignored = false;
                } else {
                    directories.insert(directory.to_owned(), ignored);
                }
                parent = directory;
            }
        }
    }
    for (relative, ignored) in directories {
        consider(&relative, FileTreeEntryKind::Directory, ignored);
    }

    Ok(ProjectEntrySearchResults {
        total,
        entries: ranked.into_iter().map(|row| row.result).collect(),
    })
}

struct RankedEntry {
    score: (u8, i64, usize),
    result: ProjectEntrySearchEntry,
}

fn fold(ch: char) -> char {
    if ch.is_ascii() {
        ch.to_ascii_lowercase()
    } else {
        ch.to_lowercase().next().unwrap_or(ch)
    }
}

fn boundary_bonus(chars: &[char], index: usize) -> i64 {
    if index == 0 {
        return 10;
    }
    let previous = chars[index - 1];
    let current = chars[index];
    if matches!(previous, '/' | '-' | '_' | '.' | ' ')
        || (previous.is_lowercase() && current.is_uppercase())
        || (previous.is_alphabetic() && current.is_ascii_digit())
    {
        8
    } else {
        0
    }
}

fn match_entry(
    matcher: &mut EntryMatcher,
    name: &str,
    relative: &str,
    parent: &str,
    keyword: &[char],
) -> Option<(u8, i64, MatchIndices)> {
    if let Some((tier, cost, indices)) = matcher.match_text(name, keyword) {
        return Some((
            tier,
            cost,
            MatchIndices {
                name: indices,
                path: Vec::new(),
            },
        ));
    }
    let (tier, cost, indices) = matcher.match_text(relative, keyword)?;
    let name_start = parent.chars().count() + 1;
    let mut result = MatchIndices::default();
    for index in indices {
        if index >= name_start {
            result.name.push(index - name_start);
        } else if index < name_start - 1 {
            result.path.push(index);
        }
    }
    Some((tier + 4, cost, result))
}

#[derive(Default)]
struct EntryMatcher {
    chars: Vec<char>,
    folded: Vec<char>,
    alignment: Vec<Alignment>,
}

impl EntryMatcher {
    fn match_text(&mut self, value: &str, keyword: &[char]) -> Option<(u8, i64, Vec<usize>)> {
        self.chars.clear();
        self.chars.extend(value.chars());
        let chars = &self.chars;
        if keyword.len() > chars.len() {
            return None;
        }
        self.folded.clear();
        self.folded.extend(chars.iter().copied().map(fold));
        let folded = &self.folded;
        let width = keyword.len();
        if folded.starts_with(keyword) {
            let tier = u8::from(folded.len() != width);
            return Some((tier, (folded.len() - width) as i64, (0..width).collect()));
        }
        if let Some((cost, start)) = folded
            .windows(width)
            .enumerate()
            .filter(|(_, window)| *window == keyword)
            .map(|(start, _)| (start as i64 - boundary_bonus(chars, start), start))
            .min()
        {
            return Some((2, cost, (start..start + width).collect()));
        }

        // Keep the cheapest way to end each query prefix at each character. A
        // running minimum accounts for gaps without scanning all prior positions.
        let mut matched = 0;
        for &ch in folded {
            if ch == keyword[matched] {
                matched += 1;
                if matched == width {
                    break;
                }
            }
        }
        if matched < width {
            return None;
        }

        let (cost, indices) = fuzzy_alignment(chars, folded, keyword, &mut self.alignment)?;
        Some((3, cost, indices))
    }
}

struct Alignment {
    position: usize,
    cost: i64,
    previous: usize,
}

fn fuzzy_alignment(
    chars: &[char],
    folded: &[char],
    keyword: &[char],
    states: &mut Vec<Alignment>,
) -> Option<(i64, Vec<usize>)> {
    // Retain only reachable matches in a reusable buffer. Earlier matches can
    // contribute through one best gap or the one possible adjacent position.
    states.clear();
    let mut previous = 0..0;
    for (prefix, &expected) in keyword.iter().enumerate() {
        let row_start = states.len();
        let mut cursor = previous.start;
        let mut best_gap: Option<(i64, usize)> = None;
        for (position, _) in folded.iter().enumerate().filter(|(_, ch)| **ch == expected) {
            let bonus = boundary_bonus(chars, position);
            if prefix == 0 {
                states.push(Alignment {
                    position,
                    cost: position as i64 - bonus,
                    previous: 0,
                });
                continue;
            }
            while cursor < previous.end && states[cursor].position + 1 < position {
                let prior = &states[cursor];
                let gap = (prior.cost - prior.position as i64, cursor);
                best_gap = best_gap.into_iter().chain([gap]).min();
                cursor += 1;
            }
            let adjacent = (cursor < previous.end && states[cursor].position + 1 == position)
                .then(|| (states[cursor].cost - 5, cursor));
            let gap = best_gap.map(|(cost, prior)| (cost + position as i64 - 1, prior));
            if let Some((cost, previous)) = adjacent.into_iter().chain(gap).min() {
                states.push(Alignment {
                    position,
                    cost: cost - bonus,
                    previous,
                });
            }
        }
        previous = row_start..states.len();
    }
    let mut index = previous.min_by_key(|&state| states[state].cost)?;
    let cost = states[index].cost;
    let mut indices = vec![0; keyword.len()];
    for position in indices.iter_mut().rev() {
        let state = &states[index];
        *position = state.position;
        index = state.previous;
    }
    Some((cost, indices))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn index(paths: &[&str]) -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("CREATE TABLE indexed_files(relative_path TEXT UNIQUE, status TEXT, is_ignored INTEGER NOT NULL DEFAULT 0);")
            .unwrap();
        for path in paths {
            connection
                .execute(
                    "INSERT INTO indexed_files(relative_path, status) VALUES (?1, 'skipped')",
                    [path],
                )
                .unwrap();
        }
        connection
    }

    #[test]
    fn searches_saved_index_without_accessing_project_files() {
        let connection = index(&[
            "资料/问题.md",
            "资料/问题截图.png",
            "src/TitleBarQuickSearch.tsx",
        ]);
        let root = Path::new("/project-that-does-not-exist");
        let results = search(&connection, root, "问题", false).unwrap();
        assert_eq!(results.entries.len(), 2);
        assert_eq!(results.entries[0].entry.name, "问题.md");
        assert_eq!(
            search(&connection, root, "tbqs", false).unwrap().entries[0]
                .entry
                .name,
            "TitleBarQuickSearch.tsx"
        );
        assert_eq!(
            search(&connection, root, "资料/问题", false)
                .unwrap()
                .entries
                .len(),
            2
        );
        let results = search(&connection, root, "资料", false).unwrap();
        let folders: Vec<_> = results
            .entries
            .iter()
            .filter(|entry| entry.entry.kind == FileTreeEntryKind::Directory)
            .collect();
        assert_eq!(folders.len(), 1);
        assert!(folders[0].entry.has_children);
    }

    #[test]
    fn ranks_names_before_path_matches_and_returns_exact_highlight_positions() {
        let connection = index(&[
            "public/vendor/ppt/frame-cache.mjs",
            "src/frame-core.mjs",
            ".github/skills/impeccable/reference/degraded/manual-edit-applier.md",
            "src/hello_\u{1f600}/pixelPetHeroFrames.ts",
        ]);
        connection
            .execute(
                "UPDATE indexed_files SET is_ignored = 1 WHERE relative_path LIKE 'public/%'",
                [],
            )
            .unwrap();
        let root = Path::new("/project");
        let hits = search(&connection, root, "frame-", true).unwrap();
        assert_eq!(hits.total, 3);
        assert_eq!(hits.entries[0].entry.name, "frame-core.mjs");
        let ignored = &hits.entries[1];
        assert_eq!(ignored.entry.name, "frame-cache.mjs");
        assert!(ignored.entry.ignored);
        assert_eq!(ignored.match_indices.name, [0, 1, 2, 3, 4, 5]);
        assert!(ignored.match_indices.path.is_empty());
        assert!(!hits.entries[2].match_indices.path.is_empty());

        let camel_case = search(&connection, root, "pphf", true).unwrap();
        assert_eq!(camel_case.entries[0].match_indices.name, [0, 5, 8, 12]);
        let split = search(&connection, root, "\u{1f600}/pixel", true).unwrap();
        assert_eq!(split.entries[0].match_indices.path, [10]);
        assert_eq!(split.entries[0].match_indices.name, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn index_changes_are_visible_on_next_query_without_separate_cache() {
        let connection = index(&["old.md"]);
        let root = Path::new("/missing-project");
        assert_eq!(
            search(&connection, root, "old", false)
                .unwrap()
                .entries
                .len(),
            1
        );
        connection
            .execute("UPDATE indexed_files SET relative_path = 'new.md'", [])
            .unwrap();
        assert!(search(&connection, root, "old", false)
            .unwrap()
            .entries
            .is_empty());
        assert_eq!(
            search(&connection, root, "new", false)
                .unwrap()
                .entries
                .len(),
            1
        );
        connection.execute("DELETE FROM indexed_files", []).unwrap();
        assert!(search(&connection, root, "new", false)
            .unwrap()
            .entries
            .is_empty());
    }

    #[test]
    fn rejects_paths_outside_project_and_keeps_result_limit() {
        let connection = index(&["../outside.txt", "/outside.txt", "C:\\outside.txt"]);
        assert!(search(&connection, Path::new("/project"), "outside", false)
            .unwrap()
            .entries
            .is_empty());
        for index in 0..250 {
            connection
                .execute(
                    "INSERT INTO indexed_files(relative_path, status) VALUES (?1, 'indexed')",
                    [format!("file-{index}.ts")],
                )
                .unwrap();
        }
        let results = search(&connection, Path::new("/project"), "file", false).unwrap();
        assert_eq!(results.entries.len(), 200);
        assert_eq!(results.total, 250);
    }
}
