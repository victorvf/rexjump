//! Rex theme colors. Asks the terminal for its foreground, background, and a few
//! palette colors (OSC 10, 11, and 4), so the switcher matches any theme.
//! The query is the same as rexdiff's.

use std::io::Write;
use std::time::{Duration, Instant};

use ratatui::style::Color;

pub type Rgb = (u8, u8, u8);

const ANSI_QUERIED: [u8; 4] = [1, 2, 3, 4];

#[derive(Clone, Copy, PartialEq, Default)]
pub struct Detected {
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    /// The terminal's own answer to "light or dark?" (`CSI ? 996 n`).
    pub dark: Option<bool>,
    /// The palette's red, green, yellow, and blue, in that order.
    pub ansi: [Option<Rgb>; 4],
}

/// Asks the terminal for its colors. Needs raw mode on, and must not run while
/// crossterm is reading events. The DA1 reply marks the end: every terminal
/// answers it, so we never wait for nothing.
pub fn query(timeout: Duration) -> Option<Detected> {
    // Queries end in BEL, the original xterm form: some Rex builds don't
    // answer OSC 10/11 when they end in ST (`ESC \`). The color-scheme query
    // backs it up when the background still doesn't come back.
    let mut q = String::from("\x1b]10;?\x07\x1b]11;?\x07");
    for i in ANSI_QUERIED {
        q.push_str(&format!("\x1b]4;{i};?\x07"));
    }
    q.push_str("\x1b[?996n\x1b[c");
    let mut out = std::io::stdout();
    out.write_all(q.as_bytes()).ok()?;
    out.flush().ok()?;

    let deadline = Instant::now() + timeout;
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let mut pfd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        let n = unsafe { libc::poll(&mut pfd, 1, left.as_millis().max(1) as i32) };
        if n <= 0 {
            break;
        }
        let mut chunk = [0u8; 1024];
        let r = unsafe { libc::read(0, chunk.as_mut_ptr().cast(), chunk.len()) };
        if r <= 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..r as usize]);
        if has_da1(&buf) {
            break;
        }
    }
    let d = parse(&String::from_utf8_lossy(&buf));
    (d.bg.is_some() || d.fg.is_some() || d.dark.is_some()).then_some(d)
}

fn has_da1(buf: &[u8]) -> bool {
    let s = String::from_utf8_lossy(buf);
    s.match_indices("\x1b[?").any(|(i, _)| {
        s[i + 3..]
            .chars()
            .find(|c| !(c.is_ascii_digit() || *c == ';'))
            .is_some_and(|c| c == 'c')
    })
}

fn parse(s: &str) -> Detected {
    let mut d = Detected::default();
    // Color scheme: `CSI ? 997 ; 1 n` is dark, `; 2 n` light.
    if s.contains("\x1b[?997;1n") {
        d.dark = Some(true);
    } else if s.contains("\x1b[?997;2n") {
        d.dark = Some(false);
    }
    for part in s.split("\x1b]").skip(1) {
        let end = part.find(['\x07', '\x1b']).unwrap_or(part.len());
        let body = &part[..end];
        let Some((head, color)) = body.split_once(";rgb:") else { continue };
        let Some(rgb) = parse_rgb(color) else { continue };
        match head {
            "10" => d.fg = Some(rgb),
            "11" => d.bg = Some(rgb),
            h => {
                if let Some(idx) = h.strip_prefix("4;").and_then(|i| i.parse::<u8>().ok())
                    && let Some(pos) = ANSI_QUERIED.iter().position(|&q| q == idx)
                {
                    d.ansi[pos] = Some(rgb);
                }
            }
        }
    }
    d
}

fn parse_rgb(s: &str) -> Option<Rgb> {
    let mut it = s.split('/').map(|h| {
        let v = u32::from_str_radix(h, 16).ok()?;
        let max = (1u32 << (4 * h.len() as u32)) - 1;
        Some(((v * 255 + max / 2) / max) as u8)
    });
    Some((it.next()??, it.next()??, it.next()??))
}

/// Every color the switcher uses.
pub struct Palette {
    pub muted: Color,
    pub faint: Color,
    pub border: Color,
    /// The selected row, like Rex's own pickers.
    pub accent: Color,
    pub on_accent: Color,
    pub on_accent_muted: Color,
    pub red: Color,
    pub claude: Color,
    pub neovim: Color,
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

fn luma(c: Rgb) -> f32 {
    (0.2126 * c.0 as f32 + 0.7152 * c.1 as f32 + 0.0722 * c.2 as f32) / 255.0
}

fn rgb(c: Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

impl Palette {
    pub fn from(d: Option<Detected>) -> Self {
        let d = d.unwrap_or_default();
        let dark = d.bg.map(|b| luma(b) < 0.5).or(d.dark).unwrap_or(true);
        let (bg, fg) = match dark {
            true => (d.bg.unwrap_or((24, 24, 27)), d.fg.unwrap_or((228, 228, 231))),
            false => (d.bg.unwrap_or((255, 255, 255)), d.fg.unwrap_or((36, 41, 47))),
        };
        let red = d.ansi[0].unwrap_or(if dark { (248, 81, 73) } else { (207, 34, 46) });
        let green = d.ansi[1].unwrap_or(if dark { (63, 185, 80) } else { (26, 127, 55) });
        let accent = d.ansi[3].unwrap_or((59, 91, 230));
        let white = (255, 255, 255);
        Self {
            muted: rgb(mix(fg, bg, 0.45)),
            faint: rgb(mix(fg, bg, 0.62)),
            border: rgb(mix(fg, bg, 0.80)),
            accent: rgb(accent),
            on_accent: rgb(white),
            on_accent_muted: rgb(mix(white, accent, 0.30)),
            red: rgb(red),
            claude: Color::Rgb(217, 119, 87),
            neovim: rgb(green),
        }
    }
}
