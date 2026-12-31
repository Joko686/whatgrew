//! Text with a meaning attached, so that the report and the interactive view
//! print the same words and each colours them in its own way.

/// Why a piece of text stands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Plain,
    Dim,
    /// Growth.
    More,
    /// Shrinkage.
    Less,
    Warn,
}

impl Tone {
    pub fn of_change(delta: i64) -> Tone {
        match delta {
            0 => Tone::Plain,
            1.. => Tone::More,
            _ => Tone::Less,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub tone: Tone,
    pub strong: bool,
}

/// One line on the terminal, without the line break.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Line(pub Vec<Span>);

impl Line {
    pub fn new() -> Self {
        Line::default()
    }

    pub fn with(mut self, tone: Tone, text: impl AsRef<str>) -> Self {
        self.push(tone, false, text.as_ref());
        self
    }

    pub fn plain(self, text: impl AsRef<str>) -> Self {
        self.with(Tone::Plain, text)
    }

    pub fn strong(mut self, tone: Tone, text: impl AsRef<str>) -> Self {
        self.push(tone, true, text.as_ref());
        self
    }

    /// Text that looks like the end of the line becomes part of it.
    pub fn push(&mut self, tone: Tone, strong: bool, text: &str) {
        match self.0.last_mut() {
            _ if text.is_empty() => {}
            Some(last) if last.tone == tone && last.strong == strong => last.text.push_str(text),
            _ => self.0.push(Span { text: text.to_owned(), tone, strong }),
        }
    }
}

/// The lines as text for the terminal, each with a line break.
pub fn to_text(lines: &[Line], color: bool) -> String {
    let mut out = String::new();
    for line in lines {
        for span in &line.0 {
            // Only the 16 theme colours, so the user's own palette applies.
            let tone = match span.tone {
                Tone::Plain => "",
                Tone::Dim => "2",
                Tone::More => "31",
                Tone::Less => "32",
                Tone::Warn => "33",
            };
            let code = match (span.strong, tone) {
                (false, tone) => tone.to_owned(),
                (true, "") => "1".to_owned(),
                (true, tone) => format!("1;{tone}"),
            };
            if color && !code.is_empty() {
                out.push_str(&format!("\x1b[{code}m{}\x1b[0m", span.text));
            } else {
                out.push_str(&span.text);
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_only_if_asked() {
        let line = Line::new().strong(Tone::More, "+1").plain(" a").plain("b").with(Tone::Dim, "");
        assert_eq!(line.0.len(), 2);
        assert_eq!(to_text(std::slice::from_ref(&line), false), "+1 ab\n");
        assert_eq!(to_text(&[line, Line::new()], true), "\x1b[1;31m+1\x1b[0m ab\n\n");
    }
}
