// A draft editor for the terminal: Markdown drawn as it reads, the cursor's
// line as typed. Every row on screen is laid out by this program, so
// scrolling, clicks and wrapping follow what's shown.
mod agent;
mod app;
mod assets;
mod boxes;
mod changes;
mod doc;
mod edit;
mod extras;
mod herdr;
mod highlight;
mod imaging;
mod hook;
mod layout;
mod mascot;
mod open;
mod md;
mod meta;
mod term;
mod update;

use ratatui::crossterm::cursor::SetCursorStyle;
use ratatui::crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use std::fs;
use std::io::{self, stdout, Write};
use std::path::PathBuf;

const USAGE: &str = "usage:
  draft-editor open FILE        open the draft in a herdr pane beside the agent's; prints the pane's ID
  draft-editor FILE             edit the draft here
  draft-editor body FILE        print the draft without its front matter: the text that goes out
  draft-editor hook EVENT       the plugin's hook (prompt, tool, stop), its event on stdin
  draft-editor extras …         download the optional extras (the agents' mascots, the services' icons); see draft-editor extras
  draft-editor --version";

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["open", file] => {
            let editor = std::env::current_exe().and_then(fs::canonicalize)?;
            let h = herdr::Herdr::default();
            match open::open(&h, &open::Caller::from_env(), std::path::Path::new(file), &editor, std::time::Duration::from_secs(5)) {
                Ok(pane) => {
                    println!("{pane}");
                    return Ok(());
                }
                Err(f) => {
                    eprintln!("{}", f.message);
                    std::process::exit(f.code);
                }
            }
        }
        ["body", file] => {
            print!("{}", meta::body(&fs::read_to_string(file)?));
            return Ok(());
        }
        ["hook", event] => {
            let mut input = String::new();
            io::Read::read_to_string(&mut io::stdin(), &mut input)?;
            if let Some(out) = hook::handle(event, &input, &hook::pending_dir()) {
                println!("{out}");
            }
            return Ok(());
        }
        ["extras", ref rest @ ..] => std::process::exit(extras::command(rest)),
        ["--version"] => {
            println!("draft-editor {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        [file] if !file.starts_with('-') => PathBuf::from(file),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut app = app::App::new(path, &text);
    // `draft-editor open` names the agent's pane and kind
    let pane = std::env::var("DRAFT_AGENT_PANE").unwrap_or_default();
    if !pane.is_empty() {
        let kind = std::env::var("DRAFT_AGENT_KIND").unwrap_or_default();
        app.set_agent(agent::Agent::new(pane, kind));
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
    app.stop_agent();
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    let _ = stdout().write_all(b"\x1b[?1006l\x1b[?1002l\x1b[?1000l");
    let _ = execute!(stdout(), DisableBracketedPaste, SetCursorStyle::DefaultUserShape);
    ratatui::restore();
    if let (Ok(()), Some(editor)) = (&result, &app.relaunch) {
        // the updated editor takes over this process, the pane and the
        // environment naming the agent with it
        use std::os::unix::process::CommandExt;
        return Err(std::process::Command::new(editor).arg(&app.path).exec());
    }
    result
}
