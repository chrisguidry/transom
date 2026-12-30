//! The tools a sender uses: ask, notify, and withdraw. A send goes
//! through the same path as a POST to a name, so a send with the key of
//! an open ongoing exchange updates or ends it here too.

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use axum::http::request::Parts;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Tools, caller_of, exchange_id, issuer_of, result};
use crate::app::Failure;
use crate::exchanges::attachments::Attachment;
use crate::exchanges::fields::{Document, Fields};
use crate::exchanges::ongoing::posting::{self, Posted, Sending};
use crate::exchanges::{legs, view};
use crate::identities::records::Identity;
use crate::identities::{Resolved, moved_to, resolve};
use crate::metrics::Via;

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Ask {
    /// Who to ask: a name such as @chris or @household.
    to: String,
    /// How many seconds to wait for the reply before returning. Without it,
    /// the tool returns at once, and the reply reaches your webhook.
    wait: Option<u64>,
    #[serde(flatten)]
    message: Document,
}

/// The sending tools, with what only an ongoing exchange takes left out
/// of what `ask` advertises: the fields of a situation, and a choice's
/// `for`. A situation that lasts is told with `notify`, and an agent that
/// sees them on both tools has to work out which to use.
pub(super) fn routes() -> ToolRouter<Tools> {
    let mut router = Tools::sending();
    // The router always has `ask`, and its schema always has properties
    // and a Choice; each Option is only the type of a lookup.
    let _ = router.map.get_mut("ask").map(|ask| {
        let schema = Arc::make_mut(&mut ask.attr.input_schema);
        let situation = crate::exchanges::ongoing::situation::NAMES;
        let _ = schema
            .get_mut("properties")
            .and_then(Value::as_object_mut)
            .map(|properties| properties.retain(|name, _| !situation.contains(&name.as_str())));
        let _ = schema
            .get_mut("$defs")
            .and_then(|defs| defs.pointer_mut("/Choice/properties"))
            .and_then(Value::as_object_mut)
            .map(|choice| choice.remove("for"));
    });
    router
}

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Notify {
    /// Who to tell: a name such as @chris or @household.
    to: String,
    /// Accepted and ignored, for agents that learned `notify` when it
    /// listed `wait`; `check` waits on an exchange.
    #[serde(rename = "wait")]
    #[schemars(skip)]
    _wait: Option<serde_json::Value>,
    #[serde(flatten)]
    message: Document,
}

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Withdraw {
    /// The exchange's id or URL.
    exchange: String,
}

impl Tools {
    /// Sends `document` from `caller` to `to`: a message, or the start, an
    /// update, or the end of an ongoing exchange.
    pub(super) async fn send(
        &self,
        caller: &Identity,
        issuer: &str,
        to: &str,
        mut document: Document,
    ) -> Result<Posted, Failure> {
        let refused = |reason| Failure::new(StatusCode::BAD_REQUEST, reason);
        let attachments = document.take_attachments().map_err(refused)?;
        let fields = Fields::try_from(document).map_err(refused)?;
        self.post_to(caller, issuer, to, fields, attachments).await
    }

    /// Sends `fields`, with `attachments`, from `caller` to `to`.
    pub(super) async fn post_to(
        &self,
        caller: &Identity,
        issuer: &str,
        to: &str,
        fields: Fields,
        attachments: Vec<Attachment>,
    ) -> Result<Posted, Failure> {
        let recipient = match resolve(&self.app, to).await? {
            Resolved::Current(identity) => identity,
            Resolved::Moved(redirect) => {
                let now = moved_to(&redirect);
                return Err(Failure::new(
                    StatusCode::NOT_FOUND,
                    format!("{to} is now {now}"),
                ));
            }
        };
        let sending = Sending {
            sender: caller,
            recipient: &recipient,
            exchange: None,
            issuer,
            via: Via::Mcp,
            once: None,
        };
        posting::post(&self.app, &sending, fields, attachments).await
    }
}

/// What a send that did `posted` answers, as `viewer` sees it.
pub(super) async fn answer(
    tools: &Tools,
    posted: Posted,
    viewer: &str,
) -> Result<serde_json::Value, Failure> {
    match posted {
        Posted::Sent(exchange)
        | Posted::Started(exchange)
        | Posted::Updated(exchange)
        | Posted::Ended(exchange) => view(&tools.app, &exchange, viewer).await,
        Posted::Ignored => Ok(json!({ "applied": false })),
        Posted::NothingToEnd => Ok(json!({ "ended": false })),
    }
}

#[tool_router(router = sending, vis = "pub(super)")]
impl Tools {
    #[tool(
        description = "Ask someone a question and, if you like, wait for the reply. \
        Offer choices, a prompt for a typed answer, or both. Ask one thing at a time, and put \
        what the person needs to decide in the body. Use this to interrupt someone for a decision; \
        use notify to inform them."
    )]
    async fn ask(
        &self,
        Parameters(ask): Parameters<Ask>,
        Extension(parts): Extension<Parts>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let outcome = async {
            let posted = self
                .send(&caller, issuer_of(&parts), &ask.to, ask.message)
                .await?;
            match (posted, ask.wait) {
                (
                    Posted::Sent(exchange) | Posted::Started(exchange) | Posted::Updated(exchange),
                    Some(seconds),
                ) => {
                    self.wait_for_outcome(
                        &exchange.id,
                        &caller.id,
                        Duration::from_secs(seconds),
                        &context,
                    )
                    .await
                }
                (posted, _) => answer(self, posted, &caller.id).await,
            }
        };
        Ok(result(outcome.await))
    }

    #[tool(
        description = "Tell someone something that needs no answer, such as a finished task. \
        For a situation that lasts, such as an outage or an hour of maintenance, send ongoing: \
        true with a key. It stays in going_on until you end it, a recipient ends it, or its \
        lease runs out. Send again with the key to update it: the update replaces the whole \
        message, so repeat what the body should keep, and renews the lease. A send to a group \
        you are not a member of waits until the group allows you."
    )]
    async fn notify(
        &self,
        Parameters(notify): Parameters<Notify>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let outcome = async {
            let posted = self
                .send(&caller, issuer_of(&parts), &notify.to, notify.message)
                .await?;
            answer(self, posted, &caller.id).await
        };
        Ok(result(outcome.await))
    }

    #[tool(
        description = "Take back a message you sent in error, or a question that no longer \
        needs an answer. To say a situation is over, use end."
    )]
    async fn withdraw(
        &self,
        Parameters(withdraw): Parameters<Withdraw>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let outcome = async {
            let id = exchange_id(&withdraw.exchange);
            let exchange = legs::withdraw_as(&self.app, &caller.id, id).await?;
            view(&self.app, &exchange, &caller.id).await
        };
        Ok(result(outcome.await))
    }
}
