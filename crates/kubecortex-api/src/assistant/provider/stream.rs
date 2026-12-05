//! One streamed model round: the request for each provider kind, the server-sent-event framing,
//! and the rule that a stream that ends without a terminal item is an error, not a short reply.

use super::HttpProvider;
use futures::StreamExt;
use kubecortex_core::AssistantError;
use kubecortex_llm::client::SseDecoder;
use kubecortex_llm::{ProviderKind, StreamItem, ToolDef, Turn, anthropic, gemini, openai};
use std::sync::atomic::Ordering;

/// The pure parser for the provider's stream format.
enum Parser {
    Anthropic(anthropic::Stream),
    OpenAi(openai::Stream),
    Gemini(gemini::Stream),
}

impl Parser {
    fn push(&mut self, data: &str) -> Vec<StreamItem> {
        match self {
            Self::Anthropic(s) => s.push(data),
            Self::OpenAi(s) => s.push(data),
            Self::Gemini(s) => s.push(data),
        }
    }
}

impl HttpProvider {
    /// The address, body and parser for one round. Provenance of the addresses and bodies:
    /// `pending` (KubeCortex's builders at the pinned rev, not checked against the vendors' docs).
    fn round_request(
        &self,
        turns: &[Turn],
        tools: &[ToolDef],
    ) -> (String, serde_json::Value, Parser) {
        let model = self.model.as_str();
        let system = self.system.as_str();
        match self.kind {
            ProviderKind::Anthropic => (
                format!("{}/v1/messages", self.base),
                anthropic::build_request(model, self.max_tokens, system, turns, tools),
                Parser::Anthropic(anthropic::Stream::new()),
            ),
            ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => (
                format!("{}/chat/completions", self.base),
                openai::build_request(model, system, turns, tools),
                Parser::OpenAi(openai::Stream::new()),
            ),
            ProviderKind::Gemini => (
                format!(
                    "{}/v1beta/models/{model}:streamGenerateContent?alt=sse",
                    self.base
                ),
                gemini::build_request(system, turns, tools),
                Parser::Gemini(gemini::Stream::for_round(
                    self.gemini_round.fetch_add(1, Ordering::Relaxed),
                )),
            ),
        }
    }

    /// Streams one round, handing each item to `on_item`. Ends in `Ok` only when the provider
    /// signalled the end of its reply or reported an error item.
    pub(super) async fn run_turn(
        &self,
        turns: &[Turn],
        tools: &[ToolDef],
        on_item: &mut (dyn FnMut(StreamItem) + Send),
    ) -> Result<(), AssistantError> {
        let key = self.key().await?;
        let (url, body, mut parser) = self.round_request(turns, tools);
        let response = self.send(self.http.post(url).json(&body), key).await?;
        let mut decoder = SseDecoder::new();
        let mut chunks = response.bytes_stream();
        let mut finished = false;
        while let Some(chunk) = chunks.next().await {
            let bytes = match chunk {
                Ok(bytes) => bytes,
                // A reply that was whole when the break came is kept; one that was not is not.
                Err(_) if finished => break,
                Err(e) => {
                    return Err(AssistantError::provider_failed(
                        None,
                        if e.is_timeout() {
                            "the provider stopped sending the reply"
                        } else {
                            "the connection broke while the reply was streaming"
                        },
                    ));
                }
            };
            for data in decoder.push(&bytes) {
                for item in parser.push(&data) {
                    // A provider's error item can echo what it was sent.
                    let item = match (item, key) {
                        (StreamItem::Error(text), Some(key)) => {
                            StreamItem::Error(key.redact(&text))
                        }
                        (item, _) => item,
                    };
                    finished |= matches!(item, StreamItem::Done(_) | StreamItem::Error(_));
                    on_item(item);
                }
            }
        }
        if finished {
            Ok(())
        } else {
            Err(AssistantError::provider_failed(
                None,
                "the provider's stream ended before the reply was finished",
            ))
        }
    }
}
