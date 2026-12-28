//! What an assistant should know to work a computer well, offered in the two
//! ways there are: as a skill, to those that know the extension of the protocol
//! for them, and by a tool, to all others.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const EXTENSION: &str = "io.modelcontextprotocol/skills";
/// The tool.
pub const GUIDE: &str = "ui.guide";
const ROOT: &str = "skill://computer/";
/// The first is the skill, the others are what it refers to.
const FILES: [(&str, &str); 3] = [
    ("SKILL.md", include_str!("computer/SKILL.md")),
    ("drawing.md", include_str!("computer/drawing.md")),
    ("recipes.md", include_str!("computer/recipes.md")),
];

/// The head of the skill, and what comes after it. Every value in it is a line
/// of plain text.
fn parts() -> (Value, &'static str) {
    let (_, text) = FILES[0];
    let (head, body) = text.trim_start_matches("---").split_once("\n---").expect("it has a head");
    let head = head.lines().filter_map(|line| line.trim_end().split_once(": ")).map(|(name, value)| (name.to_owned(), Value::from(value))).collect();
    (Value::Object(head), body.trim_start())
}

/// What a list of skills has of this one. Assistants compare what they read
/// with it.
pub fn entry() -> Value {
    let files = FILES.map(|(name, text)| json!({ "uri": format!("{ROOT}{name}"), "digest": format!("sha256:{}", hex::encode(Sha256::digest(text))), "size": text.len() }));
    json!({ "uri": format!("{ROOT}{}", FILES[0].0), "frontmatter": parts().0, "resources": files })
}

pub fn is_it(uri: &Value) -> bool {
    uri.as_str().and_then(|uri| uri.strip_prefix(ROOT)) == Some(FILES[0].0)
}

/// One of its files, as a resource.
pub fn file(uri: &Value) -> Option<Value> {
    let name = uri.as_str()?.strip_prefix(ROOT)?;
    let (_, text) = FILES.iter().find(|(file, _)| *file == name)?;
    Some(json!({ "contents": [{ "uri": uri, "mimeType": "text/markdown", "text": text }] }))
}

fn topics() -> impl Iterator<Item = &'static str> {
    FILES[1..].iter().filter_map(|(name, _)| name.strip_suffix(".md"))
}

pub fn tool() -> Value {
    json!({
        "name": GUIDE,
        "description": "How to work this computer well: read it once before a longer task, before drawing or CAD (drawing), or when steps fail (recipes). Not needed if you have the skill named computer.",
        "inputSchema": { "type": "object", "additionalProperties": false, "properties": { "topic": { "type": "string", "enum": topics().collect::<Vec<_>>(), "description": "without it: the basics" } } },
    })
}

/// The same for the tool.
pub fn guide(arguments: &Value) -> Result<String, String> {
    match &arguments["topic"] {
        Value::Null => Ok(topics().fold(parts().1.to_owned(), |text, topic| text.replace(&format!("`{topic}.md`"), &format!("`{GUIDE}` with topic {topic}")))),
        topic => FILES[1..].iter().find(|(name, _)| name.strip_suffix(".md") == topic.as_str()).map(|(_, text)| (*text).to_owned()).ok_or_else(|| format!("there is no topic {topic}, only {}", topics().collect::<Vec<_>>().join(", "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skill_is_what_its_entry_says() {
        let entry = entry();
        let head = entry["frontmatter"].as_object().unwrap();
        assert_eq!(head.keys().collect::<Vec<_>>(), ["description", "name"]);
        assert_eq!(head["name"], "computer", "as the folder");
        // Plain in YAML as well.
        assert!(!head["description"].as_str().unwrap().contains([':', '#', '"']) && head["description"].as_str().unwrap().len() < 1024);
        assert!(is_it(&entry["uri"]) && !is_it(&json!("skill://computer/drawing.md")));
        for listed in entry["resources"].as_array().unwrap() {
            let read = file(&listed["uri"]).unwrap();
            let text = read["contents"][0]["text"].as_str().unwrap();
            assert_eq!((listed["size"].as_u64().unwrap() as usize, listed["digest"].as_str().unwrap()), (text.len(), format!("sha256:{}", hex::encode(Sha256::digest(text))).as_str()));
        }
        assert!(file(&json!("skill://computer/../secret")).is_none());
    }

    #[test]
    fn the_tool_tells_the_same() {
        let basics = guide(&json!({})).unwrap();
        assert!(basics.starts_with("# Working") && basics.contains("`ui.guide` with topic drawing") && !basics.contains(".md"));
        assert!(guide(&json!({ "topic": "drawing" })).unwrap().contains("SVG path"));
        assert!(guide(&json!({ "topic": "cooking" })).unwrap_err().contains("drawing, recipes"));
    }

    /// Whoever follows them must not run into an error.
    #[test]
    fn its_examples_are_steps_that_can_be_done() {
        let mut count = 0;
        for (name, text) in FILES {
            for block in text.split("```json\n").skip(1).map(|rest| rest.split("```").next().unwrap()) {
                let steps: Value = serde_json::from_str(block).unwrap_or_else(|e| panic!("{name}: {e}: {block}"));
                let steps = if steps.is_array() { steps } else { json!([steps]) };
                super::super::desk::understood(json!({ "steps": steps })).unwrap_or_else(|e| panic!("{name}: {e}: {block}"));
                count += 1;
            }
        }
        assert_eq!(count, 5);
    }
}
