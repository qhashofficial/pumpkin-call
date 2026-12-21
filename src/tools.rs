//! The tools in one table. The command line, the MCP server and the checks of what a caller
//! sends all read it, and nothing else describes a tool to a model.

use std::collections::HashMap;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::diff;

pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub args: &'static [Arg],
}

pub struct Arg {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
    kind: Kind,
}

enum Kind {
    Text,
    /// One of the two ends of a call.
    Direction,
    /// The id of a section of `diff`.
    Section,
    /// A number from 1.
    Page,
}

const QUERY: Arg = Arg {
    name: "query",
    description: "A name, a key from another answer, or a part of one.",
    required: true,
    kind: Kind::Text,
};
const REF: Arg = Arg {
    name: "ref",
    description: "Version to ask, as listed by refs. Without it: the working tree inside a Pumpkin checkout, master elsewhere.",
    required: false,
    kind: Kind::Text,
};
const ASK: &[Arg] = &[QUERY, REF];

pub static TOOLS: [Tool; 13] = [
    Tool {
        name: "refs",
        title: "List the versions",
        description: "Versions of Pumpkin this server can answer about, with commit and date.",
        args: &[],
    },
    Tool {
        name: "calls",
        title: "Show who calls a function and what it calls",
        description: "Ask this before you change a function of Pumpkin's core (crates/pumpkin-core). For a function: the places that call it and the functions it calls, from the compiled code, with file, line and the code there. A call is certain, or possible if it goes through a trait or a type parameter. For a file: its functions and who uses them from other files, which is where a change can break something else. The answer names the exact commit and says if your base differs or the map doesn't cover something.",
        args: &[
            Arg {
                name: "query",
                description: "A function as Type::function, file.rs:function or file.rs:line, or a file.",
                required: true,
                kind: Kind::Text,
            },
            Arg {
                name: "base",
                description: "The commit from `git rev-parse HEAD` in your checkout, to find out if the map is of the same code.",
                required: false,
                kind: Kind::Text,
            },
            Arg {
                name: "direction",
                description: "List only this one, in pages. Without it: the first of both.",
                required: false,
                kind: Kind::Direction,
            },
            Arg {
                name: "page",
                description: "The page, 1 without it.",
                required: false,
                kind: Kind::Page,
            },
            Arg {
                name: "ref",
                description: "Version to ask, as listed by refs. Without it: master.",
                required: false,
                kind: Kind::Text,
            },
        ],
    },
    Tool {
        name: "search",
        title: "Search by name",
        description: "Nodes whose name or key contains the text.",
        args: ASK,
    },
    Tool {
        name: "card",
        title: "Show everything about a symbol",
        description: "Everything about a symbol: event, packet, WIT function, config key, command, block, item, mob, AI goal, data table, SDK item or function. Location, signature, doc and all relations.",
        args: ASK,
    },
    Tool {
        name: "callers",
        title: "Show what points at a symbol",
        description: "What points at a symbol: fire sites of an event, readers of a config key, packets a handler serves, WIT functions a host method implements. Plain function calls are not included, `calls` has those.",
        args: ASK,
    },
    Tool {
        name: "callees",
        title: "Show what a symbol points at",
        description: "What a symbol points at: a packet's handler, the events a function fires, a command's executors. Plain function calls are not included, `calls` has those.",
        args: ASK,
    },
    Tool {
        name: "fires",
        title: "Show where a plugin event is fired",
        description: "Every place a plugin event is built and fired, grouped by Java, Bedrock, common code and plugin host, with the enum cases used.",
        args: ASK,
    },
    Tool {
        name: "packet",
        title: "Look up a packet",
        description: "Java or Bedrock packet by vanilla name, struct name, constant or id (64 or 0x40): id, protocol, struct, handler.",
        args: ASK,
    },
    Tool {
        name: "wit",
        title: "Look up the WIT plugin API",
        description: "WIT plugin API function or type and the host method that implements it.",
        args: ASK,
    },
    Tool {
        name: "config",
        title: "Look up a config key",
        description: "Config key (full or partial, like view_distance) with type, default and the code that reads it.",
        args: ASK,
    },
    Tool {
        name: "command",
        title: "Look up a built-in command",
        description: "Built-in command with permission, default level, executors and registration.",
        args: ASK,
    },
    Tool {
        name: "data",
        title: "Look up generated data",
        description: "Generated pumpkin-data module and the code that uses it.",
        args: ASK,
    },
    Tool {
        name: "diff",
        title: "Compare two versions",
        description: "Changes between two versions: WIT, SDK, events, packets, config, commands, registries. Without a section it returns the counts per section.",
        args: &[
            Arg {
                name: "from",
                description: "The older version, as listed by refs.",
                required: true,
                kind: Kind::Text,
            },
            Arg {
                name: "to",
                description: "The newer version, as listed by refs.",
                required: true,
                kind: Kind::Text,
            },
            Arg {
                name: "section",
                description: "The section to list.",
                required: false,
                kind: Kind::Section,
            },
            Arg {
                name: "page",
                description: "The page of the section, 1 without it.",
                required: false,
                kind: Kind::Page,
            },
        ],
    },
];

/// Characters an argument may have.
const LONGEST: usize = 128;

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

/// The tools as MCP lists them.
pub fn list() -> Value {
    let tools = TOOLS.iter().map(|tool| {
        json!({
            "name": tool.name,
            "title": tool.title,
            "description": tool.description,
            "inputSchema": tool.schema(),
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false,
            },
        })
    });
    tools.collect()
}

impl Tool {
    fn schema(&self) -> Value {
        let properties: Map<String, Value> = self
            .args
            .iter()
            .map(|arg| {
                let mut property = match arg.kind {
                    Kind::Text => {
                        json!({ "type": "string", "minLength": 1, "maxLength": LONGEST })
                    }
                    Kind::Direction => json!({ "type": "string", "enum": ["callers", "callees"] }),
                    Kind::Section => {
                        json!({ "type": "string", "enum": diff::SECTIONS.map(|(id, ..)| id) })
                    }
                    Kind::Page => json!({ "type": "integer", "minimum": 1 }),
                };
                property["description"] = arg.description.into();
                (arg.name.to_string(), property)
            })
            .collect();
        let required = self.args.iter().filter(|arg| arg.required);
        json!({
            "type": "object",
            "properties": properties,
            "required": required.map(|arg| arg.name).collect::<Vec<_>>(),
            "additionalProperties": false,
        })
    }

    /// The arguments of a call as text, checked against the table. An empty one is not given.
    pub fn arguments(&self, given: &Map<String, Value>) -> Result<HashMap<String, String>> {
        let mut args = HashMap::new();
        for (name, value) in given {
            let Some(arg) = self.args.iter().find(|arg| arg.name == name) else {
                bail!("`{}` has no argument `{name:.40}`", self.name);
            };
            let text = match value {
                Value::Null => String::new(),
                Value::String(text) => text.trim().to_string(),
                Value::Number(number) => number.to_string(),
                _ => bail!("`{name}` is not text"),
            };
            if text.chars().count() > LONGEST {
                bail!("`{name}` has more than {LONGEST} characters");
            }
            if text.chars().any(char::is_control) {
                bail!("`{name}` has control characters");
            }
            if matches!(arg.kind, Kind::Direction) && !["", "callers", "callees"].contains(&&*text)
            {
                bail!("`{name}` is callers or callees");
            }
            if !text.is_empty() {
                args.insert(name.clone(), text);
            }
        }
        let missing = |arg: &&Arg| arg.required && !args.contains_key(arg.name);
        if let Some(arg) = self.args.iter().find(missing) {
            bail!("`{}` needs `{}`", self.name, arg.name);
        }
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Context;

    use super::*;
    use crate::graph::sha256;
    use crate::tests::Sandbox;

    /// What a model reads about the tools changes only on purpose: whoever changes the table
    /// changes this sum. `jq -cjS .result.tools | shasum -a 256` gives it for a live server.
    #[test]
    fn the_list_of_tools_is_the_known_one() -> Result<()> {
        assert_eq!(
            sha256(&serde_json::to_vec(&list())?),
            "9de58fbb822bb3f2c7b6b81450ae8192314c8db434b53c5995e2f6b13156c28a"
        );
        Ok(())
    }

    #[test]
    fn a_tool_is_described_in_full() -> Result<()> {
        let list = list();
        assert_eq!(list.as_array().context("a list")?.len(), 13);
        let diff = list
            .as_array()
            .and_then(|l| l.iter().find(|t| t["name"] == "diff"))
            .context("diff")?;
        assert_eq!(
            *diff,
            json!({
                "name": "diff",
                "title": "Compare two versions",
                "description": "Changes between two versions: WIT, SDK, events, packets, config, commands, registries. Without a section it returns the counts per section.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "from": {
                            "type": "string", "minLength": 1, "maxLength": 128,
                            "description": "The older version, as listed by refs.",
                        },
                        "to": {
                            "type": "string", "minLength": 1, "maxLength": 128,
                            "description": "The newer version, as listed by refs.",
                        },
                        "section": {
                            "type": "string",
                            "enum": ["wit", "sdk", "events", "packets", "config", "commands", "registries", "data"],
                            "description": "The section to list.",
                        },
                        "page": {
                            "type": "integer", "minimum": 1,
                            "description": "The page of the section, 1 without it.",
                        },
                    },
                    "required": ["from", "to"],
                    "additionalProperties": false,
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false,
                },
            })
        );
        Ok(())
    }

    #[test]
    fn arguments_are_checked() -> Result<()> {
        let call = |tool: &str, given: Value| -> Result<HashMap<String, String>> {
            let given = given.as_object().context("an object")?;
            find(tool).context("a tool")?.arguments(given)
        };
        let text = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            let pairs = pairs.iter();
            pairs
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect()
        };
        // A number is a packet id or a page. Clients fill in what they leave open.
        for (tool, given, args) in [
            ("refs", json!({}), text(&[])),
            ("packet", json!({"query": 64}), text(&[("query", "64")])),
            (
                "card",
                json!({"query": " time ", "ref": ""}),
                text(&[("query", "time")]),
            ),
            (
                "card",
                json!({"query": "ż".repeat(128), "ref": null}),
                text(&[("query", &"ż".repeat(128))]),
            ),
            (
                "diff",
                json!({"from": "a", "to": "b", "section": "wit", "page": 2}),
                text(&[
                    ("from", "a"),
                    ("to", "b"),
                    ("section", "wit"),
                    ("page", "2"),
                ]),
            ),
        ] {
            assert_eq!(call(tool, given)?, args);
        }
        for (tool, given, error) in [
            ("card", json!({}), "`card` needs `query`"),
            ("card", json!({"query": " "}), "`card` needs `query`"),
            ("diff", json!({"from": "a"}), "`diff` needs `to`"),
            ("card", json!({"query": ["a"]}), "`query` is not text"),
            (
                "card",
                json!({"query": "a".repeat(129)}),
                "`query` has more than 128 characters",
            ),
            (
                "card",
                json!({"query": "a\u{1b}[2J"}),
                "`query` has control characters",
            ),
            (
                "card",
                json!({"query": "a", "limit": 5}),
                "`card` has no argument `limit`",
            ),
            (
                "refs",
                json!({"ref": "master"}),
                "`refs` has no argument `ref`",
            ),
        ] {
            let refused = call(tool, given.clone()).err().context(given)?;
            assert_eq!(refused.to_string(), error);
        }
        Ok(())
    }

    #[test]
    fn the_command_line_has_every_tool() -> Result<()> {
        let sandbox = Sandbox::new()?;
        sandbox.git(&["tag", "1.0.0"])?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        // `calls` needs a compiled core and has its own tests.
        for tool in TOOLS.iter().filter(|tool| tool.name != "calls") {
            let mut line = vec![tool.name];
            for arg in tool.args.iter().filter(|a| a.required) {
                line.push(if arg.name == "query" { "time" } else { "1.0.0" });
            }
            line.extend(["--data", "../data", "--no-docs"]);
            assert!(!sandbox.run("elsewhere", &line)?.is_empty());
            let empty: Vec<&str> = line
                .iter()
                .map(|a| if *a == "time" { "" } else { *a })
                .collect();
            if empty != line {
                let error = sandbox.fail("elsewhere", &empty)?;
                assert_eq!(error, format!("`{}` needs `query`", tool.name));
            }
        }
        // An option that would do nothing is an error.
        for line in [
            &["refs", "--ref", "1.0.0"][..],
            &["diff", "1.0.0", "1.0.0", "--ref", "1.0.0"],
            &["mcp", "--ref", "1.0.0"],
            &["fetch", "--data", "../data"],
            &["index", "--commit", "HEAD", "--no-docs"],
            &["update", "../data", "--no-docs"],
            &["verify-data", "../data", "--data", "../data"],
        ] {
            let error = sandbox.fail("pumpkin", line)?;
            assert!(error.contains("unexpected argument"), "{line:?}: {error}");
        }
        Ok(())
    }
}
