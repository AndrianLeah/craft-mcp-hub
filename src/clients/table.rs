//! The AI clients the hub knows by itself.

use super::formats::{Format, Shape};
use super::{locations, Client, Found, Kind, Location};

pub const CLAUDE_CODE: &str = "claude-code";

/// The clients the hub knows by itself. Each one's settings file, the key of its servers, the
/// shape of an entry and whether it needs a restart come from the page cited next to it. A new one is
/// an entry here, a function in `locations`, and its line in TECHNICAL.md's table.
pub(super) static BUILT_IN: [Client; 12] = [
    Client {
        id: CLAUDE_CODE,
        name: "Claude Code",
        kind: Kind::ClaudeCode,
        file: Location::Known(locations::claude_config_file),
        found: Found::Folder,
        needs_restart: false,
        says: &["claude code"],
        color: [0x7C, 0x5C, 0xE0],
    },
    Client {
        id: "claude-desktop",
        name: "Claude Desktop",
        kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Plain },
        file: Location::Known(locations::claude_desktop_file),
        found: Found::Folder,
        needs_restart: true,
        // It is "claude-ai"; its agent sessions are "local-agent-mode-<server>".
        says: &["claude", "local agent mode"],
        color: [0xD0, 0x4A, 0x8E],
    },
    Client {
        id: "cursor",
        name: "Cursor",
        kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Typed },
        file: Location::Known(locations::cursor_file),
        found: Found::Folder,
        needs_restart: false,
        // "cursor-vscode".
        says: &["cursor"],
        color: [0x5B, 0x6B, 0x86],
    },
    Client {
        id: "vscode",
        name: "VS Code",
        // VS Code reads mcp.json as JSON with comments (extensions/configuration-editing).
        kind: Kind::File { format: Format::Jsonc, key: "servers", shape: Shape::Typed },
        file: Location::Known(locations::vscode_file),
        found: Found::Folder,
        needs_restart: false,
        says: &["visual studio code", "vscode"],
        color: [0x1E, 0x9B, 0xD7],
    },
    Client {
        id: "codex",
        name: "Codex",
        kind: Kind::File { format: Format::Toml, key: "mcp_servers", shape: Shape::Plain },
        file: Location::Known(locations::codex_file),
        found: Found::Folder,
        needs_restart: true,
        says: &["codex"],
        color: [0x3E, 0x6F, 0xE0],
    },
    // Devin Desktop is the new name of Windsurf (https://docs.devin.ai/desktop/devin-desktop-faq),
    // and it reads the same user file as Devin CLI: https://docs.devin.ai/desktop/cascade/mcp and
    // https://docs.devin.ai/cli/extensibility/mcp/configuration.md (the Windows path). Neither says
    // whether a running app picks up a new server, so it is told to restart.
    Client {
        id: "devin",
        name: "Devin (Windsurf)",
        kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Plain },
        file: Location::Known(locations::devin_file),
        found: Found::Folder,
        needs_restart: true,
        says: &["devin", "windsurf"],
        color: [0x9B, 0x4D, 0xB8],
    },
    // https://geminicli.com/docs/reference/configuration and
    // https://github.com/google-gemini/gemini-cli/blob/main/docs/tools/mcp-server.md: servers are
    // found when the CLI starts. Antigravity uses ~/.gemini too, so only the file says Gemini CLI.
    Client {
        id: "gemini-cli",
        name: "Gemini CLI",
        // Gemini CLI strips comments from settings.json (packages/cli/src/config/settings.ts).
        kind: Kind::File { format: Format::Jsonc, key: "mcpServers", shape: Shape::Plain },
        file: Location::Known(locations::gemini_file),
        found: Found::File,
        needs_restart: false,
        says: &["gemini"],
        color: [0x4A, 0x5F, 0xC8],
    },
    // https://antigravity.google/docs/mcp: one file for the IDE and the CLI, whose `/mcp` has to
    // reload it.
    Client {
        id: "antigravity",
        name: "Antigravity",
        kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Plain },
        file: Location::Known(locations::antigravity_file),
        found: Found::Folder,
        needs_restart: true,
        says: &["antigravity"],
        color: [0xB8, 0x5C, 0xA6],
    },
    // https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers, and
    // COPILOT_HOME from https://docs.github.com/en/copilot/how-tos/use-copilot-agents/use-copilot-cli
    Client {
        id: "copilot-cli",
        name: "GitHub Copilot CLI",
        kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Copilot },
        file: Location::Known(locations::copilot_file),
        found: Found::Folder,
        needs_restart: false,
        says: &["copilot"],
        color: [0x6A, 0x5A, 0xC9],
    },
    // https://kiro.dev/docs/mcp/configuration: "Changes to MCP configuration apply automatically
    // when you save the file."
    Client {
        id: "kiro",
        name: "Kiro",
        kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Plain },
        file: Location::Known(locations::kiro_file),
        found: Found::Folder,
        needs_restart: false,
        says: &["kiro"],
        color: [0x8E, 0x6C, 0xD8],
    },
    // https://lmstudio.ai/docs/app/mcp ("follows Cursor's mcp.json notation"); where the file is
    // and that it is loaded when saved: https://lmstudio.ai/blog/lmstudio-v0.3.17
    Client {
        id: "lm-studio",
        name: "LM Studio",
        kind: Kind::File { format: Format::Json, key: "mcpServers", shape: Shape::Plain },
        file: Location::Known(locations::lm_studio_file),
        found: Found::Folder,
        needs_restart: false,
        says: &["lm studio", "lmstudio"],
        color: [0x5E, 0x7F, 0xB0],
    },
    // https://zed.dev/docs/ai/mcp: `context_servers` in the settings file, which Zed starts with
    // comments (assets/settings/initial_user_settings.json in its repository).
    Client {
        id: "zed",
        name: "Zed",
        kind: Kind::File { format: Format::Jsonc, key: "context_servers", shape: Shape::Plain },
        file: Location::Known(locations::zed_file),
        found: Found::Folder,
        needs_restart: false,
        says: &["zed"],
        color: [0x2F, 0x5D, 0xB8],
    },
];

#[cfg(test)]
mod tests {
    use super::super::formats::tests::bridge;
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;
    use std::path::PathBuf;

    fn written(id: &str) -> (Format, &'static str, Shape) {
        match BUILT_IN.iter().find(|client| client.id == id).map(|client| &client.kind) {
            Some(Kind::File { format, key, shape }) => (*format, key, *shape),
            _ => panic!("{id} is not a built-in client with a settings file"),
        }
    }

    #[test]
    fn each_client_gets_the_entry_its_docs_show() {
        assert_eq!(written("claude-desktop"), (Format::Json, "mcpServers", Shape::Plain));
        assert_eq!(written("cursor"), (Format::Json, "mcpServers", Shape::Typed));
        // VS Code and Gemini CLI read their files with comments, and keep them.
        assert_eq!(written("vscode"), (Format::Jsonc, "servers", Shape::Typed));
        assert_eq!(written("devin"), (Format::Json, "mcpServers", Shape::Plain));
        assert_eq!(written("gemini-cli"), (Format::Jsonc, "mcpServers", Shape::Plain));
        assert_eq!(written("antigravity"), (Format::Json, "mcpServers", Shape::Plain));
        assert_eq!(written("copilot-cli"), (Format::Json, "mcpServers", Shape::Copilot));
        assert_eq!(written("kiro"), (Format::Json, "mcpServers", Shape::Plain));
        assert_eq!(written("lm-studio"), (Format::Json, "mcpServers", Shape::Plain));
        assert_eq!(written("zed"), (Format::Jsonc, "context_servers", Shape::Plain));
        assert_eq!(written("codex"), (Format::Toml, "mcp_servers", Shape::Plain));

        let (command, args) = ("/opt/crafthub/crafthub", ["connect", "figcraft"]);
        assert_eq!(bridge("figcraft").entry(Shape::Plain), json!({ "command": command, "args": args }));
        assert_eq!(bridge("figcraft").entry(Shape::Typed), json!({ "type": "stdio", "command": command, "args": args }));
        assert_eq!(bridge("figcraft").entry(Shape::Copilot), json!({ "type": "local", "command": command, "args": args, "tools": ["*"] }));
        assert_eq!(bridge("figcraft").entry(Shape::ClaudeCode), json!({ "type": "stdio", "command": command, "args": args, "env": {} }));
    }

    #[test]
    fn each_client_has_words_and_a_colour_of_its_own() {
        for client in &BUILT_IN {
            assert!(!client.says.is_empty(), "{}: its chats would be nobody's", client.id);
            for words in client.says {
                assert_eq!(super::super::identify(words, []), Some(client.id), "{words}");
            }
        }
        let colours: HashSet<[u8; 3]> = BUILT_IN.iter().map(|client| client.color).chain([super::super::UNKNOWN_COLOR]).collect();
        assert_eq!(colours.len(), BUILT_IN.len() + 1);
    }

    #[test]
    fn each_client_is_in_the_documents() {
        const TECHNICAL: &str = include_str!("../../TECHNICAL.md");
        let missing: Vec<&str> =
            BUILT_IN.iter().filter(|client| !TECHNICAL.contains(&format!("\n| {} | `{}` |", client.name, client.id))).map(|client| client.id).collect();
        assert_eq!(missing, Vec::<&str>::new(), "not in TECHNICAL.md's table of clients");
    }

    #[test]
    fn built_in_clients_have_distinct_ids_and_files() {
        let ids: HashSet<&str> = BUILT_IN.iter().map(|client| client.id).collect();
        assert_eq!(ids.len(), BUILT_IN.len());
        assert!(BUILT_IN.iter().all(|client| crate::config::valid_id(client.id)));
        let files: HashSet<PathBuf> = BUILT_IN.iter().map(Client::settings_file).collect();
        assert_eq!(files.len(), BUILT_IN.len());
    }

    /// Registers an app in `before` as the built-in client `id` would, checks that every server
    /// already there is kept as it was, and that taking the app out gives back the file as it was.
    fn register_in(id: &str, before: &str) -> String {
        let (format, key, shape) = written(id);
        let read = |text: &str| format.read(text, key).expect("the file reads");
        let after = format.set(before, key, &bridge("figcraft"), shape).unwrap();
        let (old, new) = (read(before), read(&after));
        assert!(!old.is_empty());
        for (name, server) in &old {
            assert_eq!(new.get(name), Some(server), "{id}: {name} changed");
        }
        assert_eq!(new["figcraft"], bridge("figcraft").entry(shape));
        assert_eq!(format.remove(&after, key, "figcraft").unwrap(), before, "{id}: taking the app out again");
        after
    }

    #[test]
    fn gemini_cli_keeps_its_other_settings() {
        let before = r#"{
  "security": {
    "auth": {
      "selectedType": "oauth-personal"
    }
  },
  "mcpServers": {
    "github": {
      "command": "npx",
      "args": [
        "-y",
        "@modelcontextprotocol/server-github"
      ],
      "env": {
        "GITHUB_TOKEN": "$GITHUB_TOKEN"
      },
      "trust": false
    }
  },
  "ui": {
    "theme": "GitHub"
  }
}
"#;
        let after = register_in("gemini-cli", before);
        assert!(after.find("\"security\"").unwrap() < after.find("\"mcpServers\"").unwrap());
        assert!(after.find("\"mcpServers\"").unwrap() < after.find("\"ui\"").unwrap());
    }

    #[test]
    fn copilot_cli_gets_a_local_server_with_all_its_tools() {
        let before = r#"{
  "mcpServers": {
    "playwright": {
      "type": "local",
      "command": "npx",
      "args": [
        "@playwright/mcp@latest"
      ],
      "env": {},
      "tools": [
        "*"
      ]
    }
  }
}
"#;
        let after = register_in("copilot-cli", before);
        assert!(after.contains("\"figcraft\": {\n      \"type\": \"local\""));
    }

    #[test]
    fn other_clients_keep_their_servers_and_remote_ones() {
        // A remote server, as LM Studio's docs show one.
        let remote = r#"{
  "mcpServers": {
    "hf-mcp-server": {
      "url": "https://huggingface.co/mcp",
      "headers": {
        "Authorization": "Bearer <YOUR_HF_TOKEN>"
      }
    }
  }
}
"#;
        // A local one with the fields Kiro, Devin and Antigravity add to theirs.
        let local = "{\n\t\"mcpServers\": {\n\t\t\"fetch\": {\n\t\t\t\"command\": \"uvx\",\n\t\t\t\"args\": [\n\t\t\t\t\"mcp-server-fetch\"\n\t\t\t],\n\t\t\t\"disabled\": false,\n\t\t\t\"autoApprove\": []\n\t\t}\n\t}\n}\n";
        for id in ["lm-studio", "kiro", "devin", "antigravity"] {
            register_in(id, remote);
            let after = register_in(id, local);
            assert!(after.contains("\n\t\t\"figcraft\": {\n\t\t\t\"command\""), "{id} keeps the tabs");
        }
    }

    const ZED_SETTINGS: &str = r#"// Zed settings
//
// For information on how to configure Zed, see the Zed
// documentation: https://zed.dev/docs/configuring-zed
{
  "ui_font_size": 16,
  "theme": {
    "mode": "system",
    "dark": "One Dark" // the one I like
  },
  /* my servers */
  "context_servers": {
    "github": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-github"],
      "env": {},
    },
  },
}
"#;

    #[test]
    fn zed_keeps_its_comments_and_layout() {
        let after = register_in("zed", ZED_SETTINGS);
        for kept in ["// Zed settings\n", "// the one I like", "/* my servers */", "\"args\": [\"-y\", \"@modelcontextprotocol/server-github\"],"] {
            assert!(after.contains(kept), "{kept:?} was lost:\n{after}");
        }
        // Only the new entry is new: the file before it is word for word the same.
        let start = ZED_SETTINGS.find("    },\n  },\n}").unwrap();
        assert!(after.starts_with(&ZED_SETTINGS[..start]));
        assert!(after.ends_with("}\n"));
        // Registering again changes nothing.
        let (format, key, shape) = written("zed");
        assert_eq!(format.set(&after, key, &bridge("figcraft"), shape).unwrap(), after);
    }
}
