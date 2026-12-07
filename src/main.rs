mod app;
mod fuzzy;
mod rex;
mod theme;
mod vt;

use std::io::IsTerminal;
use std::process::ExitCode;

const HELP: &str = "\
rexjump — jump between Rex sessions and panes, with a live preview

Usage:
  rexjump [--origin BLOCK] [--client CLIENT]

Runs in the current terminal; the Rex action in init.lua opens it in a
floating pane.
      --origin BLOCK    pane that was focused: starts selected, marked ✓
      --client CLIENT   Rex app to switch (the action's ctx.client_id)

In the switcher:
  type            filter by pane title or session name (accents ignored)
  ↑↓              previous / next pane      PgUp PgDn  a page
  ← →             previous / next session (wraps around)
  Enter / click   go to the pane (needs Remote Control on in Rex.app)
  Ctrl-U Ctrl-W   clear the filter / its last word
  Esc             close
";

fn main() -> ExitCode {
    let mut origin = std::env::var("REX_SWITCH_ORIGIN").unwrap_or_default();
    let mut client = std::env::var("REX_CLIENT").ok();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--origin" => origin = args.next().unwrap_or_default(),
            "--client" => client = args.next(),
            "help" | "-h" | "--help" => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("rexjump: unknown option: {other}\n\n{HELP}");
                return ExitCode::FAILURE;
            }
        }
    }
    if !std::io::stdout().is_terminal() {
        eprintln!("rexjump: needs a terminal");
        return ExitCode::FAILURE;
    }
    let opts = app::Options {
        origin,
        client: client.filter(|c| !c.is_empty()),
        own_block: std::env::var("REX_BLOCK").unwrap_or_default(),
    };
    match app::run(opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rexjump: {e}");
            ExitCode::FAILURE
        }
    }
}
