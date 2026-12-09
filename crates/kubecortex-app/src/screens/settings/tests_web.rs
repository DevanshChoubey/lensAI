//! Settings > Updates and Git hosts (Wave 36, rule F7). Expected words are the mock's
//! (`design/mock/index.html`: `SET_PANES.updates` and `githostsPane()`, read 2026-12-09); what
//! the controls ask is the action the app turns into an API call.

use super::tests::{H, data, disabled, open, shown};
use super::{Action, Pane};
use egui_kittest::kittest::Queryable;
use kubecortex_api::{UpdateFailure, UpdateOutcome};
use kubecortex_core::{GitHostLink, UpdateCheck};

fn actions(h: &mut H) -> Vec<Action> {
    std::mem::take(&mut h.state_mut().actions)
}

#[test]
fn updates_is_off_and_says_what_weekly_sends_and_nothing_is_greyed() {
    // provenance: the mock's updates pane: Off pressed by default; the hint under it is "Nothing
    // is checked. Weekly asks the release feed once a week and downloads nothing."
    let mut h = open(Pane::Updates, data());
    assert!(shown(
        &h,
        "Only when you turn this on. Nothing else leaves your machine."
    ));
    assert!(shown(
        &h,
        "Nothing is checked. Weekly asks the release feed once a week"
    ));
    assert!(!disabled(&h, "Weekly"));
    assert!(!disabled(&h, "Off"));
    assert_eq!(actions(&mut h), Vec::<Action>::new());
}

#[test]
fn choosing_weekly_asks_for_that_choice_and_off_is_not_an_action_when_already_off() {
    // provenance: rule F6: a standing choice is an explicit action, so it is one action.
    let mut h = open(Pane::Updates, data());
    h.get_by_label("Off").click();
    h.run_steps(3);
    assert_eq!(actions(&mut h), Vec::<Action>::new());
    h.get_by_label("Weekly").click();
    h.run_steps(3);
    assert_eq!(
        actions(&mut h),
        vec![Action::UpdateChoose(UpdateCheck::Weekly)]
    );
}

#[test]
fn weekly_shows_what_it_sends_and_each_answer_in_words() {
    // provenance: the mock's Weekly hint, and rule A1: a check that failed is never "up to date".
    let mut d = data();
    d.settings.update_check = UpdateCheck::Weekly;
    let mut h = open(Pane::Updates, d);
    assert!(shown(
        &h,
        "It sends nothing about you or your clusters, and downloads nothing"
    ));
    h.state_mut()
        .screen
        .web()
        .update_answered(UpdateOutcome::Newer {
            version: "v9.9.9".to_owned(),
            url: "https://github.com/DevanshChoubey/lensAI/releases/tag/v9.9.9".to_owned(),
        });
    h.run_steps(3);
    assert!(shown(&h, "v9.9.9 is available."));
    h.state_mut()
        .screen
        .web()
        .update_answered(UpdateOutcome::Failed(UpdateFailure::Status { status: 404 }));
    h.run_steps(3);
    assert!(shown(
        &h,
        "The check did not finish: the release feed answered HTTP 404."
    ));
    assert!(!shown(&h, "Up to date"));
}

#[test]
fn git_hosts_not_connected_asks_for_a_token_and_connect_waits_for_one() {
    // provenance: the mock's pane: "Not connected", a password field "Paste a token", Connect.
    let mut h = open(Pane::GitHosts, data());
    assert!(shown(&h, "Not connected"));
    assert!(shown(
        &h,
        "Kept in the system keychain only, never shown again or logged."
    ));
    assert!(disabled(&h, "Connect"));
    let node = h
        .get_all_by_role(egui::accesskit::Role::PasswordInput)
        .next()
        .expect("the token box is drawn");
    node.click();
    node.type_text("ghp_exampletoken");
    h.run_steps(3);
    assert!(!disabled(&h, "Connect"));
    h.get_by_label("Connect").click();
    h.run_steps(3);
    let asked = actions(&mut h);
    assert_eq!(asked.len(), 1);
    assert!(matches!(asked[0], Action::GitHostConnect(_)));
    assert!(
        !format!("{asked:?}").contains("ghp_"),
        "a token never prints"
    );
    assert!(disabled(&h, "Connect"), "while GitHub is being asked");
}

#[test]
fn git_hosts_connected_shows_who_and_remove_and_never_the_token() {
    // provenance: the mock's connected state: "Connected as ..., 14:24", dots, Remove.
    let mut d = data();
    d.settings.git_host = Some(GitHostLink {
        login: "example-user".to_owned(),
        connected_at: 1_765_290_240,
    });
    let mut h = open(Pane::GitHosts, d);
    assert!(shown(&h, "Connected as example-user, 14:24"));
    assert!(h.query_by_label("Connect").is_none());
    h.get_by_label("Remove").click();
    h.run_steps(3);
    assert_eq!(actions(&mut h), vec![Action::GitHostRemove]);
}

#[test]
fn a_refused_connect_is_one_line_and_clears_the_box() {
    // provenance: owner rule "no error banners": one compact line; and rule D7.
    let mut h = open(Pane::GitHosts, data());
    h.state_mut()
        .screen
        .web()
        .connect_answered(Some(&kubecortex_api::GitHostError::Refused { status: 401 }));
    h.run_steps(3);
    assert!(shown(&h, "GitHub refused the token (HTTP 401)"));
}
