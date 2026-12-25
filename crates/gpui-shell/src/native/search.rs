use ignore::WalkBuilder;
use regex::RegexBuilder;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Default)]
pub struct Options {
    pub filenames: bool,
    pub sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}
#[derive(Clone)]
pub struct Hit {
    pub path: PathBuf,
    pub line: usize,
    pub excerpt: String,
}
#[derive(Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub skipped: usize,
    pub limited: bool,
}
const MAX_BYTES: u64 = 512 * 1024;
const MAX_HITS: usize = 300;
pub(super) fn walker(root: &Path, hidden: bool) -> ignore::Walk {
    project_walker(root, hidden, "").expect("empty ignore patterns")
}

pub(super) fn project_walker(
    root: &Path,
    hidden: bool,
    excludes: &str,
) -> Result<ignore::Walk, String> {
    let mut patterns = ignore::gitignore::GitignoreBuilder::new(root);
    for glob in excludes
        .split([',', ';'])
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        patterns.add_line(None, glob).map_err(|e| e.to_string())?;
    }
    let ignore = patterns.build().map_err(|e| e.to_string())?;
    Ok(WalkBuilder::new(root)
        .hidden(!hidden)
        .follow_links(false)
        .require_git(false)
        .filter_entry(move |e| {
            if e.depth() == 0 {
                return true;
            }
            if ignore
                .matched(e.path(), e.file_type().is_some_and(|t| t.is_dir()))
                .is_ignore()
            {
                return false;
            }
            !matches!(
                e.file_name().to_str(),
                Some(".git" | "node_modules" | "target" | ".pnpm-store")
            )
        })
        .build())
}
fn glob_matches(pattern: &str, relative: &str) -> bool {
    let globs: Vec<&str> = pattern
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if globs.is_empty() {
        return true;
    }
    let file_name = relative.rsplit('/').next().unwrap_or(relative);
    globs.into_iter().any(|g| {
        let target = if g.contains('/') { relative } else { file_name };
        let regex_src = format!(
            "^{}$",
            regex::escape(g).replace(r"\*", ".*").replace(r"\?", ".")
        );
        RegexBuilder::new(&regex_src)
            .case_insensitive(true)
            .build()
            .is_ok_and(|re| re.is_match(target))
    })
}

pub fn scan_filtered(
    root: &Path,
    query: &str,
    include: &str,
    excludes: &str,
    opts: Options,
    hidden: bool,
    cancel: &AtomicBool,
) -> Result<Results, String> {
    scan_filtered_with_candidates(root, query, include, excludes, opts, hidden, None, cancel)
}

pub fn scan_filtered_with_candidates(
    root: &Path,
    query: &str,
    include: &str,
    excludes: &str,
    opts: Options,
    hidden: bool,
    candidates: Option<Vec<PathBuf>>,
    cancel: &AtomicBool,
) -> Result<Results, String> {
    let mut results = Results::default();
    if query.trim().is_empty() {
        return Ok(results);
    }
    let base = if opts.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    let pattern = if opts.whole_word && !opts.filenames {
        format!(r"\b(?:{base})\b")
    } else {
        base
    };
    let re = RegexBuilder::new(&pattern)
        .case_insensitive(!opts.sensitive)
        .size_limit(2 * 1024 * 1024)
        .build()
        .map_err(|e| e.to_string())?;
    let files: Vec<PathBuf> = match candidates {
        Some(paths) => paths,
        None => {
            let walker = project_walker(root, hidden, excludes)?;
            let mut list = Vec::new();
            for item in walker {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(results);
                }
                let Ok(entry) = item else {
                    results.skipped += 1;
                    continue;
                };
                if entry.file_type().is_some_and(|t| t.is_file()) {
                    list.push(entry.into_path());
                }
            }
            list
        }
    };
    for path in files {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if !hidden
            && relative
                .split('/')
                .any(|part| part.starts_with('.') && part != ".")
        {
            continue;
        }
        if !include.trim().is_empty() && !glob_matches(include, &relative) {
            continue;
        }
        if opts.filenames {
            if re.is_match(&relative) {
                results.hits.push(Hit {
                    path,
                    line: 0,
                    excerpt: String::new(),
                });
            }
        } else {
            if !path.metadata().is_ok_and(|m| m.len() <= MAX_BYTES) {
                results.skipped += 1;
                continue;
            }
            let mut text = String::new();
            if std::fs::File::open(&path)
                .and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text))
                .is_err()
                || text.contains('\0')
                || text.len() as u64 > MAX_BYTES
            {
                results.skipped += 1;
                continue;
            }
            for (index, line) in text.lines().enumerate() {
                if let Some(found) = re.find(line) {
                    let start = line.ceil_char_boundary(found.start().saturating_sub(60));
                    let excerpt = line[start..].trim_start().chars().take(180).collect();
                    results.hits.push(Hit {
                        path: path.clone(),
                        line: index + 1,
                        excerpt,
                    });
                    if results.hits.len() == MAX_HITS {
                        break;
                    }
                }
            }
        }
        if results.hits.len() == MAX_HITS {
            results.limited = true;
            break;
        }
    }
    Ok(results)
}

#[cfg(test)]
pub fn scan(
    root: &Path,
    query: &str,
    opts: Options,
    hidden: bool,
    cancel: &AtomicBool,
) -> Result<Results, String> {
    scan_filtered(root, query, "", "", opts, hidden, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignores_directories_and_file_globs() -> Result<(), String> {
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = tmp.path();
        for name in ["a.txt", "a.log", "skip/b.txt"] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).map_err(|e| e.to_string())?;
            std::fs::write(path, "abc").map_err(|e| e.to_string())?;
        }
        let paths: Vec<_> = project_walker(root, false, "skip/, *.log")?
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.into_path())
            .collect();
        assert_eq!(paths, vec![root.join("a.txt")]);
        Ok(())
    }
    #[test]
    fn preserves_line_numbers_and_honors_filters() {
        let tmp = tempfile::tempdir().expect("temp");
        let root = tmp.path();
        for (file, content) in [
            ("项目.rs", "test\r\n中文FOO\r\n"),
            (".gitignore", "skip.txt\n"),
            ("skip.txt", "foo"),
            (".hidden", "foo"),
            ("data.bin", "foo\0"),
        ] {
            std::fs::write(root.join(file), content).expect("fixture");
        }
        let cancel = AtomicBool::new(false);
        let find = |q: &str, opts| scan(root, q, opts, false, &cancel);
        let r = find("foo", Options::default()).expect("search");
        assert_eq!(r.hits.len(), 1);
        assert_eq!(r.hits[0].line, 2);
        assert!(find(
            "foo",
            Options {
                sensitive: true,
                ..Default::default()
            }
        )
        .expect("case")
        .hits
        .is_empty());
        assert_eq!(
            find(
                "项目.*rs",
                Options {
                    filenames: true,
                    regex: true,
                    ..Default::default()
                }
            )
            .expect("filename")
            .hits
            .len(),
            1
        );
        assert!(find(
            "[",
            Options {
                regex: true,
                ..Default::default()
            }
        )
        .is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(find("test", Options::default())
            .expect("cancel")
            .hits
            .is_empty());
        cancel.store(false, Ordering::Relaxed);
        std::fs::write(root.join("word.ts"), "foobar foo\n").expect("word");
        let whole = scan_filtered(
            root,
            "foo",
            "*.ts",
            "",
            Options {
                whole_word: true,
                ..Default::default()
            },
            false,
            &cancel,
        )
        .expect("whole");
        assert_eq!(whole.hits.len(), 1);
        assert!(whole.hits[0].path.ends_with("word.ts"));
        let miss = scan_filtered(
            root,
            "bar",
            "*.ts",
            "",
            Options {
                whole_word: true,
                ..Default::default()
            },
            false,
            &cancel,
        )
        .expect("miss");
        assert!(miss.hits.is_empty());
    }
}
