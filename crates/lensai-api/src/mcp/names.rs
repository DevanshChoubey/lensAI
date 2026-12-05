//! The name a client is added with in Settings > AI tools > MCP server (mock `mcpAddForm`):
//! letters, digits, dots, dashes and underscores, up to [`MCP_NAME_MAX`], and not in use. The
//! settings screen checks it as the user types and the engine checks it again when it adds the
//! client, with the same function, so the two never disagree.

use super::McpError;

/// The longest client name, in characters ("up to 40").
pub const MCP_NAME_MAX: usize = 40;

/// Checks `name` for a new client against the names in use, and returns it without the space
/// around it.
///
/// Letters and digits are ASCII: the name goes into the client config's JSON, the Clients tab and
/// the Activity log, so a name that looks like another one written in other letters is refused.
/// A name that differs from one in use only in case is taken too: both would read as the same
/// client.
///
/// # Errors
///
/// [`McpError::EmptyName`] for an empty name, [`McpError::BadName`] for another character or more
/// than [`MCP_NAME_MAX`] characters, and [`McpError::NameTaken`] (with the name in use) when a
/// client already has it.
pub fn check_mcp_client_name<S: AsRef<str>>(name: &str, in_use: &[S]) -> Result<String, McpError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(McpError::EmptyName);
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    if name.chars().count() > MCP_NAME_MAX || !name.chars().all(allowed) {
        return Err(McpError::BadName);
    }
    if let Some(same) = in_use
        .iter()
        .map(AsRef::as_ref)
        .find(|used| used.eq_ignore_ascii_case(name))
    {
        return Err(McpError::NameTaken {
            name: same.to_owned(),
        });
    }
    Ok(name.to_owned())
}
