//! One container of a pod or pod template: what it asks for, its environment, mounts and probes.
//! A value that comes from a Secret is only ever a reference (rule D7).

use super::text::{
    and_rest, count, fact, inline, quantities, reference, rest, section, text, value_or_empty,
};
use super::{int, items, obj, parse_time, str_of};
use kubecortex_core::{
    ContainerSpec, DetailsFact, DetailsPart, DetailsValue, ObjectRef, ResourceKind, Tone,
    pod_status_is_failing,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;

/// The container fields with words of their own; every other one is listed under More settings.
const SHOWN: [&str; 15] = [
    "name",
    "image",
    "resources",
    "ports",
    "command",
    "args",
    "env",
    "envFrom",
    "volumeMounts",
    "volumeDevices",
    "livenessProbe",
    "readinessProbe",
    "startupProbe",
    "workingDir",
    "restartPolicy",
];

/// How often the container restarted, in words, or nothing when its status does not say.
fn restarts(status: &Value) -> String {
    match int(status, "restartCount") {
        None => String::new(),
        Some(1) => "1 restart".to_owned(),
        Some(n) => format!("{n} restarts"),
    }
}

pub(super) fn container(
    of: &ObjectRef,
    c: &Value,
    status: Option<&Value>,
    field: &str,
) -> ContainerSpec {
    let sidecar = is_sidecar(c);
    let mut facts = Vec::new();
    for (label, key) in [("Requests", "requests"), ("Limits", "limits")] {
        let line = quantities(obj(obj(c, "resources"), key))
            .map_or_else(|| DetailsValue::Unset("none set".to_owned()), text);
        facts.push(fact(label, vec![line]));
    }
    facts.extend(rest(obj(c, "resources"), &["requests", "limits"]));
    let open: Vec<String> = items(c, "ports").iter().map(port).collect();
    if !open.is_empty() {
        facts.push(fact("Ports", vec![text(open.join(", "))]));
    }
    for (label, key) in [("Command", "command"), ("Arguments", "args")] {
        let words: Vec<String> = items(c, key).iter().map(shell_word).collect();
        if !words.is_empty() {
            facts.push(fact(label, vec![text(words.join(" "))]));
        }
    }
    if let Some(dir) = str_of(c, "workingDir") {
        facts.push(fact("Working directory", vec![text(dir)]));
    }
    if let Some(policy) = str_of(c, "restartPolicy") {
        let words = if sidecar {
            "Always (a sidecar)"
        } else {
            policy
        };
        facts.push(fact("Restart policy", vec![text(words)]));
    }
    let mut parts = vec![DetailsPart::Facts(facts)];
    let mut fold = |title: &str, gist: String, part: DetailsPart| {
        let empty = match &part {
            DetailsPart::Facts(facts) | DetailsPart::Pairs(facts) => facts.is_empty(),
            DetailsPart::Share(_)
            | DetailsPart::Table { .. }
            | DetailsPart::Pods(_)
            | DetailsPart::Container(_)
            | DetailsPart::Missing(_)
            | DetailsPart::Note(_)
            | DetailsPart::Section(_) => false,
        };
        if !empty {
            parts.push(DetailsPart::Section(section(title, gist, vec![part])));
        }
    };
    let env = environment(of, c);
    fold(
        "Environment",
        env.len().to_string(),
        DetailsPart::Pairs(env),
    );
    let mounts = mounts(c);
    fold(
        "Mounts",
        mounts.len().to_string(),
        DetailsPart::Pairs(mounts),
    );
    let probes = probes(c);
    let kinds: Vec<String> = probes.iter().map(|p| p.label.to_lowercase()).collect();
    fold("Probes", kinds.join(", "), DetailsPart::Facts(probes));
    let more = rest(c, &SHOWN);
    fold(
        "More settings",
        more.len().to_string(),
        DetailsPart::Facts(more),
    );
    // The pod's pane says above its own containers when each started and how often it did.
    let own = field == "containers";
    let restarts = status.filter(|_| !own).map_or_else(String::new, restarts);
    let mut facts = status.map_or_else(Vec::new, status_facts);
    facts.retain(|f| !own || !["Restarts", "Started"].contains(&f.label.as_str()));
    fold("Status", restarts, DetailsPart::Facts(facts));
    ContainerSpec {
        name: str_of(c, "name").unwrap_or_default().to_owned(),
        image: str_of(c, "image").unwrap_or_default().to_owned(),
        state: status.and_then(|s| state(s, field != "initContainers" || sidecar)),
        parts,
    }
}

/// An init container that keeps running beside the pod's own containers.
pub(super) fn is_sidecar(c: &Value) -> bool {
    str_of(c, "restartPolicy") == Some("Always")
}

/// A command word, quoted when it would not read as one.
fn shell_word(word: &Value) -> String {
    let word = word.as_str().unwrap_or_default();
    if word.is_empty() || word.contains(char::is_whitespace) {
        format!("'{word}'")
    } else {
        word.to_owned()
    }
}

fn port(p: &Value) -> String {
    let number = int(p, "containerPort").map_or_else(|| "?".to_owned(), |n| n.to_string());
    let name = str_of(p, "name").map_or_else(String::new, |n| format!(" {n}"));
    format!(
        "{number}/{}{name}{}",
        str_of(p, "protocol").unwrap_or("TCP"),
        and_rest(p, &["containerPort", "protocol", "name"])
    )
}

/// The state the kubelet reports. A running container that is not ready is not simply running.
fn state(status: &Value, must_be_ready: bool) -> Option<(Tone, String)> {
    let now = obj(status, "state");
    if let Some(waiting) = now.get("waiting") {
        let reason = str_of(waiting, "reason").unwrap_or("Waiting");
        let tone = if pod_status_is_failing(reason) {
            Tone::Bad
        } else {
            Tone::Warn
        };
        return Some((tone, reason.to_owned()));
    }
    if let Some(ended) = now.get("terminated") {
        let ok = int(ended, "exitCode") == Some(0);
        let reason = str_of(ended, "reason").unwrap_or("Terminated");
        return Some((if ok { Tone::Idle } else { Tone::Bad }, reason.to_owned()));
    }
    now.get("running")?;
    let ready = status.get("ready").and_then(Value::as_bool) != Some(false);
    Some(if ready || !must_be_ready {
        (Tone::Ok, "Running".to_owned())
    } else {
        (Tone::Warn, "Running, not ready".to_owned())
    })
}

fn status_facts(status: &Value) -> Vec<DetailsFact> {
    let mut out = Vec::new();
    if let Some(n) = int(status, "restartCount") {
        out.push(fact("Restarts", vec![text(n.to_string())]));
    }
    let now = obj(status, "state");
    if let Some(at) = str_of(obj(now, "running"), "startedAt").and_then(parse_time) {
        out.push(fact("Started", vec![DetailsValue::Time(at)]));
    }
    for (key, label) in [("waiting", "Waiting"), ("terminated", "Ended")] {
        if let Some(why) = now.get(key) {
            out.push(fact(label, ended(why)));
        }
    }
    if let Some(last) = obj(status, "lastState").get("terminated") {
        out.push(fact("Last ended", ended(last)));
    }
    out
}

/// Why a container waits or ended: reason, exit code, message and time.
fn ended(why: &Value) -> Vec<DetailsValue> {
    let mut words: Vec<String> = str_of(why, "reason")
        .map(str::to_owned)
        .into_iter()
        .collect();
    words.extend(int(why, "exitCode").map(|c| format!("exit code {c}")));
    words.extend(
        int(why, "signal")
            .filter(|s| *s != 0)
            .map(|s| format!("signal {s}")),
    );
    let mut out = Vec::new();
    if !words.is_empty() {
        out.push(text(words.join(", ")));
    }
    out.extend(str_of(why, "message").filter(|m| !m.is_empty()).map(text));
    out.extend(
        str_of(why, "finishedAt")
            .and_then(parse_time)
            .map(DetailsValue::Time),
    );
    if out.is_empty() {
        out.push(DetailsValue::Unset("no reason given".to_owned()));
    }
    out
}

fn environment(of: &ObjectRef, c: &Value) -> Vec<DetailsFact> {
    let own = items(c, "env").iter().map(|e| {
        let value = match e.get("valueFrom") {
            Some(from) => env_source(of, from),
            None => value_or_empty(str_of(e, "value").unwrap_or_default()),
        };
        fact(str_of(e, "name").unwrap_or_default(), vec![value])
    });
    let whole = items(c, "envFrom").iter().map(|e| {
        let label = match str_of(e, "prefix").filter(|p| !p.is_empty()) {
            Some(prefix) => format!("all keys, after {prefix}"),
            None => "all keys".to_owned(),
        };
        fact(label, vec![env_source(of, e)])
    });
    own.chain(whole).collect()
}

/// Where a variable's value comes from. Never the value itself.
fn env_source(of: &ObjectRef, from: &Value) -> DetailsValue {
    for (field, kind) in [
        ("secretKeyRef", ResourceKind::Secret),
        ("secretRef", ResourceKind::Secret),
        ("configMapKeyRef", ResourceKind::ConfigMap),
        ("configMapRef", ResourceKind::ConfigMap),
    ] {
        let Some(source) = from.get(field) else {
            continue;
        };
        let mut after = str_of(source, "key").map_or_else(String::new, |k| format!(", key {k}"));
        if source.get("optional").and_then(Value::as_bool) == Some(true) {
            after.push_str(", optional");
        }
        let name = str_of(source, "name").unwrap_or_default();
        return reference(of, kind, &format!("from {kind} "), name, after);
    }
    if let Some(path) = str_of(obj(from, "fieldRef"), "fieldPath") {
        return text(format!("from field {path}"));
    }
    if let Some(resource) = str_of(obj(from, "resourceFieldRef"), "resource") {
        let more = and_rest(obj(from, "resourceFieldRef"), &["resource"]);
        return text(format!("from {resource}{more}"));
    }
    text(format!("from {}", inline(from)))
}

fn mounts(c: &Value) -> Vec<DetailsFact> {
    let files = items(c, "volumeMounts").iter().map(|m| {
        let read_only = m.get("readOnly").and_then(Value::as_bool) == Some(true);
        let line = format!(
            "{}{}{}",
            str_of(m, "name").unwrap_or_default(),
            if read_only { ", read only" } else { "" },
            and_rest(m, &["name", "mountPath", "readOnly"])
        );
        fact(str_of(m, "mountPath").unwrap_or_default(), vec![text(line)])
    });
    let devices = items(c, "volumeDevices").iter().map(|d| {
        let line = format!("{}, a block device", str_of(d, "name").unwrap_or_default());
        fact(
            str_of(d, "devicePath").unwrap_or_default(),
            vec![text(line)],
        )
    });
    files.chain(devices).collect()
}

fn probes(c: &Value) -> Vec<DetailsFact> {
    [
        ("Startup", "startupProbe"),
        ("Liveness", "livenessProbe"),
        ("Readiness", "readinessProbe"),
    ]
    .into_iter()
    .filter_map(|(label, key)| Some(fact(label, vec![text(probe(c.get(key)?))])))
    .collect()
}

/// `GET /healthz on port http, every 10 s, fails after 3`.
fn probe(p: &Value) -> String {
    let seconds = |n: i64| format!("{n} s");
    let times = |n: i64| {
        if n == 1 {
            "1 time".to_owned()
        } else {
            format!("{n} times")
        }
    };
    let check = if let Some(get) = p.get("httpGet") {
        let scheme = str_of(get, "scheme").filter(|s| *s != "HTTP");
        format!(
            "{}GET {} on port {}{}",
            scheme.map_or_else(String::new, |s| format!("{s} ")),
            str_of(get, "path").unwrap_or("/"),
            inline(obj(get, "port")),
            and_rest(get, &["scheme", "path", "port"])
        )
    } else if let Some(tcp) = p.get("tcpSocket") {
        format!(
            "TCP connection to port {}{}",
            inline(obj(tcp, "port")),
            and_rest(tcp, &["port"])
        )
    } else if let Some(exec) = p.get("exec") {
        let words: Vec<String> = items(exec, "command").iter().map(shell_word).collect();
        format!("runs {}", words.join(" "))
    } else if let Some(grpc) = p.get("grpc") {
        format!(
            "gRPC check on port {}{}",
            inline(obj(grpc, "port")),
            and_rest(grpc, &["port"])
        )
    } else {
        "no check set".to_owned()
    };
    let mut out = vec![check];
    for (key, before, words) in [
        (
            "initialDelaySeconds",
            "starts after",
            &seconds as &dyn Fn(i64) -> String,
        ),
        ("periodSeconds", "every", &seconds),
        ("timeoutSeconds", "waits", &seconds),
        ("successThreshold", "passes after", &times),
        ("failureThreshold", "fails after", &times),
    ] {
        if let Some(n) = int(p, key) {
            out.push(format!("{before} {}", words(n)));
        }
    }
    out.join(", ")
        + &and_rest(
            p,
            &[
                "httpGet",
                "tcpSocket",
                "exec",
                "grpc",
                "initialDelaySeconds",
                "periodSeconds",
                "timeoutSeconds",
                "successThreshold",
                "failureThreshold",
            ],
        )
}

/// A pod's or template's containers, with their statuses when there are any.
pub(super) fn containers(
    of: &ObjectRef,
    spec: &Value,
    status: &Value,
    field: &str,
) -> Vec<ContainerSpec> {
    let statuses = match field {
        "containers" => "containerStatuses",
        "initContainers" => "initContainerStatuses",
        _ => "ephemeralContainerStatuses",
    };
    items(spec, field)
        .iter()
        .map(|c| {
            let own = items(status, statuses)
                .iter()
                .find(|s| str_of(s, "name") == str_of(c, "name"));
            container(of, c, own, field)
        })
        .collect()
}

/// `2 containers`, or what is wrong with them.
pub(super) fn gist(all: &[ContainerSpec]) -> (String, Option<Tone>) {
    let bad = all
        .iter()
        .filter(|c| matches!(c.state, Some((Tone::Bad, _))))
        .count();
    if bad > 0 {
        (format!("{}, {bad} failing", all.len()), Some(Tone::Bad))
    } else {
        (count(all.len(), "container"), None)
    }
}
