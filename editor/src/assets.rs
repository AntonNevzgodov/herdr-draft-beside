// The skill's assets, built into the editor so a downloaded binary needs
// nothing beside it: the agents' profiles, the destinations, and their
// generic logos.

pub const AGENTS: &str = include_str!("../../skills/draft-beside/assets/agents.json");
pub const DESTINATIONS: &str = include_str!("../../skills/draft-beside/assets/destinations.json");

/// A destination's generic logo (assets/logos), by its file name
pub fn logo(name: &str) -> Option<&'static [u8]> {
    match name {
        "commit.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/commit.png")),
        "github.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/github.png")),
        "gmail.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/gmail.png")),
        "linear.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/linear.png")),
        "notion.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/notion.png")),
        "prompt.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/prompt.png")),
        "slack.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/slack.png")),
        "text.png" => Some(include_bytes!("../../skills/draft-beside/assets/logos/text.png")),
        _ => None,
    }
}
