use super::{error, run};
use krosna_native_editor::Document;
use std::{ops::Range, path::Path};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Ours,
    Theirs,
    Both,
}
#[derive(Debug, Clone)]
pub struct Block {
    range: Range<usize>,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
    pub choice: Option<Choice>,
}
pub fn parse(text: &str) -> Option<Vec<Block>> {
    // 只接受完整的标准或 diff3 标记。嵌套、异常、无标记的冲突交给手动处理。
    let mut blocks = Vec::new();
    let mut start = None;
    let mut base = None;
    let mut separator = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let next = at + line.len();
        let token = line.trim_end_matches(['\n', '\r']);
        let marker = token.split_once(' ').map_or(token, |p| p.0);
        match marker {
            "<<<<<<<" if start.is_none() => start = Some((at, next)),
            "|||||||" if start.is_some() && separator.is_none() && base.is_none() => {
                base = Some(at)
            }
            "=======" if start.is_some() && separator.is_none() && token == marker => {
                separator = Some((at, next))
            }
            ">>>>>>>" if separator.is_some() => {
                let (begin, left) = start.take()?;
                let (middle, right) = separator.take()?;
                blocks.push(Block {
                    range: begin..next,
                    ours: left..base.take().unwrap_or(middle),
                    theirs: right..at,
                    choice: None,
                });
                if blocks.len() > 128 {
                    return None;
                }
            }
            "<<<<<<<" | "=======" | "|||||||" | ">>>>>>>" => return None,
            _ if ["<<<<<<<", "=======", "|||||||", ">>>>>>>"]
                .iter()
                .any(|m| token.starts_with(m)) =>
            {
                return None
            }
            _ => {}
        }
        at = next;
    }
    (start.is_none() && !blocks.is_empty()).then_some(blocks)
}
pub fn resolve(source: &str, choices: &[Choice]) -> Option<String> {
    let blocks = parse(source)?;
    if blocks.len() != choices.len() {
        return None;
    }
    let mut out = String::new();
    let mut at = 0;
    for (block, choice) in blocks.into_iter().zip(choices) {
        out.push_str(&source[at..block.range.start]);
        if *choice != Choice::Theirs {
            out.push_str(&source[block.ours]);
        }
        if *choice != Choice::Ours {
            out.push_str(&source[block.theirs]);
        }
        at = block.range.end;
    }
    out.push_str(&source[at..]);
    Some(out)
}
fn checked(dir: &Path, path: &str) -> Result<std::path::PathBuf, String> {
    let root = dunce::canonicalize(dir).map_err(error)?;
    let file = root.join(path);
    if dunce::canonicalize(&file).map_err(error)? != file
        || !file.starts_with(&root)
        || file.strip_prefix(&root).map_err(error)?.starts_with(".git")
    {
        return Err("manualConflict".into());
    }
    Ok(file)
}
pub fn read(dir: &Path, path: &str) -> Result<String, String> {
    match crate::model::read(&checked(dir, path)?).map_err(error)? {
        crate::model::Preview::Text(text) => {
            Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
        }
        _ => Err("manualConflict".into()),
    }
}
pub fn apply(dir: &Path, path: &str, source: &str, choices: &[Choice]) -> Result<String, String> {
    let result = resolve(source, choices).ok_or("manualConflict")?;
    let mut doc = Document::open(checked(dir, path)?).map_err(error)?;
    if doc.len() != source.len() as u64 || doc.read_text(0, source.len()).map_err(error)? != source
    {
        return Err("fileChanged".into());
    }
    doc.replace(0..doc.len(), &result).map_err(error)?;
    doc.save().map_err(error)?;
    if read(dir, path)? != result {
        return Err("fileChanged".into());
    }
    run(dir, &["add", "--", path])
}
#[test]
fn mixed_diff3_choices_keep_context_and_line_endings() {
    let s="head\r\n<<<<<<< HEAD\r\n左\r\n||||||| base\r\nold\r\n=======\r\n右\r\n>>>>>>> topic\r\nmiddle\r\n<<<<<<< HEAD\r\nx\r\n=======\r\ny\r\n>>>>>>> topic\r\nend";
    assert_eq!(
        resolve(s, &[Choice::Both, Choice::Theirs]).as_deref(),
        Some("head\r\n左\r\n右\r\nmiddle\r\ny\r\nend")
    );
    assert!(resolve(s, &[Choice::Ours]).is_none());
    assert!(parse("<<<<<<< HEAD\n<<<<<<< nested\n=======\n>>>>>>>\n").is_none());
    assert!(parse("<<<<<<< HEAD\nfoo\n=======\nbar").is_none());
}
