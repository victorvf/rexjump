# rexjump

Jump between your [Rex](https://superlogical.com/rex) sessions and panes with a
live preview, like tmux's `choose-tree`. Every session is listed with its panes
under it; the highlighted pane's screen shows up on the right as you move, so
you find the one you want by what's in it, not by its name.

```
╭──────────────────────────────────────────────╮ ╭ api-refactor › Review the auth module ─────────╮
│ ⌕ Search sessions, tabs, and panes…     8/8  │ │                                                │
╰──────────────────────────────────────────────╯ │ ⏺ The token check runs before the cache, so a  │
╭──────────────────────────────────────────────╮ │   revoked token is rejected right away.        │
│ api-refactor                                 │ │                                                │
│   ✻  Review the auth module       Working  ✓ │ │   Ran 3 shell commands                         │
│   ◆  Neovim                                  │ │                                                │
│   ❯  zsh ~/code/api                          │ │ ✻ Brewed for 12s · done 10:42                  │
│ docs-site                                    │ │                                                │
│   ✻  Fix broken links            Done 12m    │ │ ────────────────────────────────────────────── │
│   ❯  npm run dev                             │ │ ❯                                              │
│ release-notes                                │ │ ────────────────────────────────────────────── │
│   ▣  Draft the changelog          Idle 1h    │ │                                                │
│   ❯  zsh ~/code/notes                        │ │                                                │
╰ ↵ open   ↑↓ pane   ←→ session   esc close ───╯ ╰────────────────────────────────────────────────╯
```

## Features

- **Sessions and their panes.** Each session's name, then its panes, in Rex's
  order. Each pane shows an icon for what runs in it (`✻` Claude Code, `◆`
  Neovim, `▣` OpenCode, `❯` a shell), its title, and what the program reports
  (`Working`, `Done 12m`, `Idle 1h`). `✓` marks the pane you came from, and the
  list opens with it selected.
- **Live preview.** The highlighted pane's screen, colors included, refreshed
  every second while you look at it.
- **Jump by session.** `←` and `→` go to the previous or next session from any
  row, wrapping around; `↑` and `↓` move one pane at a time and skip the
  session names.
- **Filter as you type.** Matches the pane's title or its session's name.
  Every word has to match, letters can have gaps (`ram` finds "Review the auth module"),
  and case and accents are ignored. The matched letters are highlighted.
- **Toggle.** The shortcut opens it, and closes it when it's already open.
- **Follows your Rex theme.** It asks the terminal for its colors, the same
  way [rexdiff](https://github.com/victorvf/rexdiff) does, so it matches
  light and dark themes.
- **Small.** A single native binary with four dependencies (ratatui,
  serde_json, unicode-width, libc). The fuzzy matcher and the reader for the
  preview's colors are a few dozen lines each, in this repository.

## Requirements

- [Rex](https://superlogical.com/rex) on macOS. (Linux should work but is
  untested.)
- **Remote Control** turned on in Rex.app (Settings › General › Client Info).
  Going to the chosen pane asks the app to show it, and Rex only takes that
  from a terminal program with Remote Control on. Without it, everything else
  works and Enter shows Rex's message in the footer.
- A Rust toolchain to build it: `brew install rust`, or
  [rustup](https://rustup.rs).

## Install

```sh
git clone https://github.com/victorvf/rexjump
cd rexjump
make install
```

`make install` builds a release binary and links `~/.local/bin/rexjump` to it.
Make sure `~/.local/bin` is on your `PATH`. Since it's a link, running
`make build` again later updates the command in place.

### Keyboard shortcut

Copy [`extras/rex/init.lua`](extras/rex/init.lua) into your Rex config at
`~/.config/rex/init.lua` (or append it if you already have one), then reload:

```sh
rex config reload
```

Now **Cmd + J** opens rexjump as a floating pane over the current window.
Press it again to close it. The action also shows up in the command palette
as "rexjump: Jump to Session or Pane…". Change the key in the last line of the
file if you prefer another one.

## Usage

| Key | Action |
| --- | --- |
| type | Filter by pane title or session name |
| `↑` `↓` / `Ctrl-P` `Ctrl-N` / `Ctrl-K` `Ctrl-J` | Previous / next pane |
| `PgUp` / `PgDn` | A page up / down |
| `←` / `→` | Previous / next session, wrapping around |
| `Enter` | Go to the pane |
| `Backspace` / `Ctrl-W` / `Ctrl-U` | Delete a letter / the last word / the whole filter |
| `Esc` / `Ctrl-C` | Close |

With the mouse: scroll the list, click a pane to select it, and click it again
to go there.

In a pane at least 100 columns wide the preview sits to the right of the list;
in a narrower one it goes below.

Run from a terminal, `rexjump` opens in that terminal instead of a floating
pane:

```sh
rexjump                       # run it in this terminal
rexjump --origin BLOCK        # start on this pane, marked ✓
rexjump --client CLIENT       # the Rex app to switch (when several are connected)
rexjump help
```

## How it works

1. The shortcut runs the `rexjump` action from `init.lua`. If a floating pane
   in the session is already running `rexjump`, it closes that layer and stops.
   Otherwise it opens a floating layer running `rexjump`, passing the pane that
   was focused (`--origin`) and the app that pressed the key (`--client`).
2. `rexjump` is a terminal UI built with [ratatui](https://ratatui.rs). It
   talks to Rex only through the `rex` command:
   - `rex ls` and `rex window ls` list the sessions, tabs, and panes. For each
     pane, `rex block call` reads its `title`, `program_status`, and `process`,
     all panes at once on separate threads. The list is read again every five
     seconds;
   - `rex capture --format=vt` reads the highlighted pane's screen, on a
     background thread, and `src/vt.rs` turns its color codes into ratatui
     styles;
   - Enter runs `rex focus` to focus the pane inside its tab, then
     `rex do session.select` to show that tab in the app.
3. When it ends, Rex closes the floating pane.

When rexjump runs from a shortcut, PATH is the Rex server's, which may not
include `rex`; it then uses the `rex` bundled with the app. Set `REX_BIN` to
use another one.

### Code map

| File | What it does |
| --- | --- |
| `src/main.rs` | Command line options |
| `src/app.rs` | The switcher: list, filter, preview, keyboard/mouse, and drawing |
| `src/rex.rs` | Everything asked of Rex: sessions, panes, captures, and the jump |
| `src/fuzzy.rs` | The filter's matcher |
| `src/vt.rs` | Turns a pane capture's color codes into ratatui text |
| `src/theme.rs` | Reads the terminal colors and derives the palette |

## Limitations

- The preview shows the highlighted pane only, not the whole layout of its
  tab.
- The selected row is a plain rectangle: a terminal can't round its corners.
- Opening a pane needs Remote Control on in Rex.app (see Requirements).
- The preview keeps the color and "cursor forward" codes of a capture and
  drops every other escape sequence; a program that draws by moving the cursor
  around may look off.

## License

[MIT](LICENSE): use it, copy it, change it, and share it, as long as the
copyright and license notice stay with the code.
