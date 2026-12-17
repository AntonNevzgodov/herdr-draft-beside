// A draft's front matter: `key: value` lines between two `---` lines at
// its very top. It names the destination and its details (channel, subject,
// team…); the text after it is what goes out.
use serde_json::Value;

/// Front matter ends within this many lines, or the draft has none
const MAX_LINES: usize = 100;

#[derive(Debug, Default, PartialEq)]
pub struct Meta {
    /// The lines it takes, both `---` included: 0..end
    pub end: usize,
    /// Each field: its key (lowercase), its value, its line
    pub fields: Vec<(String, String, usize)>,
}

/// Where a field line's key ends and its value starts
pub fn split_field(line: &str) -> Option<(usize, usize)> {
    let colon = line.find(':')?;
    let key = &line[..colon];
    if key.trim().is_empty() || !key.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ')) {
        return None;
    }
    let value = colon + 1 + (line[colon + 1..].len() - line[colon + 1..].trim_start().len());
    Some((colon, value))
}

impl Meta {
    pub fn parse(lines: &[String]) -> Option<Meta> {
        if lines.first()?.trim_end() != "---" {
            return None;
        }
        let close = lines.iter().take(MAX_LINES).skip(1).position(|l| l.trim_end() == "---")? + 1;
        let fields = (1..close)
            .filter_map(|i| {
                let (colon, value) = split_field(&lines[i])?;
                let v = lines[i][value..].trim();
                let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
                Some((lines[i][..colon].trim().to_lowercase(), v.to_string(), i))
            })
            .collect();
        Some(Meta { end: close + 1, fields })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _, _)| k == key).map(|(_, v, _)| v.as_str()).filter(|v| !v.is_empty())
    }

    pub fn destination(&self) -> Option<&str> {
        self.get("destination")
    }

    /// The destination's required fields that are missing or empty
    pub fn missing(&self, dest: &Value) -> Vec<String> {
        fields(dest)
            .filter(|f| f.get("required").and_then(Value::as_bool) == Some(true))
            .filter_map(|f| f.get("key").and_then(Value::as_str))
            .filter(|k| self.get(k).is_none())
            .map(str::to_string)
            .collect()
    }

    /// The lines whose value isn't one the destination allows for its key
    pub fn invalid(&self, dest: &Value) -> Vec<usize> {
        self.fields
            .iter()
            .filter(|(k, v, _)| {
                let allowed = fields(dest)
                    .find(|f| f.get("key").and_then(Value::as_str) == Some(k))
                    .and_then(|f| f.get("values"))
                    .and_then(Value::as_array);
                allowed.is_some_and(|a| !v.is_empty() && !a.iter().any(|x| x.as_str() == Some(v.as_str())))
            })
            .map(|(_, _, l)| *l)
            .collect()
    }
}

/// A destination's fields (destinations.json)
fn fields(dest: &Value) -> impl Iterator<Item = &Value> {
    dest.get("fields").and_then(Value::as_array).into_iter().flatten()
}

/// The text that goes out: the draft without its front matter and the
/// blank lines after it
pub fn body(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let Some(m) = Meta::parse(&lines) else { return text.to_string() };
    let rest = &lines[m.end..];
    let skip = rest.iter().take_while(|l| l.trim().is_empty()).count();
    rest[skip..].join("\n")
}

/// Why the draft can't go out yet, if it can't: a ⟦note⟧ to the agent or a
/// lone bracket left in it, or front matter its destination
/// (destinations.json) doesn't accept
pub fn unfinished(text: &str, dests: &Value) -> Option<String> {
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut open: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        for c in line.chars() {
            match (c, open) {
                ('⟦', Some(o)) => return Some(format!("line {}: a ⟦ without its ⟧", o + 1)),
                ('⟦', None) => open = Some(i),
                ('⟧', None) => return Some(format!("line {}: a ⟧ without its ⟦", i + 1)),
                ('⟧', Some(o)) => return Some(format!("line {}: a ⟦note⟧ to the agent is still there", o + 1)),
                _ => {}
            }
        }
    }
    if let Some(o) = open {
        return Some(format!("line {}: a ⟦ without its ⟧", o + 1));
    }
    let m = Meta::parse(&lines)?;
    let Some(name) = m.destination() else { return Some("the front matter names no destination".into()) };
    let Some(dest) = dests.get(name).filter(|d| d.is_object()) else { return Some(format!("unknown destination: {name}")) };
    let missing = m.missing(dest);
    if !missing.is_empty() {
        return Some(format!("{name} needs {}", missing.join(", ")));
    }
    let line = *m.invalid(dest).first()?;
    let (key, value, _) = m.fields.iter().find(|(_, _, l)| *l == line)?;
    let allowed: Vec<&str> = fields(dest)
        .find(|f| f.get("key").and_then(Value::as_str) == Some(key))
        .and_then(|f| f.get("values"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    Some(format!("line {}: {key} can't be {value}, only {}", line + 1, allowed.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.split('\n').map(str::to_string).collect()
    }

    #[test]
    fn a_draft_with_a_note_or_a_bad_field_is_unfinished() {
        let dests: Value = serde_json::from_str(crate::assets::DESTINATIONS).unwrap();
        let ok = "---\ndestination: slack\nchannel: #general\n---\n\nHi *all*\n";
        assert_eq!(unfinished(ok, &dests), None);
        assert_eq!(unfinished("No front matter", &dests), None);
        let un = |t: &str| unfinished(t, &dests).unwrap_or_default();
        assert_eq!(un(&format!("{ok}one ⟦shorter⟧\n")), "line 7: a ⟦note⟧ to the agent is still there");
        assert_eq!(un(&format!("{ok}one ⟦across\nlines⟧\n")), "line 7: a ⟦note⟧ to the agent is still there");
        assert_eq!(un(&format!("{ok}one ⟦\n")), "line 7: a ⟦ without its ⟧");
        assert_eq!(un(&format!("{ok}one ⟧\n")), "line 7: a ⟧ without its ⟦");
        assert_eq!(un("---\ndestination: slack\nchannel:\n---\nHi"), "slack needs channel");
        assert_eq!(un("---\ndestination: email\n---\nHi"), "email needs to, subject");
        assert_eq!(un("---\ntopic: x\n---\nHi"), "the front matter names no destination");
        assert_eq!(un("---\ndestination: fax\n---\nHi"), "unknown destination: fax");
        assert_eq!(
            un("---\ndestination: github\nrepo: a/b\nkind: pr\n---\nHi"),
            "line 4: kind can't be pr, only comment, description, issue"
        );
    }

    /// SKILL.md's destinations table: the destinations, their fields and
    /// which are required, as in destinations.json
    #[test]
    fn the_skills_destinations_table_matches_destinations_json() {
        let skill = include_str!("../../skills/draft-beside/SKILL.md");
        let dests: Value = serde_json::from_str(crate::assets::DESTINATIONS).unwrap();
        let mut table = Vec::new();
        let rows = skill.lines().skip_while(|l| !l.starts_with("| Destination |")).skip(2).take_while(|l| l.starts_with('|'));
        for row in rows {
            let cells: Vec<&str> = row.split(" | ").collect();
            let name = cells[0].trim_start_matches("| `").split('`').next().unwrap().to_string();
            // each field is a `key`, then a * when required, then any
            // explanation in brackets
            let mut fields = Vec::new();
            let mut depth = 0;
            let mut rest = cells[1];
            while let Some(i) = rest.find(['`', '(', ')']) {
                match rest.as_bytes()[i] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {
                        let after = &rest[i + 1..];
                        let end = after.find('`').unwrap();
                        if depth == 0 {
                            fields.push((after[..end].to_string(), after[end + 1..].starts_with('*')));
                        }
                        rest = &after[end + 1..];
                        continue;
                    }
                }
                rest = &rest[i + 1..];
            }
            table.push((name, fields));
        }
        let mut json: Vec<(String, Vec<(String, bool)>)> = dests
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, v)| v.is_object())
            .map(|(k, v)| {
                let f = fields(v)
                    .map(|f| (f["key"].as_str().unwrap().to_string(), f.get("required").and_then(Value::as_bool) == Some(true)))
                    .collect();
                (k.clone(), f)
            })
            .collect();
        assert!(!table.is_empty(), "the table is there");
        table.sort();
        json.sort();
        assert_eq!(table, json);
    }

    #[test]
    fn front_matter_gives_its_fields_and_where_it_ends() {
        let m = Meta::parse(&lines("---\ndestination: slack\nChannel: #general\ntopic: \"x: y\"\n---\nhi")).unwrap();
        assert_eq!(m.end, 5);
        assert_eq!(m.destination(), Some("slack"));
        assert_eq!(m.get("channel"), Some("#general"), "keys ignore case; a # is kept");
        assert_eq!(m.get("topic"), Some("x: y"), "quotes come off");
        assert_eq!(Meta::parse(&lines("hi\n---\na: b\n---")), None, "only at the very top");
        assert_eq!(Meta::parse(&lines("---\na: b")), None, "not closed yet");
    }

    #[test]
    fn the_body_leaves_the_front_matter_and_the_blank_lines_after_it() {
        assert_eq!(body("---\ndestination: text\n---\n\nHello\n\n---\nend\n"), "Hello\n\n---\nend\n");
        assert_eq!(body("No front matter"), "No front matter");
    }

    #[test]
    fn missing_and_invalid_fields_follow_the_destination() {
        let dest: Value = serde_json::json!({ "fields": [
            { "key": "team", "required": true },
            { "key": "priority", "values": ["high", "low"] },
        ] });
        let m = Meta::parse(&lines("---\ndestination: linear-issue\npriority: soon\n---")).unwrap();
        assert_eq!(m.missing(&dest), vec!["team"]);
        assert_eq!(m.invalid(&dest), vec![2]);
    }
}
