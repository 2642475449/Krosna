//! Conservative lexical fallback. A checkpoint stores the state *before* the
//! next byte. Unknown grammars get plain text, never a guessed partial parse.
use super::{document::Span, Token};
use crate::snapshot::DocumentSnapshot;
use std::{collections::BTreeMap, ops::Range, sync::Mutex};
#[derive(Clone, Copy, Default)]
enum State {
    #[default]
    Code,
    Quoted(u8, bool),
    Line,
    Block(bool),
}
pub(super) struct Checkpoints {
    go: bool,
    enabled: bool,
    states: Mutex<BTreeMap<usize, State>>,
}
impl Checkpoints {
    pub fn new(ext: &str) -> Self {
        Self {
            go: ext == "go",
            enabled: matches!(ext, "json" | "jsonc" | "jsonl" | "go"),
            states: Default::default(),
        }
    }
    pub fn scan(
        &self,
        doc: &DocumentSnapshot,
        range: Range<usize>,
        cancel: &dyn Fn() -> bool,
    ) -> Vec<Span> {
        if !self.enabled || range.len() > 1024 * 1024 {
            return vec![];
        }
        let mut states = self.states.lock().unwrap();
        let (mut at, mut state) = states
            .range(..=range.start)
            .next_back()
            .map(|(&at, &s)| (at, s))
            .unwrap_or_default();
        let mut run = at;
        let mut last = at;
        let mut lines = 0;
        let mut out = vec![];
        while at < range.end {
            if doc.stale() || cancel() {
                return vec![];
            }
            let Ok(bytes) = doc.read(at, 65537) else {
                return vec![];
            };
            let base = at;
            while at - base < 65536 && at < range.end {
                let i = at - base;
                let b = bytes[i];
                let next = bytes.get(i + 1).copied();
                let mut finish = None;
                match state {
                    State::Code => {
                        if b == b'/' && matches!(next, Some(b'/' | b'*')) {
                            run = at;
                            state = if next == Some(b'*') {
                                State::Block(false)
                            } else {
                                State::Line
                            };
                            at += 1;
                        } else if b == b'"' || (self.go && matches!(b, 39 | 96)) {
                            run = at;
                            state = State::Quoted(b, false);
                        }
                    }
                    State::Quoted(q, escaped) => {
                        if b == q && !escaped {
                            let key = !self.go
                                && bytes[i + 1..].iter().find(|c| !c.is_ascii_whitespace())
                                    == Some(&b':');
                            finish = Some(if key { Token::Property } else { Token::String });
                        } else {
                            state = State::Quoted(q, !escaped && q != 96 && b == b'\\')
                        }
                    }
                    State::Line => {
                        if b == b'\n' {
                            finish = Some(Token::Comment)
                        }
                    }
                    State::Block(star) => {
                        if star && b == b'/' {
                            finish = Some(Token::Comment)
                        } else {
                            state = State::Block(b == b'*')
                        }
                    }
                }
                at += 1;
                if let Some(token) = finish {
                    if at > range.start {
                        out.push((run..at, token as u8))
                    }
                    state = State::Code;
                }
                if b == b'\n' {
                    lines += 1
                }
                if at - last >= 65536 || lines >= 256 {
                    if states.len() < 32768 {
                        states.insert(at, state);
                    }
                    last = at;
                    lines = 0;
                }
            }
        }
        match state {
            State::Code => {}
            State::Quoted(..) => out.push((run..at, Token::String as u8)),
            _ => out.push((run..at, Token::Comment as u8)),
        }
        out
    }
}
