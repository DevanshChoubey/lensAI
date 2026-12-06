//! `[[ai_cli_tools]]` in `settings.toml` (decision P7): the user's own AI command-line tools for
//! "Ask in your AI CLI", in the order the user added them. Each has a name and its command line
//! as a list (program, then arguments), run without a shell.
//!
//! ```toml
//! [[ai_cli_tools]]
//! name = "my-ai-cli"
//! command = ["my-ai-cli", "--flag", "{prompt}"]
//! ```

use kubecortex_core::{AiCliTool, SettingsIssue};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, value};

/// The array's name.
pub(super) const KEY: &str = "ai_cli_tools";

/// Every entry with a name and a non-empty command of strings; anything else is an issue and is
/// left out.
pub(super) fn read(doc: &DocumentMut, issues: &mut Vec<SettingsIssue>) -> Vec<AiCliTool> {
    let Some(found) = doc.get(KEY) else {
        return Vec::new();
    };
    let Some(tables) = found.as_array_of_tables() else {
        super::unknown(issues, KEY, "", found);
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, table) in tables.iter().enumerate() {
        match tool(table) {
            Some(tool) => out.push(tool),
            None => super::unknown(issues, KEY, &index.to_string(), &Item::Table(table.clone())),
        }
    }
    out
}

fn tool(table: &Table) -> Option<AiCliTool> {
    let name = table.get("name")?.as_str()?.trim().to_owned();
    let command: Option<Vec<String>> = table
        .get("command")?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect();
    let command = command?;
    (!name.is_empty() && !command.is_empty()).then_some(AiCliTool { name, command })
}

/// Writes the list when it changed; an empty list removes the key.
pub(super) fn write(doc: &mut DocumentMut, old: &[AiCliTool], new: &[AiCliTool]) {
    if old == new {
        return;
    }
    if new.is_empty() {
        doc.remove(KEY);
        return;
    }
    let mut tables = ArrayOfTables::new();
    for tool in new {
        let mut table = Table::new();
        table.insert("name", value(tool.name.as_str()));
        let command: Array = tool.command.iter().map(String::as_str).collect();
        table.insert("command", value(command));
        tables.push(table);
    }
    doc.insert(KEY, Item::ArrayOfTables(tables));
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the format in this module's doc and the mock's CLI tools pane
    //! (`design/mock/index.html`, cli-01-settings: the user's commands are kept as settings).
    use crate::SettingsStore;
    use kubecortex_core::{AiCliTool, SettingsIssue};

    fn tool(name: &str, command: &[&str]) -> AiCliTool {
        AiCliTool {
            name: name.to_owned(),
            command: command.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn tools_are_there_again_after_a_restart_in_order_and_gone_once_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let set = |tools: Vec<AiCliTool>| {
            SettingsStore::open(&path)
                .update(|s| s.ai_cli_tools = tools)
                .unwrap();
            SettingsStore::open(&path).settings().ai_cli_tools
        };
        let two = vec![
            tool("my-ai-cli", &["my-ai-cli", "--flag", "{prompt}"]),
            tool("other-ai-cli", &["other-ai-cli", "chat", "{prompt}"]),
        ];
        assert_eq!(set(two.clone()), two);
        assert_eq!(set(Vec::new()), Vec::<AiCliTool>::new());
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("ai_cli_tools")
        );
    }

    #[test]
    fn an_entry_without_a_command_is_reported_and_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[[ai_cli_tools]]\nname = \"my-ai-cli\"\ncommand = [\"my-ai-cli\"]\n\n\
             [[ai_cli_tools]]\nname = \"broken\"\ncommand = []\n",
        )
        .unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(
            store.settings().ai_cli_tools,
            vec![tool("my-ai-cli", &["my-ai-cli"])]
        );
        let keys: Vec<String> = store
            .issues()
            .into_iter()
            .map(|issue| match issue {
                SettingsIssue::UnknownValue { key, .. } => key,
                SettingsIssue::Unreadable { reason } => reason,
            })
            .collect();
        assert_eq!(keys, ["ai_cli_tools.1"]);
    }
}
