// The data folder: what the editor keeps outside the plugin, so plugin
// updates keep it. The installed editors (bin/<version>/, update.rs and
// scripts/install.sh), the extras (extras.rs, mascot.rs) and the draft panes'
// zsh setup (open.rs) live there. Code that works in it takes the folder as
// a parameter; only the entry points ask for it here.
use std::path::{Path, PathBuf};

/// draft-beside in $XDG_DATA_HOME, else in ~/.local/share
pub fn data_dir() -> PathBuf {
    let var = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty());
    data_dir_in(var("XDG_DATA_HOME").as_deref(), &var("HOME").unwrap_or_default())
}

fn data_dir_in(xdg: Option<&str>, home: &str) -> PathBuf {
    xdg.map(PathBuf::from).unwrap_or_else(|| Path::new(home).join(".local/share")).join("draft-beside")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_folder_follows_xdg_data_home_else_home() {
        assert_eq!(data_dir_in(Some("/x"), "/h"), PathBuf::from("/x/draft-beside"));
        assert_eq!(data_dir_in(None, "/h"), PathBuf::from("/h/.local/share/draft-beside"));
    }
}
