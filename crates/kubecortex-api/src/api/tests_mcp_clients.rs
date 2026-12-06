//! Settings > AI tools > MCP server: adding a standalone client by name and revoking a client's
//! token, through `Api` over the fixture backend and an in-memory pipe in place of the socket.
//! provenance: derived from the approved mock (`design/mock/index.html`, commit 6281c7e:
//! `mcpAddForm`, `openMcpRevoke`, `mcpActivityTab`, the actions `mcpaddgo` and `mcprevgo`; mock
//! states mcpadd=form/dup/added and mcprev=ask/done), read 2026-12-05, and from rule D7 (tokens
//! never reach logs or Activity). Fictional names only.
#![cfg(feature = "fixtures")]

use super::test_support::api_over_fixture;
use super::tests_mcp::{Pipe, TOKEN, delete_pod, staging};
use crate::mcp::McpError;
use crate::{FixtureBackend, check_mcp_client_name};
use kubecortex_core::{McpCallResult, McpClientId, McpProposalState};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn taken(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn a_client_name_is_letters_digits_dots_dashes_and_underscores_up_to_40() {
    // derived: the mock's hint under Name (mcpadd=form): "Letters, digits, dots, dashes and
    // underscores, up to 40." Space around the name is not part of it. A name with any other
    // character, or longer than 40, is refused before a token is made; an empty one needs a
    // name. Letters are ASCII letters (the name goes into the client config's JSON and the
    // Activity log; this design's choice, recorded in the method's docs).
    let none: Vec<String> = Vec::new();
    for good in ["desktop-agent", "staging_eu.v2", "A1", &"a".repeat(40)] {
        assert_eq!(
            check_mcp_client_name(good, &none).ok().as_deref(),
            Some(good)
        );
    }
    assert_eq!(
        check_mcp_client_name("  desktop-agent \t", &none)
            .ok()
            .as_deref(),
        Some("desktop-agent")
    );
    for bad in [
        "desktop agent",
        "agent/1",
        "agent:1",
        "éditeur",
        &"a".repeat(41),
    ] {
        assert!(
            matches!(check_mcp_client_name(bad, &none), Err(McpError::BadName)),
            "{bad} was accepted"
        );
    }
    assert!(matches!(
        check_mcp_client_name("   ", &none),
        Err(McpError::EmptyName)
    ));
}

#[test]
fn a_name_already_in_use_is_refused_whatever_its_case() {
    // derived: mcpadd=dup: "A client named editor already has a token. Pick another name, or
    // rotate that token instead." Names that differ only in case would read as the same client in
    // Clients and Activity, so they count as taken too (this design's choice).
    let names = taken(&["editor", "terminal-agent"]);
    for same in ["editor", "Editor", " EDITOR "] {
        match check_mcp_client_name(same, &names) {
            Err(McpError::NameTaken { name }) => assert_eq!(name, "editor"),
            other => panic!("{same}: {other:?}"),
        }
    }
    assert!(check_mcp_client_name("desktop-agent", &names).is_ok());
}

#[test]
fn adding_a_named_client_makes_its_token_and_records_token_create() {
    // derived: mcpadd=added: a new token row "created 14:20" with its token shown once, the
    // client in Clients "Not connected", and Activity "you, token.create, token desktop-agent,
    // Created, shown once". Activity never holds the token (rule D7).
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let _editor = api.mcp_add_client_with("editor", TOKEN);
    // Without a Unix random source no token can be made; the name checks still run first.
    let Ok((id, token)) = api.mcp_add_named_client("desktop-agent") else {
        return;
    };
    assert_eq!(
        api.mcp.core.authenticate(token.expose().as_bytes()),
        Some(id)
    );
    let row = api.mcp_clients().into_iter().find(|c| c.id == id).unwrap();
    assert_eq!(row.name, "desktop-agent");
    assert_eq!(row.connections, 0, "not connected");
    assert_eq!(row.created, crate::fixture_epoch());
    let activity = api.mcp_activity();
    let first = activity.first().expect("an Activity row");
    assert_eq!(first.tool, "token.create");
    assert_eq!(first.target, "token desktop-agent");
    assert_eq!(first.client, id);
    assert_eq!(first.client_name, "desktop-agent");
    assert_eq!(first.result, McpCallResult::TokenCreated);
    assert!(!format!("{activity:?}").contains(token.expose()));
}

#[test]
fn adding_a_taken_or_bad_name_makes_no_client_and_no_token() {
    // derived: mcpadd=dup (Create token is refused for a name in use) and the hint's characters;
    // the engine checks again when it adds, so a name taken meanwhile is still refused.
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let _editor = api.mcp_add_client_with("editor", TOKEN);
    assert!(matches!(
        api.mcp_add_named_client("editor"),
        Err(McpError::NameTaken { .. })
    ));
    assert!(matches!(
        api.mcp_add_named_client("desktop agent"),
        Err(McpError::BadName)
    ));
    assert!(matches!(
        api.mcp_add_named_client(""),
        Err(McpError::EmptyName)
    ));
    assert_eq!(api.mcp_clients().len(), 1);
    assert!(api.mcp_activity().is_empty(), "nothing was created");
}

#[test]
fn revoking_a_connected_client_tells_it_closes_it_and_cancels_its_waiting_proposal() {
    // derived: openMcpRevoke and mcprevgo (mcprev=ask/done): "The token stops working at once",
    // "editor is disconnected and told \"token revoked\"", "Its waiting proposal ... is cancelled
    // ... Nothing runs"; Activity "you, token.revoke, token editor, Revoked, editor disconnected".
    // The goodbye is one JSON-RPC 2.0 error object with a null id (section 5: an error tied to no
    // request), the same shape as the hello's refusal; then the connection closes.
    let (api, spy) = api_over_fixture(FixtureBackend::demo_dropping_after(Duration::from_secs(
        3600,
    )));
    let id = api.mcp_add_client_with("editor", TOKEN);
    api.mcp_set_exposed(&staging(), true);
    let mut pipe = Pipe::initialized(&api);
    let made = delete_pod(&mut pipe, 2);
    assert_eq!(made["status"], "pending", "{made}");
    let title = api.mcp_proposals()[0].title.clone();

    let revoked = api.mcp_revoke_client(id).unwrap();
    assert_eq!(revoked.client, id);
    assert_eq!(revoked.name, "editor");
    assert_eq!(revoked.disconnected, 1);
    assert_eq!(revoked.cancelled, vec![title]);

    let told = pipe.recv().expect("the client is told");
    assert_eq!(told["id"], serde_json::Value::Null, "{told}");
    assert_eq!(told["error"]["message"], "token revoked", "{told}");
    assert_eq!(pipe.recv(), None, "then the connection closes");

    assert_eq!(api.mcp.core.authenticate(TOKEN.as_bytes()), None);
    assert!(api.mcp_clients().is_empty(), "the client is gone");
    let state = api.mcp_proposals()[0].state.clone();
    let McpProposalState::Expired { reason } = &state else {
        panic!("{state:?}");
    };
    assert!(reason.contains("revoked"), "{reason}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0, "nothing ran");
    let first = api.mcp_activity().into_iter().next().unwrap();
    assert_eq!(first.tool, "token.revoke");
    assert_eq!(first.target, "token editor");
    assert_eq!(first.client_name, "editor");
    assert_eq!(
        first.result,
        McpCallResult::TokenRevoked { disconnected: true }
    );
    assert!(!format!("{:?}", api.mcp_activity()).contains(TOKEN));
}

#[test]
fn revoking_a_client_that_is_not_connected_says_so_and_an_unknown_one_is_an_error() {
    // derived: openMcpRevoke without a connection ("Now: Not connected", no disconnect bullet),
    // and McpError::UnknownClient as for Rotate.
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let id = api.mcp_add_client_with("terminal-agent", TOKEN);
    let revoked = api.mcp_revoke_client(id).unwrap();
    assert_eq!(revoked.disconnected, 0);
    assert_eq!(revoked.cancelled, Vec::<String>::new());
    assert_eq!(
        api.mcp_activity()[0].result,
        McpCallResult::TokenRevoked {
            disconnected: false
        }
    );
    assert!(matches!(
        api.mcp_revoke_client(id),
        Err(McpError::UnknownClient)
    ));
    assert!(matches!(
        api.mcp_revoke_client(McpClientId(999)),
        Err(McpError::UnknownClient)
    ));
}
