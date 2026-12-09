// A draft editor for the terminal: Markdown drawn as it reads, the cursor's
// line as typed. Every row on screen is laid out by this program, so
// scrolling, clicks and wrapping follow what's shown.
mod app;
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
    let mut terminal = ratatui::init();
    let _ = execute!(stdout(), EnableMouseCapture, EnableBracketedPaste, SetCursorStyle::SteadyBar);
    let _ = execute!(stdout(), PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    let result = app.run(&mut terminal);
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    let _ = execute!(stdout(), DisableBracketedPaste, DisableMouseCapture, SetCursorStyle::DefaultUserShape);
    ratatui::restore();
    result
}
