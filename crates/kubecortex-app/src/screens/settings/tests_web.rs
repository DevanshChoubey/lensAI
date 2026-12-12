//! Settings > Updates (Wave 36, rule F7). Expected words are the mock's
//! (`design/mock/index.html`: `SET_PANES.updates`, read 2026-12-09); what the controls ask is the
//! action the app turns into an API call. Settings > Git hosts was removed on 2026-12-12.

use super::tests::{H, data, disabled, open, shown};
use super::{Action, Pane};
use egui_kittest::kittest::Queryable;
use kubecortex_api::{UpdateFailure, UpdateOutcome};
use kubecortex_core::UpdateCheck;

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
fn the_settings_nav_has_no_git_hosts_pane() {
    // provenance: owner decision 2026-12-12 (no pull-request flow, so no Git host token) and the
    // mock's `SET_PANES`, read 2026-12-12: Updates is listed, Git hosts is not.
    let h = open(Pane::Updates, data());
    assert!(shown(&h, "Updates"));
    assert!(!shown(&h, "Git hosts"));
    assert!(!shown(&h, "Paste a token"));
    assert!(!Pane::ALL.iter().any(|pane| pane.title() == "Git hosts"));
}
