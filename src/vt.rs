//! Turns a `rex capture --format=vt` dump into ratatui lines.
//!
//! The capture is plain text with SGR color codes (`ESC[…m`) and, for
//! programs such as Claude Code, "cursor forward" (`ESC[nC`) in place of
//! spaces. Those two are rendered; every other escape sequence is skipped.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

pub fn parse(input: &str) -> Vec<Line<'static>> {
    let mut out = Out::default();
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    let mut last = None;
                    for n in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&n) {
                            last = Some(n);
                            break;
                        }
                        params.push(n);
                    }
                    match last {
                        Some('m') => {
                            out.flush();
                            out.style = sgr(out.style, &params);
                        }
                        Some('C') => out.spaces(params.parse::<usize>().unwrap_or(1).max(1)),
                        _ => {}
                    }
                }
                // OSC: up to BEL or ST (ESC \).
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' => out.newline(),
            '\t' => out.spaces(8 - out.col % 8),
            c if (c as u32) < 0x20 || c == '\x7f' => {}
            c => {
                out.buf.push(c);
                out.col += c.width().unwrap_or(0);
            }
        }
    }
    out.flush();
    if !out.spans.is_empty() {
        out.lines.push(Line::from(out.spans));
    }
    out.lines
}

#[derive(Default)]
struct Out {
    lines: Vec<Line<'static>>,
    spans: Vec<Span<'static>>,
    buf: String,
    style: Style,
    col: usize,
}

impl Out {
    fn flush(&mut self) {
        if !self.buf.is_empty() {
            self.spans.push(Span::styled(std::mem::take(&mut self.buf), self.style));
        }
    }

    fn spaces(&mut self, n: usize) {
        self.buf.extend(std::iter::repeat_n(' ', n));
        self.col += n;
    }

    fn newline(&mut self) {
        self.flush();
        self.lines.push(Line::from(std::mem::take(&mut self.spans)));
        self.col = 0;
    }
}

fn sgr(mut style: Style, params: &str) -> Style {
    let p: Vec<u16> = if params.is_empty() {
        vec![0]
    } else {
        params.split([';', ':']).map(|n| n.parse().unwrap_or(0)).collect()
    };
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            0 => style = Style::default(),
            1 => style = style.add_modifier(Modifier::BOLD),
            2 => style = style.add_modifier(Modifier::DIM),
            3 => style = style.add_modifier(Modifier::ITALIC),
            4 => style = style.add_modifier(Modifier::UNDERLINED),
            7 => style = style.add_modifier(Modifier::REVERSED),
            9 => style = style.add_modifier(Modifier::CROSSED_OUT),
            22 => style = style.remove_modifier(Modifier::BOLD | Modifier::DIM),
            23 => style = style.remove_modifier(Modifier::ITALIC),
            24 => style = style.remove_modifier(Modifier::UNDERLINED),
            27 => style = style.remove_modifier(Modifier::REVERSED),
            29 => style = style.remove_modifier(Modifier::CROSSED_OUT),
            n @ 30..=37 => style.fg = Some(Color::Indexed((n - 30) as u8)),
            n @ 90..=97 => style.fg = Some(Color::Indexed((n - 90 + 8) as u8)),
            39 => style.fg = None,
            n @ 40..=47 => style.bg = Some(Color::Indexed((n - 40) as u8)),
            n @ 100..=107 => style.bg = Some(Color::Indexed((n - 100 + 8) as u8)),
            49 => style.bg = None,
            n @ (38 | 48) => {
                let (color, used) = extended(&p[i + 1..]);
                if let Some(color) = color {
                    if n == 38 {
                        style.fg = Some(color);
                    } else {
                        style.bg = Some(color);
                    }
                }
                i += used;
            }
            _ => {}
        }
        i += 1;
    }
    style
}

/// `5;n` (256 colors) or `2;r;g;b` (true color), after a 38 or 48.
fn extended(p: &[u16]) -> (Option<Color>, usize) {
    match p {
        [5, n, ..] => (Some(Color::Indexed(*n as u8)), 2),
        [2, r, g, b, ..] => (Some(Color::Rgb(*r as u8, *g as u8, *b as u8)), 4),
        _ => (None, p.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    #[test]
    fn cursor_forward_becomes_spaces() {
        let lines = parse("It\x1b[1Cworks\x1b[2Cfine\r\n");
        assert_eq!(text(&lines), ["It works  fine"]);
    }

    #[test]
    fn colors_and_reset() {
        let lines = parse("\x1b[38;2;1;2;3ma\x1b[0mb\x1b[31mc");
        let spans = &lines[0].spans;
        assert_eq!(spans[0].style.fg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(spans[1].style.fg, None);
        assert_eq!(spans[2].style.fg, Some(Color::Indexed(1)));
    }

    #[test]
    fn skips_osc_and_other_csi() {
        let lines = parse("\x1b]0;title\x07a\x1b[2Kb");
        assert_eq!(text(&lines), ["ab"]);
    }
}
