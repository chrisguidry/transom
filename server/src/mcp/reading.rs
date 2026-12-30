//! The tools that read and answer what reached you: check, reply, inbox,
//! and `mark_read`.

use std::time::Duration;

use axum::http::request::Parts;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ProgressNotificationParam};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use super::{LISTED, Tools, caller_of, exchange_id, result};
use crate::app::Failure;
use crate::exchanges::listing::{Filters, inbox};
use crate::exchanges::marking::{self, Marking};
use crate::exchanges::reading::Replied;
use crate::exchanges::{legs, sending, view, visible};

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Check {
    /// The exchange's id or URL.
    exchange: String,
    /// How many seconds to wait for its outcome before returning: a
    /// reply, or its end. For an ongoing situation, a reply to its latest
    /// revision or its end, so one call waits out a disruption.
    wait: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
pub(crate) struct ReplyTo {
    /// The exchange's id or URL.
    exchange: String,
    /// The id or label of one of its choices.
    choice: Option<String>,
    /// A typed reply.
    text: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Inbox {
    /// Only exchanges in this state: pending, open, replied, expired,
    /// withdrawn, declined, replaced, or ended.
    state: Option<String>,
    /// Only questions, or only notifications.
    question: Option<bool>,
    /// Only what you have, or have not, read. False also lists what you
    /// sent that no one has answered, which has no read field.
    read: Option<bool>,
    /// How many to return, newest first: 50 unless you say.
    limit: Option<usize>,
}

impl Tools {
    /// Waits up to `wait` for the exchange's outcome, telling the client it
    /// is still waiting as it goes.
    pub(super) async fn wait_for_outcome(
        &self,
        id: &str,
        viewer: &str,
        wait: Duration,
        context: &RequestContext<RoleServer>,
    ) -> Result<serde_json::Value, Failure> {
        let token = context.meta.get_progress_token();
        let mut waited = Duration::ZERO;
        // A server that stops returns the exchange as it stands, for the
        // client to check again on another server.
        while waited < wait && !self.app.stopping.is_cancelled() {
            let step = self.progress_every.min(wait.saturating_sub(waited));
            if let Some(exchange) = sending::until_outcome(&self.app, id, step).await? {
                return view(&self.app, &exchange, viewer).await;
            }
            waited += step;
            if let Some(token) = token.clone() {
                let progress = ProgressNotificationParam::new(token, waited.as_secs_f64())
                    .with_total(wait.as_secs_f64())
                    .with_message("waiting for a reply or the end");
                let _ = context.peer.notify_progress(progress).await;
            }
        }
        view(&self.app, &visible(&self.app, id, viewer).await?, viewer).await
    }
}

#[tool_router(router = reading, vis = "pub(super)")]
impl Tools {
    #[tool(
        description = "Read one exchange whole: its message, state, and reply. With wait, wait \
        for a reply or its end; for an ongoing situation, for a reply to its latest revision or \
        its end."
    )]
    async fn check(
        &self,
        Parameters(check): Parameters<Check>,
        Extension(parts): Extension<Parts>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let outcome = async {
            let id = exchange_id(&check.exchange);
            let exchange = visible(&self.app, id, &caller.id).await?;
            match check.wait {
                Some(seconds) if !exchange.state.is_final() => {
                    self.wait_for_outcome(
                        &exchange.id,
                        &caller.id,
                        Duration::from_secs(seconds),
                        &context,
                    )
                    .await
                }
                _ => view(&self.app, &exchange, &caller.id).await,
            }
        };
        Ok(result(outcome.await))
    }

    #[tool(
        description = "Answer a question sent to you, by a person or an agent, with one of its \
        choices, text, or both. Text is Markdown. An empty prompt asks for text without saying \
        what for: read the message and answer it. A message without choices or a prompt asks \
        nothing and takes no reply."
    )]
    async fn reply(
        &self,
        Parameters(reply): Parameters<ReplyTo>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let outcome = async {
            let replied = Replied {
                choice: reply.choice,
                text: reply.text,
                revision: None,
            };
            let id = exchange_id(&reply.exchange);
            let exchange = legs::reply_as(&self.app, &caller.id, id, replied, false).await?;
            view(&self.app, &exchange, &caller.id).await
        };
        Ok(result(outcome.await))
    }

    #[tool(
        description = "List your exchanges, sent and received, newest first. People start \
        messages too: state open with question true finds what someone asked you, which has \
        waiting: true until you reply. One you sent has read: false once someone answers it, \
        until you mark it read."
    )]
    async fn inbox(
        &self,
        Parameters(filters): Parameters<Inbox>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let filters = Filters {
            state: filters.state,
            read: filters.read,
            question: filters.question,
            limit: filters.limit.or(Some(LISTED)),
            ..Filters::default()
        };
        let outcome = async {
            Ok(serde_json::json!({ "exchanges": inbox(&self.app, &caller, &filters).await? }))
        };
        Ok(result(outcome.await))
    }

    #[tool(
        description = "Mark exchanges read, those you received and the answers to those you \
        sent: by their ids, or every one up to a time."
    )]
    async fn mark_read(
        &self,
        Parameters(marking): Parameters<Marking>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let outcome = async {
            let read = marking::mark_read(&self.app, &caller, marking).await?;
            Ok(serde_json::json!({ "read": read }))
        };
        Ok(result(outcome.await))
    }
}
