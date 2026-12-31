//! Turns the state into lines of text and puts them on the terminal.

use ratatui::Frame;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text;
use unicode_width::UnicodeWidthStr;

use super::browse::{Facts, Folders};
use super::loader::Pair;
use super::state::{Layout, MIN_HEIGHT, MIN_WIDTH, Mode, State};
use super::timeline::{Axis, Timeline};
use crate::report::{BAR_FROM, Line, Tone, bar, clip};
use crate::since::local_time;
use crate::units::{count, signed_size, size};

/// No line is wider than [`MIN_WIDTH`].
pub const HELP: [&str; 20] = [
    "Tab            answer or browse",
    "u  i           older snapshot: back, on",
    "o  p           newer snapshot: back, on",
    "Up Down  k j   scroll or move",
    "PageUp PageDown  Home End",
    "?              open or close this help",
    "q  Esc  Ctrl+C   quit",
    "",
    "While browsing:",
    "Enter Right l     open the folder",
    "Backspace Left h  go up",
    "",
    "Each column is the total size of one",
    "snapshot, placed by its time. Snapshots",
    "taken close together share a column.",
    "",
    "The answer names the places that explain",
    "the change. Browsing shows every folder,",
    "largest change first. Sizes are what the",
    "files occupy on the disk.",
];

pub fn draw(frame: &mut Frame, state: &State, color: bool) {
    let area = frame.area();
    for (y, line) in (area.top()..area.bottom()).zip(lines(state)) {
        let spans = line.0.into_iter().map(|span| {
            text::Span::styled(
                span.text,
                if color { style(span.tone, span.strong) } else { Style::new() },
            )
        });
        frame.buffer_mut().set_line(area.left(), y, &spans.collect(), area.width);
    }
}

fn style(tone: Tone, strong: bool) -> Style {
    let style = match tone {
        Tone::Plain => Style::new(),
        Tone::Dim => Style::new().add_modifier(Modifier::DIM),
        Tone::More => Style::new().fg(Color::Red),
        Tone::Less => Style::new().fg(Color::Green),
        Tone::Warn => Style::new().fg(Color::Yellow),
    };
    if strong { style.add_modifier(Modifier::BOLD) } else { style }
}

/// The whole screen, at most `state.height` lines.
pub fn lines(state: &State) -> Vec<Line> {
    if state.is_too_small() {
        let text = format!(
            "Needs {MIN_WIDTH}x{MIN_HEIGHT}, this is {}x{}. q quits.",
            state.width, state.height
        );
        return vec![Line::new().plain(clip(&text, state.width))];
    }
    let layout = state.layout();
    let mut out = vec![title(state)];
    if let Some(at) = state.help {
        out.extend(HELP.iter().skip(at).take(state.help_rows()).map(|t| Line::new().plain(t)));
        out.resize(state.height - 1, Line::new());
        out.push(Line::new().with(Tone::Dim, "Up Down scroll  Esc back  q quit"));
        return out;
    }

    if layout.caption {
        out.push(caption(state));
    }
    let timeline = Timeline { points: &state.points, from: state.from, to: state.to };
    out.extend(timeline.lines(state.width, layout.chart, layout.labels));
    if layout.airy {
        out.push(Line::new());
    }

    let mut body = match (&state.pair, state.mode) {
        (None, _) => vec![times(state), Line::new().with(Tone::Dim, "  comparing...")],
        (Some(_), Mode::Answer) => {
            let visible = state.answer.iter().skip(state.scroll).take(state.answer_rows());
            std::iter::once(times(state)).chain(visible.cloned()).collect()
        }
        (Some(pair), Mode::Browse) => browse(state, pair, layout),
    };
    body.resize(layout.body, Line::new());
    out.extend(body);

    if let Some(last) = state.skipped.last() {
        let n = state.skipped.len();
        let text = match n {
            1 => format!("Skipped snapshot {last}"),
            _ => format!("Skipped {} snapshots, the last one {last}", count(n as u64)),
        };
        out.push(Line::new().with(Tone::Warn, clip(&text, state.width)));
    }
    out.push(keys(state));
    out
}

fn title(state: &State) -> Line {
    let n = count(state.snapshots.len() as u64);
    let note = match state.is_baseline() {
        true => "first snapshot".to_owned(),
        false => format!("snapshots {} and {} of {n}", state.from + 1, state.to + 1),
    };
    let root = clip(&state.root, state.width.saturating_sub(note.width() + 2));
    let gap = state.width.saturating_sub(root.width() + note.width());
    Line::new().strong(Tone::Plain, root).plain(" ".repeat(gap)).with(Tone::Dim, note)
}

fn caption(state: &State) -> Line {
    let axis = Axis::new(&state.points);
    let time = |i: usize| local_time(state.points[i].time);
    let last = state.points.len() - 1;
    let what = match last {
        0 => format!("Total size on {}.", time(0)),
        _ => format!("Total size from {} to {}.", time(0), time(last)),
    };
    let text = if axis.start == 0 {
        what
    } else {
        let note = format!("Axis starts at {}, not at zero.", size(axis.start));
        let both = format!("{what} {note}");
        if both.width() <= state.width { both } else { note }
    };
    Line::new().with(Tone::Dim, clip(&text, state.width))
}

/// When the selected snapshots were taken.
fn times(state: &State) -> Line {
    let time = |i: usize| local_time(state.points[i].time);
    let text = match state.is_baseline() {
        true => format!("  {}", time(state.to)),
        false => format!("  {} -> {}", time(state.from), time(state.to)),
    };
    Line::new().plain(text)
}

fn browse(state: &State, pair: &Pair, layout: Layout) -> Vec<Line> {
    let at = &state.browse;
    let baseline = state.is_baseline();
    let folder = pair.folders.path(at.folder);
    let path = if folder.is_root() { "top folder".to_owned() } else { folder.to_string() };
    let delta = pair.folders.delta(at.folder);
    let total = if baseline { size(delta.unsigned_abs()) } else { signed_size(delta) };
    let tone = if baseline { Tone::Plain } else { Tone::of_change(delta) };
    let position = match at.rows.len() {
        0 => "empty".to_owned(),
        n => format!("{} of {}", count(at.cursor as u64 + 1), count(n as u64)),
    };
    let room = state.width.saturating_sub(2 + total.width() + 2 + position.width() + 2);
    let path = clip(&path, room);
    let gap = room - path.width() + 2;
    let head = Line::new()
        .plain("  ")
        .strong(tone, total)
        .plain("  ")
        .plain(path)
        .plain(" ".repeat(gap))
        .with(Tone::Dim, position);

    let table = Table { width: state.width, baseline };
    let mut out = Vec::new();
    if layout.airy {
        out.extend([times(state), head]);
        out.push(if pair.comparison.report.uncertain.is_empty() {
            Line::new()
        } else {
            let text = "  Includes folders that only one scan could read, see the answer.";
            Line::new().with(Tone::Warn, clip(text, state.width))
        });
        out.push(table.titles());
    } else {
        out.push(head);
    }
    let largest =
        at.rows.first().map_or(0, |&row| pair.folders.delta_of(at.folder, row).unsigned_abs());
    out.extend(
        visible(state, &pair.folders).map(|(i, facts)| table.row(&facts, largest, i == at.cursor)),
    );
    out
}

/// Only the rows on the screen are looked at, however many the folder has.
fn visible(state: &State, folders: &Folders) -> impl Iterator<Item = (usize, Facts)> {
    let at = &state.browse;
    let rows = at.rows.iter().enumerate().skip(at.scroll).take(state.browse_rows());
    rows.map(|(i, &row)| (i, folders.facts(at.folder, row)))
}

struct Table {
    width: usize,
    /// Show only sizes, there is nothing to compare with.
    baseline: bool,
}

impl Table {
    fn has_bar(&self) -> bool {
        self.width >= BAR_FROM
    }

    /// Narrow terminals show `new` and `gone` instead of the size.
    fn has_state(&self) -> bool {
        self.width >= 60
    }

    fn titles(&self) -> Line {
        let mut text = format!("  {:>11}  ", if self.baseline { "SIZE" } else { "CHANGE" });
        if self.has_bar() {
            text += &format!("{}  ", bar(0, 0));
        }
        if !self.baseline {
            text += &format!("{:>10}  ", "SIZE NOW");
            if self.has_state() {
                text += "      ";
            }
        }
        Line::new().with(Tone::Dim, text + "NAME")
    }

    fn row(&self, facts: &Facts, largest: u64, marked: bool) -> Line {
        let amount = facts.delta.unsigned_abs();
        let tone = match facts.delta {
            0 => Tone::Dim,
            _ if self.baseline || !facts.real => Tone::Plain,
            delta => Tone::of_change(delta),
        };
        let text = if self.baseline { size(amount) } else { signed_size(facts.delta) };
        let mut line = Line::new().strong(Tone::Plain, if marked { "> " } else { "  " });
        line.push(tone, marked, &format!("{text:>11}  "));
        let mut used = 2 + 11 + 2;
        if self.has_bar() {
            let bar = bar(amount, largest);
            used += bar.width() + 2;
            line = line.with(tone, bar).plain("  ");
        }
        if !self.baseline {
            let state = match (facts.before, facts.after) {
                (None, _) => "new",
                (_, None) => "gone",
                _ => "",
            };
            let now = size(facts.after.unwrap_or_default().alloc);
            let text = if self.has_state() {
                format!("{now:>10}  {state:<4}  ")
            } else {
                format!("{:>10}  ", if state.is_empty() { &now } else { state })
            };
            used += text.width();
            line = line.with(Tone::Dim, text);
        }

        let room = self.width.saturating_sub(used);
        let name = clip(&facts.name, room);
        let left = room - name.width();
        line.push(if facts.delta == 0 && !marked { Tone::Dim } else { Tone::Plain }, marked, &name);
        match &facts.note {
            Some(note) if left >= 12 => line.plain("  ").with(Tone::Dim, clip(note, left - 2)),
            _ => line,
        }
    }
}

/// The keys that matter now. The least important ones go first if the terminal
/// is too narrow, `?` shows them all.
fn keys(state: &State) -> Line {
    let missing = match &state.pair {
        Some(pair) if !pair.comparison.skipped.is_empty() => {
            let n = pair.comparison.skipped.len();
            let folders = match (state.width, n) {
                (..60, _) => "",
                (_, 1) => " folder",
                _ => " folders",
            };
            format!("{}{folders} not read", count(n as u64))
        }
        _ => String::new(),
    };

    let mut hints: Vec<(u8, String)> = Vec::new();
    let mut hint = |rank: u8, text: &str| hints.push((rank, text.to_owned()));
    match state.mode {
        Mode::Answer => {
            hint(2, "Tab browse");
            let shown = state.scroll + state.answer_rows();
            let more = state.answer.len().saturating_sub(shown);
            if more > 0 {
                hint(5, &format!("Down {} more", count(more as u64)));
            } else if state.scroll > 0 {
                hint(5, "Up scroll");
            }
        }
        Mode::Browse => {
            hint(2, "Tab answer");
            hint(5, "Enter open");
            hint(6, "Backspace up");
        }
    }
    if !state.is_baseline() {
        hint(3, "u/i from");
        hint(4, "o/p to");
    }
    hint(1, "? help");
    hint(0, "q quit");

    let width = |hints: &[(u8, String)]| hints.iter().map(|(_, t)| t.width() + 2).sum::<usize>();
    while width(&hints) + missing.width() > state.width {
        let Some(worst) = (0..hints.len()).max_by_key(|&i| hints[i].0) else { break };
        hints.remove(worst);
    }
    let text = hints.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>().join("  ");
    let gap = state.width.saturating_sub(text.width() + missing.width());
    let line = Line::new().with(Tone::Dim, text);
    if missing.is_empty() { line } else { line.plain(" ".repeat(gap)).with(Tone::Warn, missing) }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::{Buffer, Cell};

    use super::*;
    use crate::model::{Flags, Snapshot};
    use crate::tui::testing::{Bench, DAY, plain, snapshot};

    const MIB: u64 = 1 << 20;
    const SIZES: [(usize, usize); 3] = [(40, 10), (80, 24), (140, 40)];

    fn render(state: &mut State, (width, height): (usize, usize), color: bool) -> Buffer {
        state.resize(width, height);
        let backend = TestBackend::new(width as u16, height as u16);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw(frame, state, color)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn text(buffer: &Buffer) -> String {
        let rows = buffer.content.chunks(buffer.area.width.into());
        rows.map(|row| row.iter().map(Cell::symbol).collect::<String>() + "\n").collect()
    }

    fn press(state: &mut State, code: KeyCode) {
        state.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn sample() -> Bench {
        let day = |n: i64, folders: &[(&str, u64)]| snapshot(n * DAY, folders);
        let mut last = day(
            9,
            &[("projects/shop/node_modules", 900 * MIB), ("logs", 40 * MIB), ("same", 300 * MIB)],
        );
        let mut nodes = last.tree.nodes().to_vec();
        for node in &mut nodes {
            if node.name == "logs".into() {
                node.flags = Flags::INCOMPLETE;
            }
        }
        last.tree = crate::model::Tree::from_nodes(nodes).unwrap();
        let first = day(1, &[("old", 90 * MIB), ("logs", 9 * MIB), ("same", 300 * MIB)]);
        let mut bench = Bench::new("/home/demo", vec![day(0, &[("same", MIB)]), first, last]);
        bench.load();
        bench
    }

    /// The states that a screen can be in, by name.
    fn states() -> Vec<(&'static str, State)> {
        let long = "Überraschung/漢字のとても長いフォルダー名/папка с длинным именем/\
                    e\u{301}e\u{301}/👩‍👩‍👧/\u{1b}[31mevil";
        let one = |snapshots: Vec<Snapshot>, root: &str| {
            let mut bench = Bench::new(root, snapshots);
            bench.load();
            bench.state
        };
        let mut skipped = sample().state;
        skipped.skipped = vec!["000000001 is damaged: bad checksum".into(); 2];
        let mut help = sample().state;
        press(&mut help, KeyCode::Char('?'));
        let many = (0..60).map(|i| (format!("folder-{i}"), (60 - i) * MIB)).collect::<Vec<_>>();
        let many: Vec<(&str, u64)> = many.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        vec![
            ("sample", sample().state),
            ("long", one(vec![snapshot(0, &[]), snapshot(DAY, &[(long, 7 * MIB)])], long)),
            ("equal", one(vec![snapshot(0, &[("a", MIB)]), snapshot(DAY, &[("a", MIB)])], "/x")),
            ("single", one(vec![snapshot(0, &[("a", 5 * MIB), ("b", MIB)])], "/x")),
            ("empty", one(vec![snapshot(0, &[]), snapshot(0, &[])], "/x")),
            ("many", one(vec![snapshot(0, &[]), snapshot(DAY, &many)], "/x")),
            ("skipped", skipped),
            ("help", help),
        ]
    }

    #[test]
    fn every_line_fits_and_nothing_needs_colour() {
        for (name, mut state) in states() {
            for mode in 0..2 {
                for size in SIZES.into_iter().chain([(41, 13), (59, 14), (72, 20), (100, 30)]) {
                    let colored = render(&mut state, size, true);
                    let bare = render(&mut state, size, false);
                    assert_eq!(text(&colored), text(&bare), "{name}");
                    let unstyled = |c: &Cell| c.style() == Cell::EMPTY.style();
                    assert!(bare.content.iter().all(unstyled), "{name}");
                    assert!(!text(&bare).contains('\x1b'), "{name}");

                    let lines = plain(&lines(&state));
                    assert_eq!(lines.len(), size.1, "{name} {mode} {size:?}");
                    for line in &lines {
                        assert!(line.width() <= size.0, "{name} {size:?}: {line:?}");
                    }
                    assert!(lines[size.1 - 1].contains("q quit"), "{name}: {lines:?}");
                }
                press(&mut state, KeyCode::Tab);
            }
        }
    }

    #[test]
    fn only_theme_colours() {
        for (_, mut state) in states() {
            for cell in &render(&mut state, (100, 30), true).content {
                let theme = [Color::Reset, Color::Red, Color::Green, Color::Yellow];
                assert!(theme.contains(&cell.fg) && cell.bg == Color::Reset);
            }
        }
    }

    #[test]
    fn shows_timeline_answer_and_keys() {
        let mut state = sample().state;
        let screen = text(&render(&mut state, (80, 24), false));
        for part in [
            "snapshots 2 and 3 of 3",
            "Total size from",
            "▲",
            "from",
            "1.0 MiB",
            "+841.0 MiB   399.0 MiB -> 1.2 GiB",
            "new  projects",
            "gone  old",
            "u/i from  o/p to  ? help  q quit",
            "1 folder not read",
        ] {
            assert!(screen.contains(part), "{part:?} is missing in\n{screen}");
        }
    }

    #[test]
    fn the_answer_has_the_rows_of_the_report() {
        let mut state = sample().state;
        state.resize(100, 40);
        let style =
            crate::report::Style { color: false, width: 100, list_skipped: true, hints: false };
        let report = crate::report::text(&state.pair.as_ref().unwrap().comparison, 0, &style);
        let shown = plain(&lines(&state));
        for line in report.lines().skip(2) {
            assert!(shown.iter().any(|l| l == line.trim_end()), "{line:?} is missing");
        }
    }

    #[test]
    fn browsing_shows_change_size_and_state() {
        let mut state = sample().state;
        press(&mut state, KeyCode::Tab);
        let screen = text(&render(&mut state, (80, 24), false));
        let line = |name: &str| {
            let name = format!("  {name}{}", std::path::MAIN_SEPARATOR);
            screen.lines().find(|l| l.contains(&name)).unwrap().to_owned()
        };
        assert!(line("projects").starts_with("> ") && line("projects").contains(" new "));
        assert!(line("old").contains("-90.0 MiB") && line("old").contains(" gone "));
        assert!(line("logs").contains("read only in part"));
        assert!(line("same").contains("0 B") && line("same").contains("300.0 MiB"));
        let screen = text(&render(&mut state, (40, 10), false));
        assert!(screen.contains("+900.0 MiB         new  projects"), "{screen}");
    }

    #[test]
    fn says_when_the_axis_does_not_start_at_zero() {
        let snapshots = vec![snapshot(0, &[("a", 100 * MIB)]), snapshot(DAY, &[("a", 109 * MIB)])];
        let mut bench = Bench::new("/x", snapshots);
        bench.load();
        for size in SIZES {
            let screen = text(&render(&mut bench.state, size, false));
            assert!(screen.contains("Axis starts at 100.0 MiB, not at zero."), "{screen}");
            assert!(screen.contains(" 109.0 MiB "), "{screen}");
        }
    }

    #[test]
    fn one_snapshot_shows_where_the_space_is() {
        let mut bench = Bench::new("/x", vec![snapshot(0, &[("a/b", 5 * MIB), ("c", MIB)])]);
        bench.load();
        let screen = text(&render(&mut bench.state, (80, 24), false));
        assert!(screen.contains("first snapshot") && screen.contains("6.0 MiB   in 6 files"));
        assert!(!screen.contains('+') && !screen.contains("o/p"), "{screen}");
        press(&mut bench.state, KeyCode::Tab);
        let screen = text(&render(&mut bench.state, (80, 24), false));
        assert!(screen.contains("SIZE") && !screen.contains("CHANGE"), "{screen}");
        assert!(!screen.contains('+') && !screen.contains("new"), "{screen}");
    }

    #[test]
    fn waits_without_old_numbers() {
        let mut state = sample().state;
        press(&mut state, KeyCode::Char('u'));
        let screen = text(&render(&mut state, (80, 24), false));
        assert!(screen.contains("comparing...") && screen.contains("snapshots 1 and 3"));
        assert!(!screen.contains("841.0 MiB"), "{screen}");
    }

    #[test]
    fn small_terminals_get_a_message() {
        for (_, mut state) in states() {
            for size in [(39, 30), (80, 9), (5, 2), (1, 1)] {
                let screen = text(&render(&mut state, size, true));
                assert!(size.0 < 30 || screen.contains("Needs 40x10"), "{screen}");
            }
        }
    }

    #[test]
    fn damaged_snapshots_are_mentioned() {
        let (_, mut state) = states().into_iter().find(|(name, _)| *name == "skipped").unwrap();
        for size in SIZES {
            let screen = text(&render(&mut state, size, false));
            assert!(screen.contains("Skipped"), "{screen}");
        }
        let screen = text(&render(&mut state, (100, 30), false));
        assert!(screen.contains("Skipped 2 snapshots, the last one 000000001 is damaged"));
    }

    #[test]
    fn help_fits_the_smallest_screen() {
        assert!(HELP.iter().all(|line| line.width() <= MIN_WIDTH));
    }
}
