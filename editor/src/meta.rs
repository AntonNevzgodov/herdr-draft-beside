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

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.split('\n').map(str::to_string).collect()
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
