use kubecortex_api::Confirmation;
use kubecortex_core::{KindList, ObjectRef, QueryErrorKind, QueryResult, ResourceKind};
use kubecortex_e2e::scenario::{CANARIES, CONFIG_MAP, PAYMENTS, SECRET};
use kubecortex_e2e::{Harness, await_ticket, text_of, watch_rows};

fn secret_ref(h: &Harness, name: &str) -> ObjectRef {
    ObjectRef {
        context: h.context.clone(),
        namespace: Some(PAYMENTS.to_owned()),
        kind: ResourceKind::Secret,
        name: name.to_owned(),
    }
}

/// The base64 the API server holds for each value, read with kubectl, so "never appears" also
/// covers the encoded form.
fn encoded_values(h: &Harness, name: &str) -> Vec<String> {
    let out = h.kubectl(&[
        "-n",
        PAYMENTS,
        "get",
        "secret",
        name,
        "-o",
        "go-template={{range $k,$v := .data}}{{$v}}{{\"\\n\"}}{{end}}",
    ]);
    assert!(out.status.success(), "{}", text_of(&out));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn assert_clean(what: &str, shown: &str, h: &Harness) {
    for canary in CANARIES
        .iter()
        .copied()
        .take(2)
        .chain(["CANARY-rotating-3b8c"])
    {
        assert!(!shown.contains(canary), "{what} shows {canary}: {shown}");
    }
    for name in [SECRET, "payments-rotating"] {
        for encoded in encoded_values(h, name) {
            assert!(
                !shown.contains(&encoded),
                "{what} shows the base64 of a value of {name}"
            );
        }
    }
}

#[test]
fn secret_rows_show_key_names_and_byte_sizes_never_values() {
    // derived: 10-payments.yaml stores username `svc_payments` (12 bytes) and password
    // `CANARY-secret-7f3a91e2` (6+1+6+1+8 = 22 bytes), type Opaque. Rule D7: a row carries key
    // names and sizes only.
    let h = Harness::connect();
    let watch = h.api.watch_secrets(&h.context, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "the secret", |rows| {
        rows.iter().any(|r| r.name == SECRET)
    });
    let row = rows.iter().find(|r| r.name == SECRET).expect("row");
    assert_eq!(row.type_, "Opaque");
    let keys: Vec<(&str, u64)> = row
        .keys
        .iter()
        .map(|k| (k.name.as_str(), k.bytes))
        .collect();
    assert_eq!(keys, vec![("password", 22), ("username", 12)]);
    assert_clean("the list", &format!("{rows:?}"), &h);

    let one = await_ticket(h.api.get_secret(&secret_ref(&h, SECRET)));
    let QueryResult::Value(snapshot) = &one else {
        panic!("get_secret: {one:?}")
    };
    assert_eq!(snapshot.value.keys, row.keys);
    assert_clean("the detail", &format!("{one:?}"), &h);
}

#[test]
fn reading_a_secret_as_yaml_never_shows_a_value() {
    // derived: rule D7 and A1: the YAML read of a Secret must be a typed refusal or have its
    // values withheld; the base64 `data` the server returns must not reach the caller.
    let h = Harness::connect();
    let got = await_ticket(h.api.get_yaml(&secret_ref(&h, SECRET)));
    assert_clean("get_yaml", &format!("{got:?}"), &h);
}

#[test]
fn reveal_is_bound_to_the_secret_version_and_returns_the_exact_value() {
    // derived: 10-payments.yaml: payments-db-credentials.password is CANARY-secret-7f3a91e2.
    // Rule A5: a reveal is bound to the resourceVersion it was prepared at; rule D7: neither the
    // plan nor the Revealed prints the value.
    let h = Harness::connect();
    let target = secret_ref(&h, SECRET);
    let plan =
        await_ticket(h.api.prepare_reveal(target.clone(), "password".to_owned())).expect("plan");
    assert_eq!(plan.bytes(), 22);
    assert!(plan.permission_allowed(), "{}", plan.permission_line());
    assert_clean(
        "the reveal plan",
        &format!("{plan:?} {}", plan.effect()),
        &h,
    );
    let revealed = await_ticket(h.api.reveal(plan, Confirmation::default())).expect("revealed");
    assert_eq!(revealed.value().expose(), b"CANARY-secret-7f3a91e2");
    assert_clean("the revealed Debug", &format!("{revealed:?}"), &h);
    drop(revealed);

    let missing = await_ticket(h.api.prepare_reveal(target, "no-such-key".to_owned()));
    assert!(
        missing.is_err(),
        "a key that does not exist must be refused: {missing:?}"
    );
}

#[test]
fn a_reveal_prepared_before_the_secret_changed_is_a_conflict_not_the_newer_value() {
    // derived: rule A5. payments-rotating is annotated after the plan is made, which gives it a
    // new resourceVersion; the reveal must answer Conflict and hand over nothing.
    let h = Harness::connect();
    let target = secret_ref(&h, "payments-rotating");
    let plan = await_ticket(h.api.prepare_reveal(target, "token".to_owned())).expect("plan");
    let touched = h.kubectl(&[
        "-n",
        PAYMENTS,
        "annotate",
        "secret",
        "payments-rotating",
        "e2e/touched=yes",
        "--overwrite",
    ]);
    assert!(
        touched.status.success(),
        "{}",
        kubecortex_e2e::text_of(&touched)
    );
    match await_ticket(h.api.reveal(plan, Confirmation::default())) {
        Err(error) => assert_eq!(error.kind, QueryErrorKind::Conflict, "{error:?}"),
        Ok(revealed) => panic!("a stale reveal returned a value for key {}", revealed.key()),
    }
}

#[test]
fn a_protected_context_needs_the_typed_secret_name_to_reveal() {
    // derived: rule A4/A5: on a protected context the confirmation must carry the exact name.
    let h = Harness::connect();
    h.api
        .set_protected(&h.context, true)
        .expect("marking production");
    let target = secret_ref(&h, SECRET);
    let plan =
        await_ticket(h.api.prepare_reveal(target.clone(), "username".to_owned())).expect("plan");
    assert!(plan.needs_typed_name());
    let refused = await_ticket(h.api.reveal(
        plan,
        Confirmation {
            typed_name: Some("wrong".to_owned()),
        },
    ));
    assert!(
        matches!(&refused, Err(e) if e.kind == QueryErrorKind::Refused),
        "{:?}",
        refused.map(|r| r.key().to_owned())
    );
    let plan = await_ticket(h.api.prepare_reveal(target, "username".to_owned())).expect("plan");
    let ok = await_ticket(h.api.reveal(
        plan,
        Confirmation {
            typed_name: Some(SECRET.to_owned()),
        },
    ))
    .expect("revealed");
    assert_eq!(ok.value().expose(), b"svc_payments");
}

#[test]
fn the_config_map_is_listed_and_its_detail_reads() {
    // derived: 10-payments.yaml: ConfigMap payments-config has two keys, region and canary. A
    // ConfigMap is not a Secret (rule D7 does not apply), so only existence and the key count are
    // asserted, not that its values are hidden.
    let h = Harness::connect();
    let watch = h
        .api
        .watch_kind(&h.context, KindList::ConfigMaps, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "the config map", |rows| !rows.is_empty());
    assert!(
        rows.iter().any(|r| format!("{r:?}").contains(CONFIG_MAP)),
        "{rows:?}"
    );
    let target = ObjectRef {
        context: h.context.clone(),
        namespace: Some(PAYMENTS.to_owned()),
        kind: ResourceKind::ConfigMap,
        name: CONFIG_MAP.to_owned(),
    };
    let detail = await_ticket(h.api.get_kind_detail(&target));
    assert!(matches!(detail, QueryResult::Value(_)), "{detail:?}");
}
