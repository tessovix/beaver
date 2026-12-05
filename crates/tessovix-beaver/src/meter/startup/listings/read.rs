//! The list events in the JSON of one Claude Code line. The code keeps names and sizes only.

use std::collections::HashSet;

use serde_json::Value;

use super::{Event, Kind, Listing};
use crate::meter::parse::{blocks, is_type};

/// The skill tool.
const SKILL_TOOL: &str = "Skill";
/// The names of the agent tool.
const AGENT_TOOLS: [&str; 2] = ["Agent", "Task"];
/// The agent of an agent call that gives no type.
const DEFAULT_AGENT: &str = "general-purpose";
/// The text around the name of a slash command in a user message.
const COMMAND_START: &str = "<command-name>/";
const COMMAND_END: &str = "</command-name>";

/// The strings of the list `key` of `object`.
fn strings<'a>(object: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    let list = object.get(key).and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_str)
}

/// The entry name at the start of a list line `- NAME: text`. `None` if the line has no name.
fn line_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("- ")?;
    rest.split_once(": ")
        .map(|(name, _)| name)
        .or(rest.strip_suffix(':'))
}

/// (name, characters) of each entry of the skill list text. An entry continues on the lines
/// until the next line that starts with a name of `names`.
fn skill_sizes(content: &str, names: &HashSet<&str>) -> Vec<(String, u64)> {
    let mut sizes: Vec<(String, u64)> = Vec::new();
    for line in content.split('\n') {
        // The line and its newline.
        let chars = line.chars().count() as u64 + 1;
        match line_name(line).filter(|name| names.contains(name)) {
            Some(name) => sizes.push((name.to_owned(), chars)),
            None => {
                if let Some(last) = sizes.last_mut() {
                    last.1 += chars;
                }
            }
        }
    }
    sizes
}

/// The list in the `attachment` object of a line. `None` if it is no skill or agent list.
pub(in crate::meter) fn listing(attachment: &Value) -> Option<Event> {
    let initial = attachment.get("isInitial").and_then(Value::as_bool) == Some(true);
    match attachment.get("type").and_then(Value::as_str)? {
        "skill_listing" => {
            let names: HashSet<&str> = strings(attachment, "names").collect();
            let content = attachment.get("content").and_then(Value::as_str)?;
            let added = skill_sizes(content, &names);
            let listing = Listing {
                initial,
                added,
                ..Listing::default()
            };
            Some(Event::Listed(Kind::Skill, listing))
        }
        "agent_listing_delta" => {
            let lines: Vec<&str> = strings(attachment, "addedLines").collect();
            let size = |name: &str| {
                let line = lines.iter().find(|line| line_name(line) == Some(name));
                line.map_or(0, |line| line.chars().count() as u64 + 1)
            };
            let added = strings(attachment, "addedTypes").map(|name| (name.to_owned(), size(name)));
            let owned = |key| strings(attachment, key).map(str::to_owned).collect();
            let listing = Listing {
                initial,
                added: added.collect(),
                removed: owned("removedTypes"),
                built_in: owned("builtInTypes"),
            };
            Some(Event::Listed(Kind::Agent, listing))
        }
        _ => None,
    }
}

/// The skill and agent uses in the tool calls of an assistant message.
pub(in crate::meter) fn tool_uses(message: &Value) -> Vec<Event> {
    blocks(message.get("content"))
        .filter(|b| is_type(b, "tool_use"))
        .filter_map(|b| {
            let name = b.get("name").and_then(Value::as_str)?;
            let input = b.get("input");
            let text = |key: &str| input.and_then(|i| i.get(key)).and_then(Value::as_str);
            if name == SKILL_TOOL {
                let skill = text("skill")?;
                let skill = skill.strip_prefix('/').unwrap_or(skill);
                return Some(Event::Used(Kind::Skill, skill.to_owned()));
            }
            let agent = AGENT_TOOLS.contains(&name).then(|| text("subagent_type"))?;
            let agent = agent.unwrap_or(DEFAULT_AGENT);
            Some(Event::Used(Kind::Agent, agent.to_owned()))
        })
        .collect()
}

/// The skill uses as slash commands in the text of a user message.
pub(in crate::meter) fn commands(content: Option<&Value>) -> Vec<Event> {
    let texts = content
        .and_then(Value::as_str)
        .into_iter()
        .chain(blocks(content).filter_map(|b| b.get("text").and_then(Value::as_str)));
    texts
        .flat_map(|text| text.split(COMMAND_START).skip(1))
        .filter_map(|rest| rest.split_once(COMMAND_END))
        .map(|(name, _)| Event::Used(Kind::Skill, name.to_owned()))
        .collect()
}
