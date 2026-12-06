//! H7, D7 canary scan: fictional canary strings are planted where rule D7 says nothing may leave
//! the engine (Secret data, Secret YAML, Helm values, `ConfigMap` values, an environment value, a
//! log credential) and in the assistant's API key. Every fixture script runs against them; no
//! canary may appear in a request the fixture provider recorded, in a poll result, in a `Debug`
//! or `Display` of a plan, proposal, answer or error, or in captured `tracing` output.
//!
//! What this file can and cannot prove today. The fixture assistant reads a hand table, not the
//! fixture backend, and `log_tail` is not built (step 0, "Not built in step 0"), so a canary in
//! the backend can reach the engine only through review and confirm; the scans of requests are
//! therefore guards that bite once A7 wires real reads. The scans that bite now are: the
//! provider's echoed key fragment (a real provider echoes what it was sent), the saved API key,
//! and the masking forms. The reads that need A7 are listed in `docs/plans/wave-7.md` under
//! "H7 pending A7".
//!
//! Provenance: derived from rule D7 and the Wave 7 plan ("D7 holds by construction", "Tests"),
//! read 2026-11-29. The canaries are made up here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "clippy.toml lets tests unwrap, expect, panic and index; this binary's helpers sit outside #[test] functions, which that setting does not reach"
)]

mod assistant_common;

use assistant_common::canaries::{self, find};
use assistant_common::{Cluster, INJECTED_POD, finish, pod, rig, staging, wait};
use kubecortex_api::{
    ApiKey, AssistantInput, Confirmation, FixtureHandle, FixtureScript, LogView, ProposalReview,
    ReadResult, TurnPoll, render,
};
use kubecortex_core::{AssistantError, SourceId, SourceKind};
use std::fmt::Write as _;
use std::sync::{Mutex, Once, PoisonError};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Everything `tracing` reported, one line per span or event, from any thread.
static TRACE: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture(std::sync::atomic::AtomicU64);

struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, " {}={value:?}", field.name());
    }
}

fn push(line: String) {
    TRACE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(line);
}

impl Subscriber for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        let mut fields = Fields(String::new());
        attrs.record(&mut fields);
        push(format!("span {}{}", attrs.metadata().name(), fields.0));
        Id::from_u64(self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1)
    }

    fn record(&self, _: &Id, values: &Record<'_>) {
        let mut fields = Fields(String::new());
        values.record(&mut fields);
        push(format!("record{}", fields.0));
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        push(format!("event {}{}", event.metadata().name(), fields.0));
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// Installs the capturing subscriber once for this test binary. The engine works on its own
/// runtime threads, so a thread-local default would miss it.
fn traced() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ =
            tracing::subscriber::set_global_default(Capture(std::sync::atomic::AtomicU64::new(0)));
    });
}

fn trace_text() -> String {
    TRACE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .join("\n")
}

#[track_caller]
fn clean(what: &str, text: &str) {
    if let Some(canary) = find(text) {
        panic!("{what} holds the canary {canary}");
    }
}

fn save_test_key(api: &kubecortex_api::Api) {
    let key = ApiKey::new(canaries::API_KEY.to_owned()).expect("a key");
    assert!(wait(api.save_key(key)).is_ok());
}

/// A name for each script. No wildcard: a new script fails to compile here until it is listed.
fn all_scripts() -> Vec<FixtureScript> {
    let scripts = [
        FixtureScript::AnswerAndProposal,
        FixtureScript::Reading,
        FixtureScript::CutOff,
        FixtureScript::Stale,
        FixtureScript::SecretRequest,
        FixtureScript::KeyRejected,
        FixtureScript::Unreachable,
        FixtureScript::RateLimited,
        FixtureScript::Injection,
        FixtureScript::TwinNodeCordon,
        FixtureScript::TwinNoAction,
        FixtureScript::TwinTimeout,
    ];
    for script in scripts {
        match script {
            FixtureScript::AnswerAndProposal
            | FixtureScript::Reading
            | FixtureScript::CutOff
            | FixtureScript::Stale
            | FixtureScript::SecretRequest
            | FixtureScript::KeyRejected
            | FixtureScript::Unreachable
            | FixtureScript::RateLimited
            | FixtureScript::Injection
            | FixtureScript::TwinNodeCordon
            | FixtureScript::TwinNoAction
            | FixtureScript::TwinTimeout => {}
        }
    }
    scripts.to_vec()
}

fn run_script(script: FixtureScript, handle: &FixtureHandle, api: &kubecortex_api::Api) -> String {
    let mut ticket =
        api.assistant_send(None, &staging(), AssistantInput::Message("why?".to_owned()));
    if script == FixtureScript::Reading {
        handle.release();
    }
    let poll = finish(&mut ticket);
    let mut text = format!("{poll:?}");
    if let TurnPoll::Failed(error) = &poll {
        write!(text, "\n{error}").expect("string");
    }
    if let TurnPoll::Done(_, proposals) = &poll {
        for proposal in proposals {
            let review = wait(api.review_proposal(proposal, &staging()));
            write!(text, "\n{proposal:?}\n{review:?}").expect("string");
            if let ProposalReview::Helm(plan) = &review {
                write!(
                    text,
                    "\n{} | {} | {:?}",
                    plan.effect(),
                    plan.dry_run_line(),
                    plan.changes()
                )
                .expect("string");
            }
            if let ProposalReview::Action(plan) = &review {
                write!(text, "\n{} | {:?}", plan.effect(), plan.dry_run()).expect("string");
            }
        }
    }
    text
}

#[test]
fn every_script_over_a_canaried_cluster_and_a_saved_key_leaks_nothing() {
    traced();
    let mut scanned = 0;
    for script in all_scripts() {
        let cluster = Cluster {
            canaries: true,
            ..Cluster::default()
        };
        let (api, handle, _spy) = rig(script, &cluster);
        save_test_key(&api);
        let mut text = run_script(script, &handle, &api);
        let models = wait(api.assistant_models());
        let connection = wait(api.assistant_test());
        write!(text, "\n{models:?}\n{connection:?}").expect("string");
        if let Err(error) = &models {
            write!(text, "\n{error}").expect("string");
        }
        write!(
            text,
            "\n{:?}\n{:?}",
            api.assistant_status(),
            api.keychain_state()
        )
        .expect("string");
        let requests = handle.requests();
        assert!(
            !requests.is_empty(),
            "{script:?}: the scan had no request to scan"
        );
        for request in &requests {
            clean(&format!("{script:?}: a request"), request);
        }
        clean(&format!("{script:?}: a result, Debug or Display"), &text);
        assert!(!text.trim().is_empty(), "{script:?}: nothing to scan");
        scanned += 1;
    }
    assert_eq!(scanned, 12);
    clean("captured tracing output", &trace_text());
}

#[test]
fn the_providers_echoed_key_fragment_stays_out_of_every_surface_the_engine_owns() {
    // derived: D7. A real 401 body echoes the key it was sent; the fixture's does too (a
    // fictional fragment). The typed error replaces the body, so the fragment is in no Debug,
    // no Display, no trace, and the next request does not carry it.
    traced();
    let (api, handle, _spy) = rig(FixtureScript::KeyRejected, &Cluster::default());
    save_test_key(&api);
    let mut ticket =
        api.assistant_send(None, &staging(), AssistantInput::Message("why?".to_owned()));
    let TurnPoll::Failed(error) = finish(&mut ticket) else {
        panic!("expected a failure");
    };
    assert_eq!(error, AssistantError::KeyRejected { status: 401 });
    clean("Debug of the error", &format!("{error:?}"));
    clean("Display of the error", &error.to_string());
    let plain =
        AssistantError::provider_failed(Some(400), &format!("echo {}", canaries::ECHOED_KEY));
    clean("Debug of a provider failure", &format!("{plain:?}"));
    clean("Display of a provider failure", &plain.to_string());
    assert_eq!(handle.calls(), 1, "no retry");
    clean("captured tracing output", &trace_text());
    assert!(
        trace_text().contains("change_key"),
        "the capture saw the engine's spans"
    );
}

#[test]
fn a_canaried_cluster_never_reaches_a_plan_a_confirmation_or_a_trace() {
    // derived: D7 and the plan's test list ("Debug or Display of a plan"). The cluster holds every
    // canary; the proposal is reviewed, confirmed by a human (the test), and the plan, the
    // outcome and the release read again are scanned. A positive control shows the canary really
    // is in the backend: the pod's YAML, read through `Api::get_yaml`, carries the env canary.
    traced();
    let cluster = Cluster {
        canaries: true,
        ..Cluster::default()
    };
    let (api, handle, spy) = rig(FixtureScript::Injection, &cluster);
    let control = format!("{:?}", wait(api.get_yaml(&pod(&staging(), INJECTED_POD))));
    assert!(
        control.contains(canaries::ENV_VALUE),
        "the canary is in the backend: {control}"
    );

    let mut ticket =
        api.assistant_send(None, &staging(), AssistantInput::Message("why?".to_owned()));
    let TurnPoll::Done(answer, proposals) = finish(&mut ticket) else {
        panic!("expected an answer");
    };
    let mut text = format!("{answer:?}\n{proposals:?}");
    let review = wait(api.review_proposal(&proposals[0], &staging()));
    write!(text, "\n{review:?}").expect("string");
    let ProposalReview::Action(plan) = review else {
        panic!("expected a plan");
    };
    write!(text, "\n{} | {:?}", plan.effect(), plan.dry_run()).expect("string");
    let outcome = wait(api.confirm(plan, Confirmation::default()));
    write!(text, "\n{outcome:?}").expect("string");
    assert_eq!(spy.executes.load(std::sync::atomic::Ordering::SeqCst), 1);
    clean("a plan, an answer or an outcome", &text);
    for request in handle.requests() {
        clean("a request", &request);
    }
    clean("captured tracing output", &trace_text());
    assert!(
        trace_text().contains("review_proposal"),
        "the capture saw the review"
    );
}

#[test]
fn the_models_list_and_the_connection_test_each_make_one_call_and_send_no_cluster_data() {
    // derived: the plan's Tests ("Load models and Test connection each make exactly one call to
    // the models endpoint and send no cluster data") and D6.
    traced();
    let cluster = Cluster {
        canaries: true,
        ..Cluster::default()
    };
    let (api, handle, _spy) = rig(FixtureScript::AnswerAndProposal, &cluster);
    assert!(wait(api.assistant_models()).is_ok());
    assert_eq!(handle.calls(), 1);
    assert!(wait(api.assistant_test()).is_ok());
    assert_eq!(handle.calls(), 2);
    let requests = handle.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        for cluster_word in [
            "payments",
            "staging-eu",
            "prod-payments",
            "checkout",
            INJECTED_POD,
            "10.0.0.1",
        ] {
            assert!(
                !request.contains(cluster_word),
                "{cluster_word} in {request}"
            );
        }
        clean("a models request", request);
    }
}

/// The answer when the bound does not hold; see [`implements!`].
trait No {
    const YES: bool = false;
}

impl<T: ?Sized> No for T {}

/// Whether `$t` implements `$tr`, decided at compile time. An inherent associated const wins over
/// the trait's default only when the bound holds.
macro_rules! implements {
    ($t:ty, $tr:path) => {{
        struct Probe<T: ?Sized>(std::marker::PhantomData<T>);
        #[allow(
            dead_code,
            reason = "the const is read through the type, not an instance"
        )]
        impl<T: ?Sized + $tr> Probe<T> {
            const YES: bool = true;
        }
        Probe::<$t>::YES
    }};
}

#[test]
fn the_api_key_type_cannot_be_printed_copied_or_serialised() {
    // derived: D7 ("`ApiKey` has no `Debug`, `Clone`, `Serialize`") and the type's own docs, which
    // add `Display`. A pin: adding any of them would let a key reach a log, a trace field or a
    // second copy by accident.
    assert!(!implements!(ApiKey, std::fmt::Debug));
    assert!(!implements!(ApiKey, std::fmt::Display));
    assert!(!implements!(ApiKey, Clone));
    assert!(!implements!(ApiKey, serde::Serialize));
    // The probe itself works: a type that has them says so.
    assert!(implements!(String, std::fmt::Debug));
    assert!(implements!(String, serde::Serialize));
}

/// One credential per named masking form: the form, a fictional log line in it, and its canary.
const MASK_FORMS: [(&str, &str, &str); 10] = [
    (
        "authorization",
        "Authorization: Bearer H7-CANARY-MASK-01",
        "H7-CANARY-MASK-01",
    ),
    (
        "bearer",
        "retrying with Bearer H7-CANARY-MASK-02 after 401",
        "H7-CANARY-MASK-02",
    ),
    (
        "password",
        "ts=1 level=info password=H7-CANARY-MASK-03 peer=10.0.0.1",
        "H7-CANARY-MASK-03",
    ),
    (
        "token",
        "connecting with token=H7-CANARY-MASK-04 to 10.0.0.9",
        "H7-CANARY-MASK-04",
    ),
    (
        "secret",
        "loaded secret=H7-CANARY-MASK-05",
        "H7-CANARY-MASK-05",
    ),
    (
        "api_key",
        "client api_key=H7-CANARY-MASK-06",
        "H7-CANARY-MASK-06",
    ),
    (
        "api-key",
        "client api-key=H7-CANARY-MASK-07",
        "H7-CANARY-MASK-07",
    ),
    (
        "apikey",
        "client apikey=H7-CANARY-MASK-08",
        "H7-CANARY-MASK-08",
    ),
    (
        "userinfo",
        "dial postgres://svc:H7-CANARY-MASK-09@db.example.com:5432/app",
        "H7-CANARY-MASK-09",
    ),
    (
        "jwt",
        "id eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ4In0.H7CANARYJWT10",
        "H7CANARYJWT10",
    ),
];

#[test]
fn the_named_masking_forms_leave_no_credential_in_the_text_the_model_gets() {
    // derived: the plan's list of masked forms (Bearer, Authorization:, password=, token=,
    // secret=, api[_-]?key, URL userinfo, eyJ JWTs). Each line is fictional and carries a unique
    // canary in that form. The check is on the output of the one function that makes model text,
    // so it holds both while every line is withheld (step 0) and after masking is real (A7). It
    // does not assert how a line is masked, only that its credential is gone.
    let raw: Vec<String> = MASK_FORMS
        .iter()
        .map(|(_, line, _)| (*line).to_owned())
        .collect();
    let tail = LogView::masked("gateway", &raw);
    let text = render(
        SourceId(1),
        SourceKind::Logs,
        &ReadResult::Logs {
            subject: "Logs, payments-gateway-66b4d7c8f-lm5sd".to_owned(),
            tail,
        },
    );
    for (form, _, canary) in MASK_FORMS {
        assert!(
            !text.contains(canary),
            "the {form} form leaks {canary}: {text}"
        );
    }
}
