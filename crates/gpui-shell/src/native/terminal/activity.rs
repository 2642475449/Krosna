//! 对应 terminalAgentInterrupt.ts 和 agentUserResponse.ts。只在 PTY 写入成功后确认，
//! 终端内容只在本地比较取消提示，不传递提示词或终端原文。
use super::completion::Report;
use crate::{hook_ingest::CliActivity, model::Agent};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(2);
pub(super) const SETTLE: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Submitted,
    Response(u64, &'static str),
    Interrupted(u64, u64),
}

struct Pending {
    signal: Signal,
    written: bool,
    evidence: bool,
    scheduled: bool,
    title_working: bool,
    at: Instant,
    markers: HashMap<String, usize>,
}

pub(super) struct Tracker {
    agent: Agent,
    sender: async_channel::Sender<Report>,
    baseline: Option<(CliActivity, u64)>,
    program: bool,
    working_title: bool,
    first_escape: Option<Instant>,
    pending: Option<Pending>,
    ticket: u64,
    draft: crate::session_titles::Input,
}

fn program_status(agent: Agent, data: &str) -> Option<bool> {
    if data.len() > 4096 {
        return None;
    }
    let app = match agent {
        Agent::Codex => "codex",
        Agent::Claude => "claude-code",
        _ => return None,
    };
    let mut fields = data
        .split(':')
        .filter_map(|s| s.split_once('='))
        .collect::<HashMap<_, _>>();
    if fields.remove("app") != Some(app) || fields.get("parent").is_some_and(|s| !s.is_empty()) {
        return None;
    }
    match fields.get("state").copied() {
        Some("working") => Some(true),
        Some("idle" | "done") => Some(false),
        _ => None,
    }
}

fn markers(agent: Agent, screen: &vt100::Screen) -> HashMap<String, usize> {
    use std::sync::LazyLock;
    static CODEX: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)^(?:■\s*)?(?:(?:Conversation|Turn) interrupted\b|Interrupted\s*[·—-]\s*Tell the model what to do differently)"
    ).expect("codex interrupt")
    });
    static CLAUDE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(?:⎿\s*)?Interrupted\s*·\s*What should Claude do instead\??$")
            .expect("claude interrupt")
    });
    let pattern = match agent {
        Agent::Codex => &CODEX,
        Agent::Claude => &CLAUDE,
        _ => return HashMap::new(),
    };
    let mut result = HashMap::new();
    for line in screen.rows(0, screen.size().1) {
        let line = line.trim();
        if pattern.is_match(line) {
            *result.entry(line.to_owned()).or_default() += 1;
        }
    }
    result
}

impl Tracker {
    pub(super) fn new(agent: Agent, sender: async_channel::Sender<Report>) -> Self {
        Self {
            agent,
            sender,
            baseline: None,
            program: false,
            working_title: false,
            first_escape: None,
            pending: None,
            ticket: 0,
            draft: Default::default(),
        }
    }
    pub(super) fn reset(&mut self, baseline: Option<(CliActivity, u64)>) {
        self.baseline = baseline;
        self.cancel();
    }
    fn cancel(&mut self) {
        self.ticket = self.ticket.wrapping_add(1);
        self.pending = None;
        self.first_escape = None;
    }
    pub(super) fn prepare(&mut self, data: &str, screen: &vt100::Screen) {
        if data.contains(['\r', '\n']) {
            self.cancel();
        }
        let Some((activity, rev)) = self.baseline else {
            return;
        };
        let enter = matches!(data, "\r" | "\n");
        let escape = matches!(data, "\x1b" | "\x1b[27u" | "\x1b[27;1u" | "\x1b[27;1:1u");
        let ctrl_c = matches!(data, "\x03" | "\x1b[99;5u" | "\x1b[99;5:1u");
        let now = Instant::now();
        let mut prior = HashMap::new();
        let signal = match activity {
            CliActivity::Running if escape || (ctrl_c && self.agent != Agent::Codex) => {
                if escape
                    && self.agent == Agent::OpenCode
                    && !self
                        .first_escape
                        .is_some_and(|at| now.duration_since(at) <= WINDOW)
                {
                    self.first_escape = Some(now);
                    return;
                }
                self.cancel();
                if !self.program {
                    prior = markers(self.agent, screen);
                }
                Signal::Interrupted(rev, self.ticket)
            }
            CliActivity::Permission => Signal::Response(rev, "permission_request"),
            CliActivity::WaitingInput => Signal::Response(rev, "waiting_input"),
            _ => return,
        };
        self.pending = Some(Pending {
            signal,
            written: false,
            scheduled: false,
            evidence: enter && activity == CliActivity::Permission,
            title_working: self.working_title,
            at: now,
            markers: prior,
        });
    }
    pub(super) fn written(&mut self, data: &str) {
        if self.draft.submitted(data) {
            let _ = self.sender.try_send(Report::Activity(Signal::Submitted));
        }
        if let Some(p) = &mut self.pending {
            p.written = true;
        }
        self.settle();
    }
    fn settle(&mut self) {
        let Some(p) = &mut self.pending else { return };
        if p.written && p.evidence && !p.scheduled {
            p.scheduled = true;
            let _ = self.sender.try_send(Report::Activity(p.signal));
            if matches!(p.signal, Signal::Response(..)) {
                self.pending = None;
            }
        }
    }
    pub(super) fn confirm(&mut self, ticket: u64) -> bool {
        if self.ticket != ticket || !self.pending.as_ref().is_some_and(|p| p.scheduled) {
            return false;
        }
        self.cancel();
        true
    }
    fn observe(&mut self, working: bool) {
        let Some(p) = &mut self.pending else { return };
        match p.signal {
            Signal::Interrupted(..) if working || p.at.elapsed() > WINDOW => {
                self.cancel();
                return;
            }
            Signal::Response(..) if !working => return,
            _ => {}
        }
        if !p.evidence {
            p.evidence = true;
            self.settle();
        }
    }
    pub(super) fn program(&mut self, data: &str) {
        if data == "state=clear" {
            self.program = false;
            self.cancel();
        } else if let Some(working) = program_status(self.agent, data) {
            self.program = true;
            self.observe(working);
        }
    }
    pub(super) fn title(&mut self, title: &[u8]) {
        let Ok(title) = std::str::from_utf8(title) else {
            return;
        };
        let working = match (self.agent, title.trim_start().chars().next()) {
            (Agent::Claude, Some('\u{2800}'..='\u{28ff}' | '◐'..='◓'))
            | (Agent::Antigravity, Some('✦' | '⏲')) => true,
            (Agent::Claude, Some('✳')) | (Agent::Antigravity, Some('◇')) => false,
            _ => return,
        };
        self.working_title = working;
        if !self.program
            && self
                .pending
                .as_ref()
                .is_some_and(|p| p.title_working && matches!(p.signal, Signal::Interrupted(..)))
        {
            self.observe(working);
        }
    }
    pub(super) fn screen(&mut self, screen: &vt100::Screen) {
        let Some(p) = &self.pending else { return };
        if self.program || p.evidence || !matches!(p.signal, Signal::Interrupted(..)) {
            return;
        }
        if p.at.elapsed() > WINDOW {
            self.cancel();
            return;
        }
        if markers(self.agent, screen)
            .iter()
            .any(|(line, count)| *count > p.markers.get(line).copied().unwrap_or(0))
        {
            self.observe(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup(
        agent: Agent,
        state: CliActivity,
    ) -> (Tracker, async_channel::Receiver<Report>, vt100::Parser) {
        let (tx, rx) = async_channel::bounded(8);
        let mut tracker = Tracker::new(agent, tx);
        tracker.reset(Some((state, 42)));
        (tracker, rx, vt100::Parser::new(10, 100, 0))
    }

    #[test]
    fn fragmented_osc_reaches_the_waiting_session() {
        use crate::terminal::pty::Reports;
        let (mut tracker, rx, p) = setup(Agent::Codex, CliActivity::WaitingInput);
        tracker.prepare("\r", p.screen());
        tracker.written("\r");
        let (tx, reply) = std::sync::mpsc::sync_channel(1);
        let callbacks = Reports(tx, Default::default(), None, Some(tracker));
        let mut parser = vt100::Parser::new_with_callbacks(10, 40, 0, callbacks);
        parser.process(b"\x1b]7501;?\x1b\\");
        assert_eq!(reply.try_recv().as_deref(), Ok("\x1b]7501;?\x1b\\"));
        parser.process(b"\x1b]7501;app=codex:state=work");
        assert!(rx.is_empty());
        parser.process(b"ing\x07");
        assert_eq!(
            rx.try_recv(),
            Ok(Report::Activity(Signal::Response(42, "waiting_input")))
        );
    }

    #[test]
    fn codex_escape_requires_root_idle_and_successful_write() {
        let (mut t, rx, p) = setup(Agent::Codex, CliActivity::Running);
        t.prepare("\x03", p.screen());
        t.written("\x03");
        t.program("app=codex:state=idle");
        assert!(rx.is_empty());
        t.prepare("\x1b", p.screen());
        t.program("app=codex:parent=child:state=idle");
        t.written("\x1b");
        assert!(rx.is_empty());
        t.program("app=codex:state=done");
        let Report::Activity(Signal::Interrupted(42, id)) = rx.try_recv().expect("idle") else {
            panic!()
        };
        t.program("app=codex:state=working");
        assert!(!t.confirm(id));
        t.prepare("\x1b[27u", p.screen());
        t.program("app=codex:state=idle");
        assert!(rx.is_empty());
        t.written("\x1b[27u");
        let Report::Activity(Signal::Interrupted(42, id)) = rx.try_recv().expect("ack") else {
            panic!()
        };
        assert!(t.confirm(id));
        assert!(!t.confirm(id));
    }

    #[test]
    fn cancellation_must_be_new_and_same_turn() {
        let (mut t, rx, mut p) = setup(Agent::Codex, CliActivity::Running);
        p.process(b"Turn interrupted\r\n");
        t.prepare("\x1b", p.screen());
        t.written("\x1b");
        t.screen(p.screen());
        assert!(rx.is_empty());
        p.process(b"Turn interrupted\r\n");
        t.screen(p.screen());
        let Report::Activity(Signal::Interrupted(_, id)) = rx.try_recv().expect("new line") else {
            panic!()
        };
        t.reset(Some((CliActivity::Running, 43)));
        assert!(!t.confirm(id));
    }

    #[test]
    fn only_explicit_approval_enter_or_resumed_program_confirms_input() {
        let (mut t, rx, p) = setup(Agent::Claude, CliActivity::WaitingInput);
        t.prepare("\r", p.screen());
        t.written("\r");
        t.program("app=codex:state=working");
        assert!(rx.is_empty());
        t.program("app=claude-code:state=working");
        assert_eq!(
            rx.try_recv(),
            Ok(Report::Activity(Signal::Response(42, "waiting_input")))
        );
        t.reset(Some((CliActivity::Permission, 43)));
        t.prepare("\x1b[200~a\nb\x1b[201~", p.screen());
        t.written("\x1b[200~a\nb\x1b[201~");
        assert!(rx.is_empty());
        t.prepare("\r", p.screen());
        t.written("\r");
        assert_eq!(rx.try_recv(), Ok(Report::Activity(Signal::Submitted)));
        assert_eq!(
            rx.try_recv(),
            Ok(Report::Activity(Signal::Response(43, "permission_request")))
        );
    }

    #[test]
    fn title_and_timeout_are_scoped_to_the_interrupt() {
        let (mut t, rx, p) = setup(Agent::Claude, CliActivity::Running);
        for expired in [true, false] {
            t.title("⠁ busy".as_bytes());
            t.prepare("\x03", p.screen());
            t.written("\x03");
            if expired {
                t.pending.as_mut().expect("pending").at -= WINDOW;
            }
            t.title("✳ idle".as_bytes());
            assert_eq!(rx.is_empty(), expired);
        }
        let (mut t, _, p) = setup(Agent::OpenCode, CliActivity::Running);
        t.prepare("\x1b", p.screen());
        assert!(t.pending.is_none());
        t.prepare("\x1b", p.screen());
        assert!(t.pending.is_some());
    }
}
