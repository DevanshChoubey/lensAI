//! The source check, the probe and range queries over an External URL, against a local test
//! server and a map keychain (rule E4). Expected values are worked by hand in each test.

use super::KubeBackend;
use crate::backend::ClusterBackend;
use crate::external::aws_profile::AwsFiles;
use crate::external::client::Sender;
use crate::external::secret::Secret;
use crate::external::secrets::{Items, MemoryItems};
use crate::external::test_server::{answer, serve_routes};
use crate::external::{ExternalEnv, OfflineGate};
use kubecortex_core::{
    ContextId, Exporter, ExternalAuth, ExternalFailure, ExternalPrometheus, ExternalTest,
    MetricQuery, MetricRange, MetricTarget, MetricsSource, MetricsSourceStatus, ObjectRef,
    PrometheusFlavour, QueryResult, ResourceKind, SystemClock,
};
use std::sync::Arc;

const BUILDINFO_OK: &str = r#"{"status":"success","data":{"version":"2.53.1"}}"#;
const VECTOR_ONE: &str = r#"{"status":"success","data":{"resultType":"vector","result":[{"metric":{},"value":[1,"1"]}]}}"#;

fn context() -> ContextId {
    ContextId("prod-eu".to_owned())
}

struct Rig {
    backend: KubeBackend,
    items: Arc<MemoryItems>,
    gate: OfflineGate,
}

fn rig() -> Rig {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
    let gate = OfflineGate::new();
    let items = Arc::new(MemoryItems::default());
    let shared: Arc<dyn Items> = items.clone();
    let env = ExternalEnv {
        sender: Sender::new(gate.clone(), Arc::new(SystemClock), false),
        items: shared,
        aws: None::<AwsFiles>,
    };
    let backend =
        KubeBackend::new_with_clock(Vec::new(), Arc::new(SystemClock)).with_external_env(env);
    Rig {
        backend,
        items,
        gate,
    }
}

fn endpoint(url: &str, auth: ExternalAuth) -> kubecortex_core::PrometheusEndpoint {
    MetricsSource::External(ExternalPrometheus {
        url: url.to_owned(),
        auth,
    })
    .endpoint(PrometheusFlavour::Prometheus)
    .unwrap()
}

fn status(result: QueryResult<crate::metrics::SourceCheck>) -> MetricsSourceStatus {
    let QueryResult::Value(found) = result else {
        panic!("expected a check, got {result:?}");
    };
    found.value.status
}

#[tokio::test]
async fn the_build_information_makes_it_reachable_with_its_version() {
    // provenance: derived from the Prometheus HTTP API docs (status/buildinfo answers
    // `{"status":"success","data":{"version":...}}`): version "2.53.1" is the test server's.
    let (base, _) = serve_routes(vec![(
        "/api/v1/status/buildinfo",
        answer("200 OK", "", BUILDINFO_OK),
    )])
    .await;
    let rig = rig();
    let got = status(
        rig.backend
            .prometheus_check(&context(), endpoint(&base, ExternalAuth::None))
            .await,
    );
    assert_eq!(
        got,
        MetricsSourceStatus::Reachable {
            flavour: PrometheusFlavour::Prometheus,
            version: Some("2.53.1".to_owned())
        }
    );
}

#[tokio::test]
async fn a_server_without_build_information_is_asked_a_trivial_query_instead() {
    // provenance: derived from the plan (docs/plans/wave-36-url.md): whether Amazon Managed
    // Prometheus serves buildinfo is pending; any compatible server answers `vector(1)` with a
    // success envelope. The version is then not known (None), never invented.
    let (base, seen) =
        serve_routes(vec![("vector%281%29", answer("200 OK", "", VECTOR_ONE))]).await;
    let rig = rig();
    let got = status(
        rig.backend
            .prometheus_check(&context(), endpoint(&base, ExternalAuth::None))
            .await,
    );
    assert_eq!(
        got,
        MetricsSourceStatus::Reachable {
            flavour: PrometheusFlavour::Prometheus,
            version: None
        }
    );
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn each_way_to_fail_is_its_own_status() {
    // provenance: derived from the mock's five Test results (Refused, Can't connect, Not
    // Prometheus, Offline) and rule A1.
    let rig = rig();
    // Refused: 401.
    let (refused, _) = serve_routes(vec![("/api/v1/", answer("401 Unauthorized", "", ""))]).await;
    assert_eq!(
        status(
            rig.backend
                .prometheus_check(&context(), endpoint(&refused, ExternalAuth::None))
                .await
        ),
        MetricsSourceStatus::ExternalFailed(ExternalFailure::Refused { status: 401 })
    );
    // Not Prometheus: 404 HTML on both paths; the buildinfo path is named.
    let (html, _) = serve_routes(Vec::new()).await;
    let got = status(
        rig.backend
            .prometheus_check(&context(), endpoint(&html, ExternalAuth::None))
            .await,
    );
    assert!(
        matches!(&got, MetricsSourceStatus::ExternalFailed(ExternalFailure::NotPrometheus { path, .. })
            if path == "/api/v1/status/buildinfo"),
        "{got:?}"
    );
    // Can't connect.
    let got = status(
        rig.backend
            .prometheus_check(
                &context(),
                endpoint("http://127.0.0.1:1", ExternalAuth::None),
            )
            .await,
    );
    assert!(
        matches!(
            got,
            MetricsSourceStatus::ExternalFailed(ExternalFailure::CannotConnect { .. })
        ),
        "{got:?}"
    );
}

#[tokio::test]
async fn no_saved_secret_sends_nothing_and_offline_sends_nothing() {
    // provenance: derived from design section 8: credentials unavailable means nothing is sent;
    // the Offline switch blocks every request (rule D6).
    let (base, seen) = serve_routes(vec![(
        "/api/v1/status/buildinfo",
        answer("200 OK", "", BUILDINFO_OK),
    )])
    .await;
    let rig = rig();
    let got = status(
        rig.backend
            .prometheus_check(&context(), endpoint(&base, ExternalAuth::Bearer))
            .await,
    );
    assert!(
        matches!(
            got,
            MetricsSourceStatus::ExternalFailed(ExternalFailure::CredentialsUnavailable { .. })
        ),
        "{got:?}"
    );
    rig.gate.set(true);
    let got = status(
        rig.backend
            .prometheus_check(&context(), endpoint(&base, ExternalAuth::None))
            .await,
    );
    assert_eq!(
        got,
        MetricsSourceStatus::ExternalFailed(ExternalFailure::Offline)
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_saved_token_is_sent_as_the_bearer_header() {
    // provenance: derived from RFC 6750.
    let (base, seen) = serve_routes(vec![(
        "/api/v1/status/buildinfo",
        answer("200 OK", "", BUILDINFO_OK),
    )])
    .await;
    let rig = rig();
    rig.items
        .set("prod-eu|bearer-token", &Secret::new("example-token-value"))
        .unwrap();
    let got = status(
        rig.backend
            .prometheus_check(&context(), endpoint(&base, ExternalAuth::Bearer))
            .await,
    );
    assert!(
        matches!(got, MetricsSourceStatus::Reachable { .. }),
        "{got:?}"
    );
    assert!(
        seen.lock().unwrap()[0].contains("authorization: Bearer example-token-value")
            || seen.lock().unwrap()[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer example-token-value")
    );
}

#[tokio::test]
async fn a_range_query_over_a_url_reads_like_one_over_a_service() {
    // provenance: derived from the Prometheus HTTP API docs (matrix: `values` are
    // `[unix seconds, "decimal string"]`) and the query table (CPU is cores, shown in millicores):
    // "0.25" cores = 250 m, "0.5" cores = 500 m. The one series is the pod's.
    let matrix = r#"{"status":"success","data":{"resultType":"matrix","result":[
        {"metric":{"pod":"checkout-api-1"},"values":[[1000,"0.25"],[1015,"0.5"]]}]}}"#;
    let (base, seen) =
        serve_routes(vec![("/api/v1/query_range", answer("200 OK", "", matrix))]).await;
    let rig = rig();
    let pod = ObjectRef {
        context: context(),
        kind: ResourceKind::Pod,
        namespace: Some("checkout".to_owned()),
        name: "checkout-api-1".to_owned(),
    };
    let got = rig
        .backend
        .prometheus_query_range(
            &context(),
            endpoint(&base, ExternalAuth::None),
            MetricQuery::CpuUsage,
            MetricTarget::Pod(pod),
            MetricRange::Hour1,
        )
        .await;
    let QueryResult::Value(reply) = got else {
        panic!("expected a value, got {got:?}");
    };
    let series = &reply.value.answer.series;
    assert_eq!(series.len(), 1);
    let values: Vec<i64> = series[0].points.iter().map(|p| p.value).collect();
    assert_eq!(values, vec![250, 500]);
    assert!(seen.lock().unwrap()[0].contains("/api/v1/query_range?query="));
}

#[tokio::test]
async fn the_test_button_reports_the_version_the_path_and_the_exporters_missing() {
    // provenance: derived from the probe's rules (docs/plans/wave-16.md): an exporter with none of
    // its series in the probe answer is missing. The probe answer below names only cAdvisor's
    // series, so the other three exporters are missing (sorted by the Exporter order).
    let present = r#"{"status":"success","data":{"resultType":"vector","result":[
        {"metric":{"__name__":"container_cpu_usage_seconds_total","pod":"p"},"value":[1,"1"]},
        {"metric":{"__name__":"container_memory_working_set_bytes","pod":"p"},"value":[1,"1"]},
        {"metric":{"__name__":"container_network_receive_bytes_total","pod":"p"},"value":[1,"1"]},
        {"metric":{"__name__":"container_network_transmit_bytes_total","pod":"p"},"value":[1,"1"]},
        {"metric":{"__name__":"container_fs_reads_bytes_total","pod":"p"},"value":[1,"1"]},
        {"metric":{"__name__":"container_fs_writes_bytes_total","pod":"p"},"value":[1,"1"]}]}}"#;
    let (base, _) = serve_routes(vec![
        (
            "/api/v1/status/buildinfo",
            answer("200 OK", "", BUILDINFO_OK),
        ),
        ("/api/v1/query?", answer("200 OK", "", present)),
    ])
    .await;
    let rig = rig();
    let got = rig
        .backend
        .prometheus_test_external(
            &context(),
            ExternalPrometheus {
                url: base,
                auth: ExternalAuth::None,
            },
            None,
        )
        .await;
    let QueryResult::Value(found) = got else {
        panic!("expected a value, got {got:?}");
    };
    let ExternalTest::Reachable {
        version,
        path,
        missing,
        ..
    } = found.value
    else {
        panic!("expected Reachable, got {:?}", found.value);
    };
    assert_eq!(version.as_deref(), Some("2.53.1"));
    assert_eq!(path, "/api/v1/status/buildinfo");
    assert!(!missing.contains(&Exporter::Cadvisor), "{missing:?}");
    assert!(missing.contains(&Exporter::NodeExporter), "{missing:?}");
    // Testing wrote nothing to the keychain.
    assert_eq!(rig.items.accounts(), Vec::<String>::new());
}

#[tokio::test]
async fn the_test_button_uses_the_typed_secret_without_saving_it() {
    // provenance: derived from design section 8: Test works on typed, unsaved credentials.
    let (base, seen) = serve_routes(vec![
        (
            "/api/v1/status/buildinfo",
            answer("200 OK", "", BUILDINFO_OK),
        ),
        ("/api/v1/query?", answer("200 OK", "", VECTOR_ONE)),
    ])
    .await;
    let rig = rig();
    let _ = rig
        .backend
        .prometheus_test_external(
            &context(),
            ExternalPrometheus {
                url: base,
                auth: ExternalAuth::Basic {
                    user: "reader".to_owned(),
                },
            },
            Some(Secret::new("pw")),
        )
        .await;
    // "reader:pw" in base64 is cmVhZGVyOnB3 (RFC 7617).
    assert!(
        seen.lock().unwrap()[0]
            .to_ascii_lowercase()
            .contains("authorization: basic cmvhzgvyonb3")
    );
    assert_eq!(rig.items.accounts(), Vec::<String>::new());
}

#[tokio::test]
async fn a_prometheus_that_refuses_a_query_is_not_called_not_prometheus() {
    // provenance: derived from the Prometheus HTTP API docs (a failed query answers
    // `{"status":"error","errorType":...,"error":...}`): the address is Prometheus; the query was
    // refused. The range read says so and names Prometheus's words.
    let refused = r#"{"status":"error","errorType":"bad_data","error":"invalid parameter"}"#;
    let (base, _) = serve_routes(vec![(
        "/api/v1/query_range",
        answer("400 Bad Request", "", refused),
    )])
    .await;
    let rig = rig();
    let pod = ObjectRef {
        context: context(),
        kind: ResourceKind::Pod,
        namespace: Some("checkout".to_owned()),
        name: "checkout-api-1".to_owned(),
    };
    let got = rig
        .backend
        .prometheus_query_range(
            &context(),
            endpoint(&base, ExternalAuth::None),
            MetricQuery::CpuUsage,
            MetricTarget::Pod(pod),
            MetricRange::Hour1,
        )
        .await;
    let QueryResult::Error(error) = got else {
        panic!("expected an error, got {got:?}");
    };
    assert!(error.message.contains("bad_data"), "{}", error.message);
    assert!(
        !error.message.contains("did not answer as Prometheus"),
        "{}",
        error.message
    );
}
