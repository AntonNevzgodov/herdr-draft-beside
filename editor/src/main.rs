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
mod md;

use ratatui::crossterm::cursor::SetCursorStyle;
use ratatui::crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use std::fs;
use std::io::{self, stdout};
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
    let mut terminal = ratatui::init();
    let _ = execute!(stdout(), EnableMouseCapture, EnableBracketedPaste, SetCursorStyle::BlinkingBar);
    let _ = execute!(stdout(), PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    let result = app.run(&mut terminal);
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    let _ = execute!(stdout(), DisableBracketedPaste, DisableMouseCapture, SetCursorStyle::DefaultUserShape);
    ratatui::restore();
    result
}
