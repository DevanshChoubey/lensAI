//! `kubecortex-mcp-bridge`: the stdio side of the KubeCortex AI MCP server. An MCP client spawns it with
//! `--socket PATH` and the token in `KUBECORTEX_MCP_TOKEN` (or `--token-file PATH`, mode 0600); it
//! connects to the running app and copies MCP messages both ways. It never listens and never
//! uses the network.

use kubecortex_api::mcp_bridge::{BridgeArgs, TOKEN_ENV, run, token};
use std::process::ExitCode;

#[expect(
    clippy::print_stderr,
    reason = "a command-line tool says why it stopped on stderr; the token is never in the text"
)]
fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let result = BridgeArgs::parse(&argv).and_then(|args| {
        let secret = token(
            kubecortex_capability::renamed_env::var(TOKEN_ENV),
            args.token_file.as_deref(),
        )?;
        run(&args, &secret, std::io::stdin(), std::io::stdout().lock())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kubecortex-mcp-bridge: {e}");
            ExitCode::FAILURE
        }
    }
}
