//! What is selected, and what each key does. Knows nothing about drawing.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::browse::Browse;
use super::loader::{Loaded, Pair, Request};
use super::timeline::{Axis, Point};
use crate::model::{Name, RelPath};
use crate::report::{self, Line, Style};
use crate::snapshot::Entry;
use crate::{Error, Result};

pub const MIN_WIDTH: usize = 40;
pub const MIN_HEIGHT: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Answer,
    Browse,
}

/// What the caller has to do after a key or an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Load what [`State::request`] returns.
    Load,
    Quit,
}

pub struct State {
    pub root: String,
    /// Oldest first, never empty.
    pub snapshots: Vec<Entry>,
    pub points: Vec<Point>,
    /// The selected pair. `from < to` unless there is only one snapshot.
    pub from: usize,
    pub to: usize,
    pub mode: Mode,
    pub help: Option<usize>,
    /// `None` while the selected pair is being compared.
    pub pair: Option<Pair>,
    /// The answer for `pair` at the current width.
    pub answer: Vec<Line>,
    pub scroll: usize,
    pub browse: Browse,
    /// The folder to open again once the next pair is there.
    open: RelPath,
    /// Why snapshots are missing from the timeline.
    pub skipped: Vec<String>,
    pub width: usize,
    pub height: usize,
}

/// How many lines each part of the screen gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The line that explains the axis.
    pub caption: bool,
    pub chart: usize,
    /// The words below the marks.
    pub labels: bool,
    /// Empty lines and column titles.
    pub airy: bool,
    pub body: usize,
}

enum Move {
    Up(usize),
    Down(usize),
    Start,
    End,
}

impl Move {
    fn apply(&self, at: usize, last: usize) -> usize {
        match self {
            Move::Up(n) => at.saturating_sub(*n),
            Move::Down(n) => at.saturating_add(*n).min(last),
            Move::Start => 0,
            Move::End => last,
        }
    }
}

impl State {
    /// `snapshots` holds at least one. The two newest are selected, as in a
    /// normal run of `whatgrew`.
    pub fn new(root: &str, snapshots: Vec<Entry>, damaged: &[Error]) -> State {
        let to = snapshots.len().saturating_sub(1);
        let mut state = State {
            root: Name::from(root).to_string(),
            points: Vec::new(),
            snapshots,
            from: to.saturating_sub(1),
            to,
            mode: Mode::Answer,
            help: None,
            pair: None,
            answer: Vec::new(),
            scroll: 0,
            browse: Browse::default(),
            open: RelPath::default(),
            skipped: damaged.iter().map(describe).collect(),
            width: 0,
            height: 0,
        };
        state.measure();
        state
    }

    fn measure(&mut self) {
        let point =
            |e: &Entry| Point { time: e.header.meta.created_ms, size: e.header.total.alloc };
        self.points = self.snapshots.iter().map(point).collect();
    }

    pub fn is_loading(&self) -> bool {
        self.pair.is_none()
    }

    /// With one snapshot there is nothing to compare, only sizes to show.
    pub fn is_baseline(&self) -> bool {
        self.from == self.to
    }

    pub fn is_too_small(&self) -> bool {
        self.width < MIN_WIDTH || self.height < MIN_HEIGHT
    }

    pub fn request(&self) -> Request {
        let from = (!self.is_baseline()).then(|| self.snapshots[self.from].clone());
        Request { from, to: self.snapshots[self.to].clone() }
    }

    pub fn layout(&self) -> Layout {
        let cut = Axis::new(&self.points).start > 0;
        let (chart, labels, airy) = match self.height {
            ..14 => (2, false, false),
            14..20 => (3, true, false),
            20..28 => (4, true, true),
            28..40 => (6, true, true),
            _ => (8, true, true),
        };
        let caption = cut || labels;
        // The title, the axis and the keys take one line each.
        let used = 3
            + chart
            + usize::from(caption)
            + usize::from(labels)
            + usize::from(airy)
            + usize::from(!self.skipped.is_empty());
        Layout { caption, chart, labels, airy, body: self.height.saturating_sub(used) }
    }

    /// Rows of the open folder that fit on the screen.
    pub fn browse_rows(&self) -> usize {
        let layout = self.layout();
        layout.body.saturating_sub(if layout.airy { 4 } else { 1 }).max(1)
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        let new_width = self.width != width;
        (self.width, self.height) = (width, height);
        if new_width {
            self.write_answer();
        }
        self.settle();
    }

    fn write_answer(&mut self) {
        let Some(pair) = &self.pair else { return };
        // Beyond 140 the eye loses the line between number and path. Folders
        // that are missing have to be named here, there is no option for it.
        let style = Style {
            color: false,
            width: self.width.clamp(30, 140),
            list_skipped: true,
            hints: false,
        };
        self.answer = if self.is_baseline() {
            report::space(&pair.comparison, &style, false)
        } else {
            report::changes(&pair.comparison, &style, false)
        };
    }

    /// Keeps every scroll position within its content.
    fn settle(&mut self) {
        self.scroll = self.scroll.min(self.last_scroll());
        self.help = self.help.map(|at| at.min(self.last_help()));
        self.browse.show(self.browse_rows());
    }

    /// Lines of the answer that fit on the screen, below the times of the pair.
    pub fn answer_rows(&self) -> usize {
        self.layout().body.saturating_sub(1)
    }

    fn last_scroll(&self) -> usize {
        self.answer.len().saturating_sub(self.answer_rows())
    }

    /// Help covers everything but the title and the keys.
    pub fn help_rows(&self) -> usize {
        self.height.saturating_sub(2)
    }

    fn last_help(&self) -> usize {
        super::screen::HELP.len().saturating_sub(self.help_rows())
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        // Windows also reports when a key is let go.
        if !key.is_press() {
            return Action::None;
        }
        let code = match key.code {
            // Caps lock should not disable the keys.
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            code => code,
        };
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('c') { Action::Quit } else { Action::None };
        }
        if code == KeyCode::Char('q') {
            return Action::Quit;
        }
        let action = self.press(code);
        self.settle();
        action
    }

    fn press(&mut self, code: KeyCode) -> Action {
        if let Some(step) = self.step(code) {
            self.go(&step);
            return Action::None;
        }
        if self.help.is_some() {
            self.help = None;
            return Action::None;
        }
        let (from, to) = (self.from, self.to);
        match code {
            KeyCode::Esc => return Action::Quit,
            KeyCode::Char('?') => self.help = Some(0),
            KeyCode::Tab | KeyCode::BackTab => {
                self.mode = if self.mode == Mode::Answer { Mode::Browse } else { Mode::Answer };
            }
            KeyCode::Char('u') => return self.select(from.saturating_sub(1), to),
            KeyCode::Char('i') if from + 1 < to => return self.select(from + 1, to),
            KeyCode::Char('o') if to > from + 1 => return self.select(from, to - 1),
            KeyCode::Char('p') => return self.select(from, (to + 1).min(self.snapshots.len() - 1)),
            _ => self.walk(code),
        }
        Action::None
    }

    fn step(&self, code: KeyCode) -> Option<Move> {
        let page = match (self.help, self.mode) {
            (Some(_), _) => self.help_rows(),
            (None, Mode::Answer) => self.answer_rows(),
            (None, Mode::Browse) => self.browse_rows(),
        };
        Some(match code {
            KeyCode::Up | KeyCode::Char('k') => Move::Up(1),
            KeyCode::Down | KeyCode::Char('j') => Move::Down(1),
            KeyCode::PageUp => Move::Up(page.max(1)),
            KeyCode::PageDown => Move::Down(page.max(1)),
            KeyCode::Home => Move::Start,
            KeyCode::End => Move::End,
            _ => return None,
        })
    }

    fn go(&mut self, step: &Move) {
        if let Some(at) = self.help {
            self.help = Some(step.apply(at, self.last_help()));
        } else if self.mode == Mode::Answer {
            self.scroll = step.apply(self.scroll, self.last_scroll());
        } else {
            let last = self.browse.rows.len().saturating_sub(1);
            self.browse.cursor = step.apply(self.browse.cursor, last);
        }
    }

    fn walk(&mut self, code: KeyCode) {
        let Some(pair) = self.pair.as_ref().filter(|_| self.mode == Mode::Browse) else { return };
        match code {
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                self.browse.enter(&pair.folders);
            }
            KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                self.browse.leave(&pair.folders);
            }
            _ => {}
        }
    }

    fn select(&mut self, from: usize, to: usize) -> Action {
        if (from, to) == (self.from, self.to) {
            return Action::None;
        }
        (self.from, self.to) = (from, to);
        self.forget();
        Action::Load
    }

    /// Old numbers must never show below new marks.
    fn forget(&mut self) {
        if let Some(pair) = self.pair.take() {
            self.open = pair.folders.path(self.browse.folder);
            // Freeing a million names takes longer than a key press may. If no
            // thread starts, it happens here.
            let _ = std::thread::Builder::new().spawn(move || drop(pair));
        }
        self.browse = Browse::default();
        self.answer.clear();
        self.scroll = 0;
    }

    /// Takes the answer to a request. Fails if no readable snapshot is left.
    pub fn loaded(&mut self, loaded: Loaded) -> Result<Action> {
        match loaded.result {
            Ok(pair) => {
                // The selection may have moved on in the meantime.
                if loaded.request == self.request() {
                    self.browse = Browse::open_path(&pair.folders, &self.open);
                    self.pair = Some(pair);
                    self.write_answer();
                    self.settle();
                }
                Ok(Action::None)
            }
            Err((id, error)) => self.remove(&id, error),
        }
    }

    fn remove(&mut self, broken: &str, error: Error) -> Result<Action> {
        let Some(at) = self.snapshots.iter().position(|e| e.id == broken) else {
            return Ok(Action::None);
        };
        if self.snapshots.len() == 1 {
            return Err(error);
        }
        let before = self.request();
        self.snapshots.remove(at);
        self.skipped.push(describe(&error));
        self.measure();
        let last = self.snapshots.len() - 1;
        // The older end moves to an older one, the newer end to a newer one.
        self.from -= usize::from(self.from > 0 && at <= self.from);
        self.to = (self.to - usize::from(at < self.to)).min(last);
        if self.from >= self.to {
            self.to = self.to.max(1).min(last);
            self.from = self.to.saturating_sub(1);
        }
        if self.request() == before {
            return Ok(Action::None);
        }
        self.forget();
        Ok(Action::Load)
    }
}

/// Short enough for one line: the id instead of the whole path.
fn describe(error: &Error) -> String {
    let id =
        |path: &std::path::Path| Name::from_os(path.file_stem().unwrap_or_default()).to_string();
    match error {
        Error::Damaged { path, reason } => format!("{} is damaged: {reason}", id(path)),
        Error::TooNew { path, .. } => format!("{} needs a newer whatgrew", id(path)),
        Error::Io { path, source, .. } => format!("{} cannot be read: {source}", id(path)),
        Error::Usage(message) => message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyEventKind, KeyEventState};

    use super::*;
    use crate::tui::testing::{Bench, DAY, snapshot};

    const MIB: u64 = 1 << 20;

    fn week() -> Bench {
        let day = |n: u64| {
            let folders = [("a", n * 5 * MIB), ("b/c", 50 * MIB), ("b/d", n * 2 * MIB)];
            snapshot(n as i64 * DAY, &folders)
        };
        let mut bench = Bench::new("/home/demo", (1..=5).map(day).collect());
        bench.load();
        bench
    }

    fn press(state: &mut State, code: KeyCode) -> Action {
        state.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn type_text(state: &mut State, text: &str) -> Vec<Action> {
        text.chars().map(|c| press(state, KeyCode::Char(c))).collect()
    }

    #[test]
    fn starts_with_the_two_newest() {
        let state = week().state;
        assert_eq!((state.from, state.to, state.mode), (3, 4, Mode::Answer));
        assert!(!state.is_loading());
    }

    #[test]
    fn moves_both_ends_without_crossing() {
        let mut state = week().state;
        let pairs = [
            ('p', (3, 4), Action::None),
            ('i', (3, 4), Action::None),
            ('o', (3, 4), Action::None),
            ('u', (2, 4), Action::Load),
            ('o', (2, 3), Action::Load),
            ('i', (2, 3), Action::None),
            ('u', (1, 3), Action::Load),
            ('i', (2, 3), Action::Load),
            ('U', (1, 3), Action::Load),
            ('u', (0, 3), Action::Load),
            ('u', (0, 3), Action::None),
            ('p', (0, 4), Action::Load),
        ];
        for (key, expected, action) in pairs {
            assert_eq!(press(&mut state, KeyCode::Char(key)), action, "{key}");
            assert_eq!((state.from, state.to), expected, "{key}");
        }
        assert!(state.is_loading() && state.answer.is_empty());
    }

    #[test]
    fn quits() {
        let mut state = week().state;
        assert_eq!(press(&mut state, KeyCode::Char('q')), Action::Quit);
        assert_eq!(press(&mut state, KeyCode::Esc), Action::Quit);
        let with = |c, modifiers| KeyEvent::new(KeyCode::Char(c), modifiers);
        assert_eq!(state.key(with('c', KeyModifiers::CONTROL)), Action::Quit);
        assert_eq!(state.key(with('u', KeyModifiers::CONTROL)), Action::None);
        assert_eq!(press(&mut state, KeyCode::Char('c')), Action::None);
    }

    #[test]
    fn ignores_releases() {
        let mut state = week().state;
        let release = |code| KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Release,
            state: KeyEventState::NONE,
        };
        for code in [KeyCode::Char('q'), KeyCode::Char('u'), KeyCode::Tab] {
            assert_eq!(state.key(release(code)), Action::None);
        }
        assert_eq!((state.from, state.mode), (3, Mode::Answer));
    }

    #[test]
    fn help_opens_scrolls_and_closes() {
        let mut state = week().state;
        state.resize(40, 10);
        press(&mut state, KeyCode::Char('?'));
        press(&mut state, KeyCode::End);
        assert_eq!(state.help, Some(super::super::screen::HELP.len() - 8));
        press(&mut state, KeyCode::Home);
        assert_eq!(state.help, Some(0));
        assert_eq!(press(&mut state, KeyCode::Esc), Action::None);
        assert_eq!(state.help, None);
        press(&mut state, KeyCode::Char('?'));
        assert_eq!(press(&mut state, KeyCode::Char('q')), Action::Quit);
    }

    #[test]
    fn scrolls_the_answer_within_its_length() {
        let mut state = week().state;
        press(&mut state, KeyCode::Down);
        assert_eq!(state.scroll, 0, "everything fits");
        state.resize(100, 10);
        press(&mut state, KeyCode::End);
        assert_eq!(state.scroll + state.answer_rows(), state.answer.len());
        press(&mut state, KeyCode::Char('k'));
        press(&mut state, KeyCode::PageUp);
        press(&mut state, KeyCode::PageUp);
        assert_eq!(state.scroll, 0);
    }

    #[test]
    fn browses_and_keeps_the_folder_for_the_next_pair() {
        let mut bench = week();
        press(&mut bench.state, KeyCode::Tab);
        press(&mut bench.state, KeyCode::Down);
        press(&mut bench.state, KeyCode::Enter);
        let open = |state: &State| {
            state.pair.as_ref().unwrap().folders.path(state.browse.folder).to_string()
        };
        assert_eq!(open(&bench.state), "b");
        assert_eq!(type_text(&mut bench.state, "uu"), [Action::Load; 2]);
        // Browsing without a tree does nothing, and is no reason to fail.
        press(&mut bench.state, KeyCode::Enter);
        press(&mut bench.state, KeyCode::End);
        bench.load();
        assert_eq!(open(&bench.state), "b");
        press(&mut bench.state, KeyCode::Backspace);
        assert_eq!((open(&bench.state).as_str(), bench.state.browse.cursor), (".", 1));
        press(&mut bench.state, KeyCode::Tab);
        assert_eq!(bench.state.mode, Mode::Answer);
    }

    #[test]
    fn late_answers_are_dropped() {
        let mut bench = week();
        press(&mut bench.state, KeyCode::Char('u'));
        let late = bench.answer(bench.state.request());
        press(&mut bench.state, KeyCode::Char('u'));
        assert_eq!(bench.state.loaded(late).unwrap(), Action::None);
        assert!(bench.state.is_loading());
        bench.load();
        assert_eq!(bench.state.pair.as_ref().unwrap().comparison.report.net(), 21 * MIB as i64);
    }

    fn fail(state: &mut State, at: usize) -> Result<Action> {
        let entry = state.snapshots[at].clone();
        let error = Error::Damaged { path: entry.path.clone(), reason: "bad checksum".into() };
        state.loaded(Loaded { request: state.request(), result: Err((entry.id, error)) })
    }

    #[test]
    fn damaged_snapshots_leave_the_timeline() {
        let mut state = week().state;
        let ids = |s: &State| {
            [s.from, s.to].map(|i| s.snapshots[i].id.trim_start_matches('0').to_owned())
        };
        assert_eq!(ids(&state), ["3", "4"]);
        assert_eq!(fail(&mut state, 3).unwrap(), Action::Load);
        assert_eq!(ids(&state), ["2", "4"], "the older end moves back");
        assert_eq!(fail(&mut state, 3).unwrap(), Action::Load);
        assert_eq!(ids(&state), ["1", "2"], "there is nothing newer");
        assert_eq!(fail(&mut state, 0).unwrap(), Action::None);
        assert_eq!(ids(&state), ["1", "2"], "others do not matter");
        assert_eq!(state.points.len(), 2);
        assert_eq!(state.skipped.len(), 3);
        assert!(state.skipped[0].ends_with("3 is damaged: bad checksum"), "{:?}", state.skipped);

        assert_eq!(fail(&mut state, 1).unwrap(), Action::Load);
        assert!(state.is_baseline() && state.request().from.is_none());
        assert!(fail(&mut state, 0).is_err(), "nothing left to show");
    }
}
