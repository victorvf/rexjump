//! The switcher: a filter field and the list of sessions and their panes on
//! the left, the highlighted pane's screen on the right, live.

use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
    MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::rex::{self, Kind, Pane, Session};
use crate::theme::{self, Palette};
use crate::{fuzzy, vt};

/// How often the list (titles, statuses) and the preview are read again.
const RELOAD_EVERY: Duration = Duration::from_secs(5);
const PREVIEW_EVERY: Duration = Duration::from_millis(1000);
const HINTS: &str = " ↵ open   ↑↓ pane   ←→ session   esc close ";
const GHOST: &str = "Search sessions, tabs, and panes…";

pub struct Options {
    /// The pane that was focused when the switcher opened: starts selected, marked ✓.
    pub origin: String,
    /// The Rex app to switch, from the action that opened the switcher.
    pub client: Option<String>,
    /// The switcher's own pane, left out of the list.
    pub own_block: String,
}

/// A pane to capture, and the preview's size in cells.
struct Capture {
    session: String,
    block: String,
    size: (u16, u16),
}

enum Msg {
    Loaded(Vec<Session>),
    Preview { block: String, lines: Vec<Line<'static>> },
}

enum Row {
    Header(usize),
    Pane { session: usize, pane: usize, hits: Vec<usize> },
}

struct App {
    opts: Options,
    pal: Palette,
    sessions: Vec<Session>,
    loaded: bool,
    query: String,
    rows: Vec<Row>,
    /// Index in `rows`, always of a pane row.
    cursor: Option<usize>,
    offset: Cell<usize>,
    list_area: Cell<Rect>,
    preview: Vec<Line<'static>>,
    preview_block: String,
    /// The preview's inner size, columns and rows, from the last draw.
    preview_size: Cell<(u16, u16)>,
    previews: Sender<Capture>,
    error: Option<String>,
    quit: bool,
}

pub fn run(opts: Options) -> std::io::Result<()> {
    let (msg_tx, msg_rx) = mpsc::channel();
    {
        let tx = msg_tx.clone();
        let skip = opts.own_block.clone();
        std::thread::spawn(move || {
            while tx.send(Msg::Loaded(rex::load(&skip))).is_ok() {
                std::thread::sleep(RELOAD_EVERY);
            }
        });
    }
    let (preview_tx, preview_rx) = mpsc::channel();
    std::thread::spawn(move || preview_worker(preview_rx, msg_tx));

    let mut terminal = ratatui::init();
    let detected = theme::query(Duration::from_millis(300));
    let mut out = std::io::stdout();
    // The pane's title in Rex, instead of the program's name.
    execute!(out, ratatui::crossterm::terminal::SetTitle("Jump"), EnableMouseCapture)?;

    let mut app = App {
        opts,
        pal: Palette::from(detected),
        sessions: Vec::new(),
        loaded: false,
        query: String::new(),
        rows: Vec::new(),
        cursor: None,
        offset: Cell::new(0),
        list_area: Cell::new(Rect::default()),
        preview: Vec::new(),
        preview_block: String::new(),
        preview_size: Cell::new((0, 0)),
        previews: preview_tx,
        error: None,
        quit: false,
    };
    let result = app.event_loop(&mut terminal, &msg_rx);
    let _ = execute!(out, DisableMouseCapture);
    ratatui::restore();
    result
}

/// Captures panes one at a time; when requests pile up, only the latest counts.
fn preview_worker(requests: Receiver<Capture>, msgs: Sender<Msg>) {
    // The pane and preview size last checked, so the size is asked for again
    // only when one of them changes.
    let mut checked = (String::new(), (0, 0));
    while let Ok(mut request) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            request = newer;
        }
        let Capture { session, block, size } = request;
        if size.0 > 0 && size.1 > 0 && (checked.0 != block || checked.1 != size) {
            checked = (block.clone(), size);
            if rex::size_unshown(&session, &block, size.0, size.1) {
                // Time for the program to draw again at the new size.
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let lines = vt::parse(&rex::capture(&session, &block));
        if msgs.send(Msg::Preview { block, lines }).is_err() {
            break;
        }
    }
}

impl App {
    fn event_loop(&mut self, terminal: &mut ratatui::DefaultTerminal, msgs: &Receiver<Msg>) -> std::io::Result<()> {
        let mut dirty = true;
        let mut last_preview = Instant::now();
        while !self.quit {
            if dirty {
                terminal.draw(|f| self.draw(f))?;
                dirty = false;
            }
            if event::poll(Duration::from_millis(40))? {
                loop {
                    match event::read()? {
                        Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k),
                        Event::Mouse(m) => self.on_mouse(m),
                        _ => {}
                    }
                    if self.quit || !event::poll(Duration::ZERO)? {
                        break;
                    }
                }
                dirty = true;
            }
            for msg in msgs.try_iter() {
                self.on_msg(msg);
                dirty = true;
            }
            if last_preview.elapsed() >= PREVIEW_EVERY {
                self.request_preview();
                last_preview = Instant::now();
            }
        }
        Ok(())
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Loaded(sessions) => {
                let keep = match self.selected() {
                    Some((_, pane)) => pane.block_id.clone(),
                    None => self.opts.origin.clone(),
                };
                self.sessions = sessions;
                self.loaded = true;
                self.rebuild();
                if !self.select_block(&keep) {
                    self.cursor = self.first_pane();
                }
                self.request_preview();
            }
            Msg::Preview { block, lines } => {
                if block == self.preview_block {
                    self.preview = lines;
                }
            }
        }
    }

    fn on_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.quit = true,
            KeyCode::Char('c') if ctrl => self.quit = true,
            KeyCode::Enter => self.open(),
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::Char('p' | 'k') if ctrl => self.move_by(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_by(1),
            KeyCode::PageUp => self.move_by(-(self.list_height() as isize)),
            KeyCode::PageDown => self.move_by(self.list_height() as isize),
            KeyCode::Left => self.jump(false),
            KeyCode::Right => self.jump(true),
            KeyCode::Backspace => self.edit(|q| {
                q.pop();
            }),
            KeyCode::Char('u') if ctrl => self.edit(String::clear),
            KeyCode::Char('w') if ctrl => self.edit(|q| {
                let kept = q.trim_end().rfind(' ').map_or(0, |i| i + 1);
                q.truncate(kept);
            }),
            KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => self.edit(|q| q.push(c)),
            _ => {}
        }
    }

    fn on_mouse(&mut self, m: MouseEvent) {
        let area = self.list_area.get();
        if !area.contains(Position::new(m.column, m.row)) {
            return;
        }
        match m.kind {
            MouseEventKind::ScrollUp => self.move_by(-1),
            MouseEventKind::ScrollDown => self.move_by(1),
            MouseEventKind::Down(MouseButton::Left) => {
                let row = self.offset.get() + (m.row - area.y) as usize;
                if matches!(self.rows.get(row), Some(Row::Pane { .. })) {
                    if self.cursor == Some(row) {
                        self.open();
                    } else {
                        self.set_cursor(row);
                    }
                }
            }
            _ => {}
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut String)) {
        f(&mut self.query);
        self.rebuild();
        self.cursor = self.first_pane();
        self.error = None;
        self.request_preview();
    }

    /// The rows for the current filter: each session with a matching pane,
    /// then those panes. A pane matches on its title or its session's name.
    fn rebuild(&mut self) {
        self.rows.clear();
        for (si, session) in self.sessions.iter().enumerate() {
            let mut group = Vec::new();
            for (pi, pane) in session.panes.iter().enumerate() {
                let text = format!("{}  {}", pane.title, session.label);
                if let Some(hits) = fuzzy::matches(&self.query, &text) {
                    let in_title = pane.title.chars().count();
                    let hits = hits.into_iter().filter(|&h| h < in_title).collect();
                    group.push(Row::Pane { session: si, pane: pi, hits });
                }
            }
            if !group.is_empty() {
                self.rows.push(Row::Header(si));
                self.rows.extend(group);
            }
        }
    }

    fn selected(&self) -> Option<(&Session, &Pane)> {
        match self.rows.get(self.cursor?)? {
            Row::Pane { session, pane, .. } => {
                let s = &self.sessions[*session];
                Some((s, &s.panes[*pane]))
            }
            Row::Header(_) => None,
        }
    }

    fn first_pane(&self) -> Option<usize> {
        self.rows.iter().position(|r| matches!(r, Row::Pane { .. }))
    }

    fn select_block(&mut self, block: &str) -> bool {
        let found = self.rows.iter().position(|r| match r {
            Row::Pane { session, pane, .. } => self.sessions[*session].panes[*pane].block_id == block,
            Row::Header(_) => false,
        });
        if let Some(row) = found {
            self.cursor = Some(row);
        }
        found.is_some()
    }

    fn set_cursor(&mut self, row: usize) {
        if self.cursor != Some(row) {
            self.cursor = Some(row);
            self.error = None;
            self.request_preview();
        }
    }

    /// Moves over panes, skipping the session rows. Stops at the ends.
    fn move_by(&mut self, delta: isize) {
        let panes: Vec<usize> =
            (0..self.rows.len()).filter(|&i| matches!(self.rows[i], Row::Pane { .. })).collect();
        let Some(cur) = self.cursor.and_then(|c| panes.iter().position(|&p| p == c)) else { return };
        let to = (cur as isize + delta).clamp(0, panes.len() as isize - 1) as usize;
        self.set_cursor(panes[to]);
    }

    /// To the first pane of the next or previous session, wrapping around.
    fn jump(&mut self, forward: bool) {
        let heads: Vec<usize> =
            (0..self.rows.len()).filter(|&i| matches!(self.rows[i], Row::Header(_))).collect();
        let Some(cur) = self.cursor else { return };
        if heads.is_empty() {
            return;
        }
        let group = heads.iter().rposition(|&h| h < cur).unwrap_or(0);
        let n = heads.len();
        let to = if forward { (group + 1) % n } else { (group + n - 1) % n };
        self.set_cursor(heads[to] + 1);
    }

    fn request_preview(&mut self) {
        let Some((session, pane)) = self.selected() else { return };
        let request =
            Capture { session: session.id.clone(), block: pane.block_id.clone(), size: self.preview_size.get() };
        if self.preview_block != request.block {
            self.preview_block = request.block.clone();
            self.preview.clear();
        }
        let _ = self.previews.send(request);
    }

    fn open(&mut self) {
        let Some((session, pane)) = self.selected() else { return };
        let (s, w, b) = (session.id.clone(), pane.window_id.clone(), pane.block_id.clone());
        match rex::select(self.opts.client.as_deref(), &s, &w, &b) {
            Ok(()) => self.quit = true,
            Err(e) => self.error = Some(e),
        }
    }

    fn list_height(&self) -> u16 {
        self.list_area.get().height.max(1)
    }

    fn draw(&self, f: &mut Frame) {
        let area = f.area().inner(Margin { horizontal: 2, vertical: 1 });
        let (left, right) = if area.width >= 100 {
            let [l, _, r] =
                Layout::horizontal([Constraint::Percentage(42), Constraint::Length(1), Constraint::Min(0)])
                    .areas(area);
            (l, r)
        } else {
            let [l, r] = Layout::vertical([Constraint::Percentage(45), Constraint::Min(0)]).areas(area);
            (l, r)
        };
        let [input, list] = Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(left);
        self.draw_input(f, input);
        self.draw_list(f, list);
        self.draw_preview(f, right);
    }

    fn card(&self) -> Block<'static> {
        Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(self.pal.border))
    }

    fn draw_input(&self, f: &mut Frame, area: Rect) {
        let block = self.card().padding(Padding::horizontal(1));
        let inner = block.inner(area);
        f.render_widget(block, area);

        let shown = self.rows.iter().filter(|r| matches!(r, Row::Pane { .. })).count();
        let total: usize = self.sessions.iter().map(|s| s.panes.len()).sum();
        let faint = Style::new().fg(self.pal.faint);
        let text = if self.query.is_empty() {
            Span::styled(GHOST, faint)
        } else {
            Span::raw(self.query.clone())
        };
        f.render_widget(Paragraph::new(Line::from(vec![Span::styled("⌕ ", Style::new().fg(self.pal.muted)), text])), inner);
        if self.loaded {
            f.render_widget(Paragraph::new(Line::styled(format!("{shown}/{total}"), faint).right_aligned()), inner);
        }
        f.set_cursor_position((inner.x + 2 + self.query.width() as u16, inner.y));
    }

    fn draw_list(&self, f: &mut Frame, area: Rect) {
        let footer = match &self.error {
            Some(e) => Line::styled(format!(" {e} "), Style::new().fg(self.pal.red)),
            None => Line::styled(HINTS, Style::new().fg(self.pal.faint)),
        };
        let block = self.card().title_bottom(footer);
        let inner = block.inner(area);
        f.render_widget(block, area);
        self.list_area.set(inner);

        let faint = Style::new().fg(self.pal.faint);
        if !self.loaded {
            f.render_widget(Paragraph::new(Line::styled(" Loading…", faint)), inner);
            return;
        }
        if self.rows.is_empty() {
            f.render_widget(Paragraph::new(Line::styled(" No matches", faint)), inner);
            return;
        }

        // Keep the cursor in view, with its session's row when it's the first pane.
        let height = inner.height as usize;
        let mut offset = self.offset.get().min(self.rows.len().saturating_sub(height));
        if let Some(c) = self.cursor {
            let top = if c > 0 && matches!(self.rows[c - 1], Row::Header(_)) { c - 1 } else { c };
            if top < offset {
                offset = top;
            }
            if c >= offset + height {
                offset = c + 1 - height;
            }
        }
        self.offset.set(offset);

        let width = inner.width as usize;
        let lines: Vec<Line> = self.rows[offset..]
            .iter()
            .take(height)
            .enumerate()
            .map(|(i, row)| self.row_line(row, width, self.cursor == Some(offset + i)))
            .collect();
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn row_line(&self, row: &Row, width: usize, selected: bool) -> Line<'static> {
        let pal = &self.pal;
        let (pane, hits) = match row {
            Row::Header(si) => {
                let (label, _) = truncate(&self.sessions[*si].label, width.saturating_sub(1));
                return Line::styled(format!(" {label}"), Style::new().fg(pal.muted));
            }
            Row::Pane { session, pane, hits } => (&self.sessions[*session].panes[*pane], hits),
        };
        let (icon, icon_color) = match pane.kind {
            Kind::Claude => ("✻", pal.claude),
            Kind::Neovim => ("◆", pal.neovim),
            Kind::OpenCode => ("▣", Color::Reset),
            Kind::Shell => ("❯", pal.muted),
        };
        let check = if pane.block_id == self.opts.origin { "✓" } else { " " };
        let right = format!("{}  {check} ", pane.status);
        let room = width.saturating_sub(6 + right.width() + 1);
        let (title, kept) = truncate(&pane.title, room);

        let base = if selected { Style::new().fg(pal.on_accent).bg(pal.accent) } else { Style::new() };
        let hit = if selected {
            base.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            base.fg(pal.accent).add_modifier(Modifier::BOLD)
        };
        let mut spans = vec![
            Span::styled("   ", base),
            Span::styled(icon, if selected { base } else { base.fg(icon_color) }),
            Span::styled("  ", base),
        ];
        // The title, with the characters the filter matched highlighted.
        let mut run = String::new();
        let mut run_hit = false;
        for (i, c) in title.chars().enumerate() {
            let is_hit = i < kept && hits.contains(&i);
            if is_hit != run_hit && !run.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut run), if run_hit { hit } else { base }));
            }
            run_hit = is_hit;
            run.push(c);
        }
        if !run.is_empty() {
            spans.push(Span::styled(run, if run_hit { hit } else { base }));
        }
        let pad = width.saturating_sub(6 + title.width() + right.width());
        spans.push(Span::styled(" ".repeat(pad), base));
        let muted = if selected { base.fg(pal.on_accent_muted) } else { base.fg(pal.muted) };
        spans.push(Span::styled(right, muted));
        Line::from(spans)
    }

    fn draw_preview(&self, f: &mut Frame, area: Rect) {
        let mut block = self.card().padding(Padding::horizontal(1));
        if let Some((session, pane)) = self.selected() {
            let label = format!(" {} › {} ", session.label, pane.title);
            block = block.title(Line::styled(label, Style::new().fg(self.pal.muted)));
        }
        let inner = block.inner(area);
        self.preview_size.set((inner.width, inner.height));
        f.render_widget(block, area);
        f.render_widget(Paragraph::new(vt::fit(&self.preview, inner.height as usize)), inner);
    }
}

/// Cuts `s` to `max` columns with "…". Returns the text and how many of the
/// original characters it kept (to know which highlights still show).
fn truncate(s: &str, max: usize) -> (String, usize) {
    if s.width() <= max {
        return (s.to_string(), s.chars().count());
    }
    let mut out = String::new();
    let mut used = 0;
    let mut kept = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > max {
            break;
        }
        out.push(c);
        used += w;
        kept += 1;
    }
    out.push('…');
    (out, kept)
}
