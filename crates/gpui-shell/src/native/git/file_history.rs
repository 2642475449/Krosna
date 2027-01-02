use super::{error, git_command, log};
use git2::{Oid, Repository};
use std::{
    io::{BufRead, BufReader, Read},
    ops::Range,
    path::{Path, PathBuf},
};

pub(crate) const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_FILE_LINES: usize = 40_000;
const MAX_OVERVIEW_MARKS: usize = 2048;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LimitReason {
    Bytes,
    Lines,
}

#[derive(Clone)]
pub(crate) struct Revision {
    pub id: Oid,
    pub path: String,
    pub old: String,
    pub kind: char,
    pub title: String,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub date: String,
}
pub(crate) struct History {
    pub root: PathBuf,
    pub branches: Vec<String>,
    pub rows: Vec<Revision>,
    pub more: bool,
}

fn repo_relative_file(root: &Path, path: &Path) -> Result<String, String> {
    let normalized = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let rel = normalized
        .strip_prefix(root)
        .or_else(|_| path.strip_prefix(root))
        .map_err(|e| {
            // Windows 下可能出现盘符大小写不一致，按小写前缀再兜底匹配一次。
            let r = root.to_string_lossy().replace('\\', "/");
            let p = normalized.to_string_lossy().replace('\\', "/");
            let rl = r.to_lowercase();
            let pl = p.to_lowercase();
            if pl.starts_with(&rl) {
                let tail = p[r.len()..].trim_start_matches('/');
                if !tail.is_empty() {
                    return tail.to_owned();
                }
            }
            error(e)
        });
    match rel {
        Ok(p) => Ok(p.to_string_lossy().replace('\\', "/")),
        Err(tail_or_err) => {
            if !tail_or_err.contains("prefix not found") && !tail_or_err.is_empty() {
                Ok(tail_or_err)
            } else {
                Err(tail_or_err)
            }
        }
    }
}

pub(crate) fn history(
    path: &Path,
    branch: &str,
    follow: bool,
    limit: usize,
    skip: usize,
) -> Result<History, String> {
    let repo = Repository::discover(path.parent().ok_or("path")?).map_err(error)?;
    let root = dunce::canonicalize(repo.workdir().ok_or("bare")?).map_err(error)?;
    let file = repo_relative_file(&root, path)?;
    let mut branches = Vec::new();
    for (b, _) in repo.branches(None).map_err(error)?.flatten() {
        if b.get().symbolic_target().is_some() {
            continue;
        }
        if let Ok(Some(name)) = b.name() {
            if name.ends_with("/HEAD") || name == "HEAD" {
                continue;
            }
            branches.push(name.to_owned());
        }
    }
    let mut out = History {
        root,
        branches,
        rows: vec![],
        more: false,
    };
    if repo.is_empty().map_err(error)? {
        return Ok(out);
    }
    let reference = if branch.is_empty() {
        "--all".to_owned()
    } else {
        let branch = repo
            .find_branch(branch, git2::BranchType::Local)
            .or_else(|_| repo.find_branch(branch, git2::BranchType::Remote))
            .map_err(error)?;
        branch
            .get()
            .peel_to_commit()
            .map_err(error)?
            .id()
            .to_string()
    };
    // --follow 配合 --skip 会在跳过重命名提交时丢失旧路径，先跟踪再分页。
    let mut remaining = if follow { skip } else { 0 };
    let count = format!("-{}", limit + remaining + 1);
    let skip_arg = format!("--skip={skip}");
    let mut args = vec![
        "log",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--format=%H",
        "--name-status",
        "-z",
    ];
    if skip > 0 && !follow {
        args.push(&skip_arg);
    }
    args.push(&count);
    if follow {
        args.push("--follow");
    }
    args.extend([reference.as_str(), "--", &file]);
    // 流式读取并按记录跳过前缀，避免 --follow 深分页触及 256 KiB 输出截断上限。
    let mut child = git_command(&out.root, &args).spawn().map_err(error)?;
    let err = child.stderr.take().ok_or("stderr")?;
    let stderr = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = err.take(64 * 1024).read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let stdout = child.stdout.take().ok_or("stdout")?;
    let mut reader = BufReader::new(stdout);
    let mut token = Vec::new();
    let next_token = |reader: &mut BufReader<_>, buf: &mut Vec<u8>| -> Result<Option<String>, String> {
        buf.clear();
        let n = reader.read_until(0, buf).map_err(error)?;
        if n == 0 {
            return Ok(None);
        }
        if buf.last() == Some(&0) {
            buf.pop();
        }
        Ok(Some(String::from_utf8_lossy(buf).into_owned()))
    };
    let mut truncated = false;
    while let Some(hash) = next_token(&mut reader, &mut token)? {
        if out.rows.len() == limit {
            out.more = true;
            truncated = true;
            break;
        }
        let id = Oid::from_str(hash.trim()).map_err(error)?;
        let Some(kind) = next_token(&mut reader, &mut token)?.and_then(|v| v.trim().chars().next())
        else {
            break;
        };
        let Some(old) = next_token(&mut reader, &mut token)? else {
            break;
        };
        let path = if matches!(kind, 'R' | 'C') {
            next_token(&mut reader, &mut token)?.ok_or("rename")?
        } else {
            old.clone()
        };
        if remaining > 0 {
            remaining -= 1;
            continue;
        }
        let c = repo.find_commit(id).map_err(error)?;
        let time = c.time().seconds();
        let date = chrono::DateTime::from_timestamp(time, 0)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let a = c.author();
        out.rows.push(Revision {
            id,
            path,
            old,
            kind,
            title: c.summary().unwrap_or_default().into(),
            author: a.name().unwrap_or_default().into(),
            email: a.email().unwrap_or_default().into(),
            time,
            date,
        });
    }
    drop(reader);
    if truncated {
        let _ = child.kill();
    }
    let status = child.wait().map_err(error)?;
    let err = stderr.join().map_err(|_| "stderr")?;
    if !truncated && !status.success() {
        return Err(err.trim().to_owned());
    }
    Ok(out)
}

pub(crate) struct Line {
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    pub highlights: Vec<(Range<usize>, u8)>,
}
pub(crate) struct Content {
    pub lines: Vec<Line>,
    pub detail: log::Detail,
    pub binary: bool,
    pub limit_reason: Option<LimitReason>,
    pub version: Vec<usize>,
    pub marks: Vec<(usize, usize, bool)>,
    pub widest: usize,
    pub version_widest: usize,
}

fn find_blob<'a>(repo: &'a Repository, c: &git2::Commit, path: &str) -> Option<git2::Blob<'a>> {
    let entry = c.tree().ok()?.get_path(Path::new(path)).ok()?;
    if entry.kind() != Some(git2::ObjectType::Blob) {
        return None;
    }
    repo.find_blob(entry.id()).ok()
}

type Highlights = Vec<(Range<usize>, u8)>;

// Parse each revision in source coordinates, then split and expand tabs only
// for presentation. Deletions belong to the old blob, even across a rename.
fn revision_colors(path: &str, bytes: &[u8]) -> Vec<Highlights> {
    let text = String::from_utf8_lossy(bytes);
    let spans = krosna_native_editor::native::SyntaxHighlighter::new(Path::new(path))
        .spans_bytes(&text);
    let mut offset = 0;
    let mut index = 0;
    text.split_inclusive('\n').map(|raw| {
        let line = raw.trim_end_matches(['\r', '\n']);
        let mut result = vec![];
        let mut prior = 0;
        let mut extra = 0;
        let mut display = |column: usize| {
            extra += line[prior..column].bytes().filter(|&b| b == b'\t').count() * 3;
            prior = column;
            column + extra
        };
        while index < spans.len() && spans[index].0.end <= offset { index += 1; }
        for (range, kind) in &spans[index..] {
            if range.start >= offset + line.len() { break; }
            let a = range.start.saturating_sub(offset);
            let b = (range.end - offset).min(line.len());
            if a < b { result.push((display(a)..display(b), *kind)); }
        }
        offset += raw.len();
        result
    }).collect()
}

#[test]
fn revision_colors_preserve_multiline_context_and_display_columns() {
    let lines = revision_colors("test.rs", b"/*\r\n\t42\r\n*/ let a =\t42;\n");
    assert_eq!(lines[1], vec![(0..6, 6)]);
    assert!(lines[2].contains(&(14..16, 2)), "{lines:?}");
}

pub(crate) fn content(root: &Path, r: &Revision) -> Result<Content, String> {
    let repo = Repository::open(root).map_err(error)?;
    let detail = log::inspect(root, r.id, &r.path).map_err(error)?;
    let c = repo.find_commit(r.id).map_err(error)?;
    let before = if c.parent_count() == 0 || r.kind == 'A' {
        None
    } else {
        // 优先从 parent(0) 读取；merge 提交或拷贝提交找不到时回退检查后续父提交。
        (0..c.parent_count()).find_map(|i| {
            let parent = c.parent(i).ok()?;
            find_blob(&repo, &parent, &r.old)
        })
    };
    let after = if r.kind == 'D' {
        None
    } else {
        find_blob(&repo, &c, &r.path)
    };
    let mut result = Content {
        lines: vec![],
        detail,
        binary: false,
        limit_reason: None,
        version: vec![],
        marks: vec![],
        widest: 0,
        version_widest: 0,
    };
    for b in [before.as_ref(), after.as_ref()].into_iter().flatten() {
        if b.size() > MAX_FILE_BYTES {
            result.limit_reason = Some(LimitReason::Bytes);
            return Ok(result);
        }
        if b.is_binary() {
            result.binary = true;
            return Ok(result);
        }
    }
    let a = before.as_ref().map_or(&[][..], |b| b.content());
    let b = after.as_ref().map_or(&[][..], |b| b.content());
    // 避免对大量短行构建过大的全上下文补丁。
    if [a, b]
        .iter()
        .any(|v| v.iter().filter(|&&c| c == 10).count() > MAX_FILE_LINES)
    {
        result.limit_reason = Some(LimitReason::Lines);
        return Ok(result);
    }
    let mut opts = git2::DiffOptions::new();
    opts.context_lines(MAX_FILE_LINES as u32 + 2);
    let patch = git2::Patch::from_buffers(a, None, b, None, Some(&mut opts)).map_err(error)?;
    let mut new_colors = revision_colors(&r.path, b);
    let mut old_colors = if a == b { vec![] } else { revision_colors(&r.old, a) };
    for i in 0..patch.num_hunks() {
        let (_, n) = patch.hunk(i).map_err(error)?;
        for j in 0..n {
            let l = patch.line_in_hunk(i, j).map_err(error)?;
            if !matches!(l.origin(), ' ' | '+' | '-') {
                continue;
            }
            let text = String::from_utf8_lossy(l.content())
                .trim_end_matches(['\r', '\n'])
                .replace('\t', "    ");
            let highlights = l.new_lineno().and_then(|line| new_colors.get_mut(line as usize - 1))
                .or_else(|| l.old_lineno().and_then(|line| old_colors.get_mut(line as usize - 1)))
                .map(std::mem::take).unwrap_or_default();
            result.lines.push(Line {
                old: l.old_lineno(),
                new: l.new_lineno(),
                text,
                highlights,
            });
        }
    }
    if a == b {
        result.lines = String::from_utf8_lossy(b)
            .lines()
            .enumerate()
            .map(|(i, s)| {
                let text = s.replace('\t', "    ");
                let highlights = std::mem::take(&mut new_colors[i]);
                Line {
                    old: Some(i as u32 + 1),
                    new: Some(i as u32 + 1),
                    text,
                    highlights,
                }
            })
            .collect();
    }
    let mut widest = 0;
    let mut widest_new = 0;
    for (i, line) in result.lines.iter().enumerate() {
        let width = line.text.len();
        if width > widest {
            result.widest = i;
            widest = width;
        }
        if line.new.is_some() {
            if width > widest_new {
                result.version_widest = result.version.len();
                widest_new = width;
            }
            result.version.push(i);
        }
        if line.new.is_none() || line.old.is_none() {
            let added = line.old.is_none();
            if let Some(last) = result.marks.last_mut().filter(|m| m.1 == i && m.2 == added) {
                last.1 += 1;
            } else if result.marks.len() < MAX_OVERVIEW_MARKS {
                result.marks.push((i, i + 1, added));
            }
        }
    }
    Ok(result)
}
