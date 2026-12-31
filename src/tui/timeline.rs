//! The total size of every snapshot over real time.

use crate::report::{Line, Tone};
use crate::units::size;

/// Columns left of the chart: the longest size and a space.
const MARGIN: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub time: i64,
    pub size: u64,
}

pub struct Timeline<'a> {
    /// At least one, oldest first.
    pub points: &'a [Point],
    pub from: usize,
    pub to: usize,
}

/// Lowest value, highest value and where the axis starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    pub low: u64,
    pub high: u64,
    pub start: u64,
}

impl Axis {
    pub fn new(points: &[Point]) -> Axis {
        let sizes = || points.iter().map(|p| p.size);
        let (low, high) = (sizes().min().unwrap_or(0), sizes().max().unwrap_or(0));
        // Next to zero, sizes this close together would all look the same. The
        // axis only leaves zero if its two labels can show the difference.
        let close = low > high / 2 && size(low) != size(high);
        Axis { low, high, start: if close { low } else { 0 } }
    }

    /// Height in eighths of a row. Anything above zero stays visible.
    fn height(&self, value: u64, rows: usize) -> usize {
        let full = rows * 8;
        if value == 0 {
            return 0;
        }
        let share = (value - self.start) as f64 / (self.high - self.start).max(1) as f64;
        ((share * full as f64).round() as usize).clamp(1, full)
    }
}

impl Timeline<'_> {
    /// `rows` lines for the columns, one for the axis with a mark below each
    /// selected snapshot, and with `labels` one that names the marks.
    pub fn lines(&self, width: usize, rows: usize, labels: bool) -> Vec<Line> {
        let axis = Axis::new(self.points);
        let width = width.saturating_sub(MARGIN).max(1);
        let (left, thick) = self.columns(width);

        // Snapshots taken close together share a column. The newest one shows,
        // but the selected ones always do.
        let mut columns = vec![(0, false); width];
        let selected = [self.from, self.to].into_iter();
        for i in (0..self.points.len()).chain(selected.clone()) {
            let height = axis.height(self.points[i].size, rows);
            let marked = i == self.from || i == self.to;
            columns[left[i]..left[i] + thick].fill((height, marked));
        }

        let low_row = rows - axis.height(axis.low, rows).div_ceil(8).clamp(1, rows);
        let mut out = Vec::new();
        for row in 0..rows {
            let label = match row {
                0 => size(axis.high),
                _ if row == low_row && axis.start == 0 && axis.low > 0 => size(axis.low),
                _ => String::new(),
            };
            let mut line = margin(&label);
            let below = (rows - 1 - row) * 8;
            for &(height, marked) in &columns {
                let eighths = height.saturating_sub(below).min(8);
                let cell = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][eighths];
                line.push(if marked { Tone::Plain } else { Tone::Dim }, false, cell);
            }
            out.push(line);
        }

        let marks = selected.map(|i| left[i] + thick / 2).collect::<Vec<_>>();
        let (from, to) = (marks[0], marks[1]);
        let mut line = margin(&size(axis.start));
        for x in 0..width {
            match x {
                _ if x == from || x == to => line.push(Tone::Plain, true, "▲"),
                _ if from < x && x < to => line.push(Tone::Plain, false, "━"),
                _ => line.push(Tone::Dim, false, "─"),
            }
        }
        out.push(line);
        if labels {
            out.push(self.labels(from, to, width));
        }
        out
    }

    /// The left edge of the column of each snapshot, and how wide columns are.
    fn columns(&self, width: usize) -> (Vec<usize>, usize) {
        let first = self.points[0].time;
        let time = |p: &Point| p.time.saturating_sub(first).max(0) as f64;
        let span = self.points.last().map_or(0.0, time).max(1.0);
        let place = |thick: usize| -> Vec<usize> {
            let last = width.saturating_sub(thick);
            let at = |p| ((time(p) / span * last as f64).round() as usize).min(last);
            self.points.iter().map(at).collect()
        };
        let wide = place(3);
        if width >= 3 && wide.windows(2).all(|w| w[1] - w[0] > 3) {
            (wide, 3)
        } else {
            (place(1), 1)
        }
    }

    fn labels(&self, from: usize, to: usize, width: usize) -> Line {
        let line = Line::new().plain(" ".repeat(MARGIN));
        if self.from == self.to {
            return line;
        }
        if from == to {
            let text = "from, to";
            let at = from.saturating_sub(3).min(width.saturating_sub(text.len()));
            return line.plain(" ".repeat(at)).plain(text);
        }
        // Each word below its mark, moved aside if both do not fit.
        let to = to.saturating_sub(1).min(width.saturating_sub(2)).max(5);
        let from = from.saturating_sub(1).min(to - 5);
        line.plain(" ".repeat(from)).plain("from").plain(" ".repeat(to - from - 4)).plain("to")
    }
}

fn margin(label: &str) -> Line {
    Line::new().with(Tone::Dim, format!("{label:>width$} ", width = MARGIN - 1))
}

#[cfg(test)]
mod tests {
    use unicode_width::UnicodeWidthStr;

    use super::*;
    use crate::tui::testing::plain;

    fn points(values: &[(i64, u64)]) -> Vec<Point> {
        values.iter().map(|&(time, size)| Point { time, size }).collect()
    }

    fn chart(values: &[(i64, u64)], from: usize, to: usize, width: usize) -> Vec<String> {
        let points = points(values);
        plain(&Timeline { points: &points, from, to }.lines(width, 2, true))
    }

    #[test]
    fn places_snapshots_by_time_and_marks_the_pair() {
        let lines = chart(&[(0, 1024), (10, 2048), (100, 4096)], 1, 2, 11 + 21);
        let expected = [
            "   4.0 KiB                     █",
            "   1.0 KiB ▄ █                 █",
            "       0 B ──▲━━━━━━━━━━━━━━━━━▲",
            "            from              to",
        ];
        assert_eq!(lines, expected);
        let lines = chart(&[(0, 1024), (50, 2048), (100, 4096)], 0, 2, 11 + 21);
        assert_eq!(lines[1], "   1.0 KiB ▄▄▄      ███      ███");
        let lines = chart(&[(0, 1024), (1, 2048), (1000, 4096)], 0, 1, 11 + 21);
        assert_eq!(lines[2..], ["       0 B ▲────────────────────", "           from, to"]);
    }

    #[test]
    fn the_axis_says_where_it_starts() {
        let axis = |values: &[(i64, u64)]| Axis::new(&points(values));
        assert_eq!(axis(&[(0, 10), (1, 100)]).start, 0);
        assert_eq!(axis(&[(0, 1000), (1, 1010)]).start, 1000);
        assert_eq!(axis(&[(0, 1000), (1, 1000)]).start, 0, "equal sizes");
        let gib = 1 << 30;
        assert_eq!(axis(&[(0, 100 * gib), (1, 100 * gib + 1)]).start, 0, "equal labels");
        assert_eq!(axis(&[(0, 0)]), Axis { low: 0, high: 0, start: 0 });
    }

    #[test]
    fn no_input_breaks_it() {
        let hard = [
            vec![(0, 0)],
            vec![(5, 7)],
            vec![(5, 7), (5, 7)],
            vec![(i64::MIN, 0), (0, u64::MAX), (i64::MAX, 1)],
            (0..500).map(|i| (i, (i as u64) << 30)).collect(),
        ];
        for values in &hard {
            for width in [40, 41, 80, 140] {
                for from in 0..values.len().min(20) {
                    for to in from..values.len().min(20) {
                        let lines = chart(values, from, to, width);
                        assert_eq!(lines.len(), 4);
                        for line in &lines {
                            assert!(line.width() <= width, "{width}: {line:?}");
                        }
                        let marks = lines[2].matches('▲').count();
                        assert!((1..=2).contains(&marks));
                        if from != to {
                            assert!(lines[3].contains("from") && lines[3].contains("to"));
                        }
                    }
                }
            }
        }
    }
}
