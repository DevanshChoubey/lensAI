//! Following a pod's logs (rules D2, D3, D4, D5).
//!
//! There is no spawned task: the returned future owns the connection and the reader, so
//! dropping it closes the stream (rule D4). Lines are cut by KubeCortex's `LineReader`, which
//! handles a line that spans chunks, decodes bytes that are not UTF-8 lossily, and holds one
//! line to 64 KiB.

use super::classify::query_error;
use super::kube_error::call;
use super::reads::read_value;
use crate::backend::BoxFuture;
use crate::logs::{LogRequest, LogSink};
use kubecortex_core::{
    LogLine, ObjectRef, QueryError, QueryResult, ResourceKind, StreamState, Target,
    sanitize_log_text,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::LogParams;
use kubecortex_kube::logs::{LineReader, MAX_LOG_LINE_BYTES};
use std::sync::Arc;

/// Appended to a line that was longer than the limit and so cut (rule D3: nothing is lost
/// silently).
const TRUNCATED_NOTE: &str = " [line cut: too long]";

/// The request as kube-rs log parameters: follow, the timestamps asked for, `None` tail meaning the whole
/// retained log.
fn log_params(request: &LogRequest) -> LogParams {
    LogParams {
        container: request.container.clone(),
        previous: request.previous,
        tail_lines: request.tail_lines.map(i64::from),
        follow: true,
        timestamps: request.timestamps,
        ..LogParams::default()
    }
}

/// Reads `reader` to its end, handing each line to `on_line`. Returns the read error, if any.
pub(super) async fn pump_lines<R>(
    reader: R,
    max_line_bytes: usize,
    mut on_line: impl FnMut(String),
) -> std::io::Result<()>
where
    R: futures::io::AsyncBufRead + Unpin,
{
    let mut lines = LineReader::new(reader, max_line_bytes);
    while let Some(line) = lines.next().await? {
        if line.truncated {
            on_line(format!("{}{TRUNCATED_NOTE}", line.text));
        } else {
            on_line(line.text);
        }
    }
    Ok(())
}

pub(super) fn stream_logs(
    cache: Arc<ClientCache>,
    request: LogRequest,
    sink: LogSink,
) -> BoxFuture {
    let target = Target {
        context: request.context.clone(),
        namespace: Some(request.namespace.clone()),
        kind: "Pod".to_owned(),
        name: Some(request.pod.clone()),
    };
    Box::pin(async move {
        match follow(&cache, &request, &target, &sink).await {
            Ok(()) => sink.state(StreamState::Ended),
            Err(error) => sink.state(StreamState::Failed(*error)),
        }
    })
}

async fn follow(
    cache: &ClientCache,
    request: &LogRequest,
    target: &Target,
    sink: &LogSink,
) -> Result<(), Box<QueryError>> {
    let client = cache
        .get(&request.context.0)
        .await
        .map_err(|message| Box::new(query_error(target, &message)))?;
    let api: Api<Pod> = Api::namespaced(client, &request.namespace);
    let reader = call(api.log_stream(&request.pod, &log_params(request)))
        .await
        .map_err(|e| Box::new(e.to_query_error(target)))?;
    sink.state(StreamState::Open);
    pump_lines(Box::pin(reader), MAX_LOG_LINE_BYTES, |text| sink.line(text))
        .await
        .map_err(|e| Box::new(query_error(target, &e.to_string())))
}

/// The most lines one tail read returns, whatever was asked.
pub(super) const MAX_TAIL_LINES: u32 = 1000;

/// Kube-rs parameters for a one-shot tail: no follow, the last `lines` lines.
fn tail_params(container: Option<String>, lines: u32) -> LogParams {
    LogParams {
        container,
        tail_lines: Some(i64::from(lines.min(MAX_TAIL_LINES))),
        follow: false,
        timestamps: false,
        ..LogParams::default()
    }
}

/// Keeps the last `limit` of `lines`, numbered from 1 and cleaned of control characters
/// (rule D5), the same as the sink does for a followed stream.
fn numbered_tail(lines: Vec<String>, limit: usize) -> Vec<LogLine> {
    let skip = lines.len().saturating_sub(limit);
    lines
        .into_iter()
        .skip(skip)
        .enumerate()
        .map(|(n, text)| LogLine {
            seq: u64::try_from(n).unwrap_or(u64::MAX).saturating_add(1),
            text: sanitize_log_text(text),
            from: None,
        })
        .collect()
}

/// Reads the last `lines` lines of one pod's log, once. Memory is bounded by the server's
/// `tailLines` and by [`MAX_LOG_LINE_BYTES`] per line; dropping the future closes the connection
/// (rule D4).
pub(super) fn log_tail(
    cache: Arc<ClientCache>,
    pod: &ObjectRef,
    container: Option<String>,
    lines: u32,
) -> BoxFuture<QueryResult<Vec<LogLine>>> {
    let target = Target {
        context: pod.context.clone(),
        namespace: pod.namespace.clone(),
        kind: pod.kind.as_str().to_owned(),
        name: Some(pod.name.clone()),
    };
    let (Some(namespace), ResourceKind::Pod) = (pod.namespace.clone(), pod.kind) else {
        return Box::pin(async {
            QueryResult::Unsupported {
                reason: "a log tail can be read only for a pod".to_owned(),
            }
        });
    };
    let (context, name) = (pod.context.0.clone(), pod.name.clone());
    Box::pin(async move {
        let client = match cache.get(&context).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target, &message)),
        };
        let api: Api<Pod> = Api::namespaced(client, &namespace);
        let reader = match call(api.log_stream(&name, &tail_params(container, lines))).await {
            Ok(reader) => reader,
            Err(e) => return QueryResult::Error(e.to_query_error(&target)),
        };
        let mut got = Vec::new();
        let limit = usize::try_from(lines.min(MAX_TAIL_LINES)).unwrap_or(usize::MAX);
        let mut restarting = false;
        let read = pump_lines(Box::pin(reader), MAX_LOG_LINE_BYTES, |text| {
            // The kubelet's own "container is being replaced" answer is not a log line.
            if kubecortex_core::is_kubelet_restart_line(&sanitize_log_text(text.clone())) {
                restarting = true;
                return;
            }
            got.push(text);
            // Keep memory at the limit even if the server sends more than it was asked for.
            if got.len() > limit.saturating_mul(2) {
                let drop_to = got.len().saturating_sub(limit);
                got.drain(..drop_to);
            }
        })
        .await;
        match read {
            Ok(()) if restarting && got.is_empty() => QueryResult::Unsupported {
                reason:
                    "the container is being replaced, so the kubelet has no logs for it right now"
                        .to_owned(),
            },
            Ok(()) => read_value(numbered_tail(got, limit)),
            Err(e) => QueryResult::Error(query_error(&target, &e.to_string())),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::FutureExt;
    use futures::io::{AsyncBufRead, AsyncRead, BufReader};
    use kubecortex_core::ContextId;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Poll};

    /// Reads `data` in chunks of at most `chunk` bytes, so lines span chunk boundaries.
    async fn lines_of(data: &[u8], chunk: usize, max: usize) -> Vec<String> {
        let mut lines = Vec::new();
        pump_lines(BufReader::with_capacity(chunk, data), max, |l| {
            lines.push(l);
        })
        .await
        .expect("read");
        lines
    }

    #[tokio::test]
    async fn a_line_split_across_chunks_arrives_whole() {
        // provenance: derived from the log format (the API server's `/log` response is
        // newline-delimited text, https://kubernetes.io/docs/reference/kubernetes-api/
        // workload-resources/pod-v1/#get-read-log-of-the-specified-pod, read 2026-11-29): a
        // chunk boundary is not a line boundary. CRLF ends a line too; the last line needs no
        // newline.
        let data = b"alpha\nbeta\r\ngamma";
        for chunk in [1, 2, 3, 5, 64] {
            assert_eq!(
                lines_of(data, chunk, 1024).await,
                ["alpha", "beta", "gamma"],
                "chunk {chunk}"
            );
        }
    }

    #[tokio::test]
    async fn empty_lines_are_lines_and_an_empty_stream_has_none() {
        // provenance: derived from the same format: "\n\n" is two empty lines.
        assert_eq!(lines_of(b"a\n\nb\n", 2, 64).await, ["a", "", "b"]);
        assert_eq!(lines_of(b"", 2, 64).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn bytes_that_are_not_utf8_become_replacement_characters() {
        // provenance: derived from the Unicode standard (U+FFFD REPLACEMENT CHARACTER) and
        // RFC 3629: bytes 0xFF and 0xFE never occur in UTF-8, so each is one invalid
        // sequence and becomes one U+FFFD. The stream does not end at them.
        assert_eq!(
            lines_of(b"ok \xff\xfe bad\nnext\n", 4, 64).await,
            ["ok \u{FFFD}\u{FFFD} bad", "next"]
        );
    }

    #[tokio::test]
    async fn a_character_split_across_chunks_is_not_damaged() {
        // provenance: derived from RFC 3629: U+00E9 is the two bytes C3 A9, and U+65E5 is
        // E6 97 A5. One-byte chunks split both.
        assert_eq!(
            lines_of("aé日\n".as_bytes(), 1, 64).await,
            ["a\u{e9}\u{65e5}"]
        );
    }

    #[tokio::test]
    async fn a_line_over_the_limit_is_cut_and_says_so() {
        // provenance: derived from rules D3 and D5: memory per line is bounded and the cut is
        // visible. Limit 4 bytes: "abcdefgh" keeps "abcd".
        assert_eq!(
            lines_of(b"abcdefgh\nz\n", 3, 4).await,
            [format!("abcd{TRUNCATED_NOTE}"), "z".to_owned()]
        );
    }

    /// Delivers one line, then stalls forever; records that it was dropped.
    struct Stalls {
        sent: bool,
        dropped: std::sync::Arc<AtomicBool>,
    }

    impl Drop for Stalls {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    impl AsyncRead for Stalls {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &mut [u8],
        ) -> Poll<std::io::Result<usize>> {
            Poll::Pending
        }
    }

    impl AsyncBufRead for Stalls {
        fn poll_fill_buf(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
        ) -> Poll<std::io::Result<&[u8]>> {
            if self.sent {
                Poll::Pending
            } else {
                self.sent = true;
                Poll::Ready(Ok(b"one\n"))
            }
        }

        fn consume(self: Pin<&mut Self>, _amount: usize) {}
    }

    #[test]
    fn dropping_the_future_drops_the_connection() {
        // provenance: derived from rule D4: the future owns the reader, so dropping the future
        // closes the stream; no task is left behind. `now_or_never` polls once without a clock.
        let dropped = std::sync::Arc::new(AtomicBool::new(false));
        let mut lines = Vec::new();
        {
            let reader = Stalls {
                sent: false,
                dropped: std::sync::Arc::clone(&dropped),
            };
            let pump = pump_lines(reader, 64, |l| lines.push(l));
            assert!(pump.now_or_never().is_none(), "the stream is still open");
        }
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(lines, ["one"]);
    }

    #[test]
    fn a_tail_keeps_the_newest_lines_numbered_from_one_and_clean() {
        // provenance: derived from the doc of `ClusterBackend::log_tail` and rule D5: the last N
        // lines in order, numbered from 1, with control characters (here ESC) removed, which
        // leaves the harmless text `[31m`.
        let lines = vec![
            "one".to_owned(),
            "two".to_owned(),
            "\u{1b}[31mthree".to_owned(),
        ];
        let tail = numbered_tail(lines, 2);
        assert_eq!(
            tail,
            vec![
                LogLine {
                    seq: 1,
                    text: "two".to_owned(),
                    from: None,
                },
                LogLine {
                    seq: 2,
                    text: "[31mthree".to_owned(),
                    from: None,
                },
            ]
        );
        assert_eq!(numbered_tail(Vec::new(), 5).len(), 0);
    }

    #[test]
    fn the_tail_request_does_not_follow_and_is_clamped() {
        // provenance: derived from the Kubernetes API reference for pod log query parameters
        // (`follow`, `tailLines`), read 2026-11-29; the 1000 cap is this module's own limit.
        let params = tail_params(Some("app".to_owned()), 200);
        assert!(!params.follow);
        assert_eq!(params.tail_lines, Some(200));
        assert_eq!(params.container.as_deref(), Some("app"));
        assert_eq!(tail_params(None, 5_000_000).tail_lines, Some(1000));
    }

    #[test]
    fn the_request_maps_to_follow_params() {
        // provenance: derived from the Kubernetes API reference for pod log query parameters
        // (`container`, `follow`, `previous`, `tailLines`, `timestamps`), read 2026-11-29.
        let request = LogRequest {
            context: ContextId("ctx-a".to_owned()),
            namespace: "shop".to_owned(),
            pod: "api-1".to_owned(),
            container: Some("proxy".to_owned()),
            previous: true,
            tail_lines: Some(500),
            timestamps: false,
        };
        let params = log_params(&request);
        assert_eq!(params.container.as_deref(), Some("proxy"));
        assert!(params.previous && params.follow && !params.timestamps);
        assert_eq!(params.tail_lines, Some(500));
        let params = log_params(&LogRequest {
            container: None,
            previous: false,
            tail_lines: None,
            timestamps: false,
            ..request
        });
        assert_eq!(params.container, None);
        assert!(!params.previous);
        assert_eq!(params.tail_lines, None);
    }
}
