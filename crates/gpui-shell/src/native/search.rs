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
    WalkBuilder::new(root)
        .hidden(!hidden)
        .follow_links(false)
        .require_git(false)
        .filter_entry(|e| {
            !matches!(
                e.file_name().to_str(),
                Some(".git" | "node_modules" | "target" | ".pnpm-store")
            )
        })
        .build()
}
pub fn scan(
    root: &Path,
    query: &str,
    opts: Options,
    hidden: bool,
    cancel: &AtomicBool,
) -> Result<Results, String> {
    let mut results = Results::default();
    if query.trim().is_empty() {
        return Ok(results);
    }
    let pattern = if opts.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    let re = RegexBuilder::new(&pattern)
        .case_insensitive(!opts.sensitive)
        .size_limit(2 * 1024 * 1024)
        .build()
        .map_err(|e| e.to_string())?;
    let walker = walker(root, hidden);
    for item in walker {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entry) = item else {
            results.skipped += 1;
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        if opts.filenames {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            if re.is_match(&relative) {
                results.hits.push(Hit {
                    path: path.to_owned(),
                    line: 0,
                    excerpt: String::new(),
                });
            }
        } else {
            if !entry.metadata().is_ok_and(|m| m.len() <= MAX_BYTES) {
                results.skipped += 1;
                continue;
            }
            let mut text = String::new();
            if std::fs::File::open(path)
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
                        path: path.to_owned(),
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
mod tests {
    use super::*;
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
    }
}
