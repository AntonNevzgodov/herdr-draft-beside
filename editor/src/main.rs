// A draft editor for the terminal: Markdown drawn as it reads, the cursor's
// line as typed. Every row on screen is laid out by this program, so
// scrolling, clicks and wrapping follow what's shown.
mod agent;
mod app;
mod boxes;
mod changes;
mod doc;
mod highlight;
mod layout;
mod mascot;
mod md;
mod term;

use ratatui::crossterm::cursor::SetCursorStyle;
use ratatui::crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use std::fs;
use std::io::{self, stdout, Write};
use std::path::PathBuf;

fn main() -> io::Result<()> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: draft-editor FILE");
        std::process::exit(2);
    };
    let path = PathBuf::from(path);
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut app = app::App::new(path, &text);
    // open-draft.sh names the agent's pane and kind
    let pane = std::env::var("DRAFT_AGENT_PANE").unwrap_or_default();
    if let Some(root) = agent::skill_root() {
        app.set_skill_root(&root);
        if !pane.is_empty() {
            let kind = std::env::var("DRAFT_AGENT_KIND").unwrap_or_default();
            app.set_agent(agent::Agent::new(pane, kind, root));
        }
    }
    // ratatui::init's setup, on a backend that never clears the screen
    ratatui::crossterm::terminal::enable_raw_mode()?;
    execute!(stdout(), ratatui::crossterm::terminal::EnterAlternateScreen)?;
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        ratatui::restore();
        hook(info);
    }));
    let mut terminal = ratatui::Terminal::new(term::NoClear::new(ratatui::backend::CrosstermBackend::new(stdout())))?;
    // clicks, drags and the wheel; not every pointer move, which would wake
    // the editor for nothing
    let _ = stdout().write_all(b"\x1b[?1000h\x1b[?1002h\x1b[?1006h");
    let _ = execute!(stdout(), EnableBracketedPaste, SetCursorStyle::BlinkingBar);
    let _ = execute!(stdout(), PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    let result = app.run(&mut terminal);
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    let _ = stdout().write_all(b"\x1b[?1006l\x1b[?1002l\x1b[?1000l");
    let _ = execute!(stdout(), DisableBracketedPaste, SetCursorStyle::DefaultUserShape);
    ratatui::restore();
    result
}
