//! Helpers shared by the tests of this module.

use crate::backend::{Slot, WatchSink};
use kubecortex_core::Clock;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(super) struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_hours(500_000)
    }
}

pub(super) fn sink<T>() -> (WatchSink<T>, Arc<Slot<T>>) {
    let slot = Slot::new();
    let sink = WatchSink::new(Arc::clone(&slot), Arc::new(FixedClock), Arc::new(|| {}));
    (sink, slot)
}

pub(super) fn write_kubeconfig(dir: &Path, file: &str, yaml: &str) -> PathBuf {
    let path = dir.join(file);
    let mut f = std::fs::File::create(&path).expect("create");
    f.write_all(yaml.as_bytes()).expect("write");
    path
}

pub(super) const KUBECONFIG: &str = "apiVersion: v1
kind: Config
current-context: ctx-b
clusters:
- name: cluster-a
  cluster: {server: 'https://10.0.0.1:6443'}
- name: cluster-b
  cluster: {server: 'https://10.0.0.2:6443'}
users:
- name: user-a
  user: {token: 'fictional-token-not-real'}
contexts:
- name: ctx-b
  context: {cluster: cluster-b, user: user-a, namespace: shop}
- name: ctx-a
  context: {cluster: cluster-a, user: user-a}
";

pub(super) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kubecortex-api-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}
