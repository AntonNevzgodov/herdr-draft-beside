// A draft editor for the terminal: Markdown drawn as it reads, the cursor's
// line as typed. Every row on screen is laid out by this program, so
// scrolling, clicks and wrapping follow what's shown.
mod agent;
mod app;
mod assets;
mod boxes;
mod changes;
mod clipboard;
mod convert;
mod doc;
mod edit;
mod editors;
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
mod paths;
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
  draft-editor open FILE [--in PANE]
                                open the draft in a herdr pane beside the agent's, or in PANE,
                                one waiting at its shell's prompt; prints the pane's ID
  draft-editor FILE             edit the draft here
  draft-editor body [--markdown] FILE
                                print the draft without its front matter: the text that goes out;
                                refuses an unfinished draft. --markdown: a Slack draft as standard Markdown
  draft-editor close FILE [--delete]
                                close the draft's editor pane and delete the files beside it;
                                --delete: the draft too
  draft-editor copy             put stdin on the system clipboard
  draft-editor hook EVENT       the plugin's hook (prompt, stop), its event on stdin
  draft-editor extras …         download the optional extras (the agents' mascots, the services' icons); see draft-editor extras
  draft-editor --version";

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["open", file] | ["open", file, "--in", _] | ["open", "--in", _, file] => {
            let into = args.iter().position(|a| a == "--in").map(|i| args[i + 1].as_str());
            let editor = std::env::current_exe().and_then(fs::canonicalize)?;
            let h = herdr::Herdr::default();
            match open::open(&h, &open::Caller::from_env(), std::path::Path::new(file), &editor, into, std::time::Duration::from_secs(5)) {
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
        ["body", file] | ["body", "--markdown", file] | ["body", file, "--markdown"] => {
            let text = fs::read_to_string(file)?;
            let dests: serde_json::Value = serde_json::from_str(assets::DESTINATIONS).unwrap_or_default();
            if let Some(why) = meta::unfinished(&text, &dests) {
                eprintln!("the draft isn't ready to go out: {why}");
                std::process::exit(1);
            }
            let body = meta::body(&text);
            let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
            let slack = meta::Meta::parse(&lines).is_some_and(|m| m.destination() == Some("slack"));
            if args.iter().any(|a| a == "--markdown") && slack {
                print!("{}", convert::mrkdwn_to_markdown(&body));
            } else {
                print!("{body}");
            }
            return Ok(());
        }
        ["close", file] | ["close", file, "--delete"] | ["close", "--delete", file] => {
            let h = herdr::Herdr::default();
            let delete = args.iter().any(|a| a == "--delete");
            let wait = std::time::Duration::from_secs(2);
            if let Err(e) = editors::close(&h, &crate::paths::data_dir(), std::path::Path::new(file), delete, wait) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return Ok(());
        }
        ["hook", event] => {
            let mut input = String::new();
            io::Read::read_to_string(&mut io::stdin(), &mut input)?;
            let pane = std::env::var("HERDR_PANE_ID").ok().filter(|p| !p.is_empty());
            if let Some(out) = hook::handle(event, &input, &hook::pending_dir(), &crate::paths::data_dir(), pane.as_deref()) {
                println!("{out}");
            }
            return Ok(());
        }
        ["copy"] => std::process::exit(clipboard::command()),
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
        app.set_agent(agent::Agent::new(pane.clone(), kind));
    }
    // recorded for the plugin's hook and `draft-editor close`; the pane is
    // the editor's own only when `draft-editor open` started it there
    let data = crate::paths::data_dir();
    let own_pane = std::env::var("DRAFT_FILE").ok().filter(|f| !f.is_empty()).and_then(|_| std::env::var("HERDR_PANE_ID").ok());
    let me = editors::Entry {
        pid: std::process::id(),
        draft: std::path::absolute(&app.path).unwrap_or_else(|_| app.path.clone()),
        pane: own_pane.unwrap_or_default(),
        agent: pane,
    };
    editors::prune(&data);
    let _ = editors::register(&data, &me);
    // ratatui::init's setup, on a backend that never clears the screen
    ratatui::crossterm::terminal::enable_raw_mode()?;
    // before the editor's own input thread reads the terminal
    let (text, bg) = term::query_colors(std::time::Duration::from_millis(300));
    app.colors = (text.unwrap_or(boxes::DEFAULT_COLORS.0), bg.unwrap_or(boxes::DEFAULT_COLORS.1));
    execute!(stdout(), ratatui::crossterm::terminal::EnterAlternateScreen)?;
    let hook = std::panic::take_hook();
    let panic_data = data.clone();
    std::panic::set_hook(Box::new(move |info| {
        editors::unregister(&panic_data, std::process::id());
        ratatui::restore();
        hook(info);
    }));
    let mut terminal = ratatui::Terminal::new(term::NoClear::new(ratatui::backend::CrosstermBackend::new(term::Frames::new(stdout()))))?;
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
    editors::unregister(&data, me.pid);
    if let (Ok(()), Some(editor)) = (&result, &app.relaunch) {
        // the updated editor takes over this process, the pane and the
        // environment naming the agent with it
        use std::os::unix::process::CommandExt;
        return Err(std::process::Command::new(editor).arg(&app.path).exec());
    }
    result
}
