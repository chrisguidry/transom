//! The tools for situations that last: `going_on`, which lists them, and
//! end. An agent starts and updates one with `notify`.

use axum::http::StatusCode;
use axum::http::request::Parts;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData, tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::sending::answer;
use super::{LISTED, Tools, caller_of, exchange_id, issuer_of, result};
use crate::app::Failure;
use crate::exchanges::fields::Fields;
use crate::exchanges::listing::{Filters, inbox};
use crate::exchanges::ongoing::ending;
use crate::exchanges::view;
use crate::identities::records::Identity;

#[derive(Deserialize, JsonSchema)]
pub(crate) struct GoingOn {
    /// A time, such as 2026-12-04T14:00:00Z: also list the situations
    /// that ended after it, to see what was going on when something
    /// happened.
    since: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub(crate) struct End {
    /// The exchange's id or URL. Its sender or any recipient may end it.
    exchange: Option<String>,
    /// For a situation you sent, in place of exchange: who you sent it
    /// to, with key.
    to: Option<String>,
    /// The key you sent it with.
    key: Option<String>,
    /// The sender's final summary, such as "Resolved after 38m". A
    /// problem ends as resolved.
    summary: Option<String>,
    /// The sender's final body; without it the body stays.
    body: Option<String>,
}

/// The fields of a view that a row of `going_on` keeps: enough to decide
/// whether the situation matters, without its body, which `check` reads.
const ROW: [&str; 8] = [
    "url", "state", "from", "to", "started", "updated", "expires", "until",
];
const ROW_MESSAGE: [&str; 4] = ["summary", "disposition", "urgency", "key"];

/// A short row for one situation, from its whole view.
fn row(view: &Value) -> Value {
    let mut row = json!({});
    for field in ROW {
        row[field] = view.get(field).cloned().unwrap_or(Value::Null);
    }
    for field in ROW_MESSAGE {
        row[field] = view["message"].get(field).cloned().unwrap_or(Value::Null);
    }
    if !view["ended"].is_null() {
        row["ended"] = view["ended"].clone();
        row["ended_by"] = view["ended_by"].clone();
    }
    row
}

impl Tools {
    /// Ends a situation as `end` names it, as `caller`, who signed in
    /// through `issuer`.
    async fn end_named(&self, caller: &Identity, issuer: &str, end: End) -> Result<Value, Failure> {
        let fields = Fields {
            summary: end.summary,
            body: end.body,
            ..Fields::default()
        };
        match (end.exchange, end.to, end.key) {
            (Some(exchange), None, None) => {
                let id = exchange_id(&exchange);
                match ending::end_as(&self.app, caller, id, fields, issuer).await? {
                    Some(exchange) => view(&self.app, &exchange, &caller.id).await,
                    None => Ok(json!({ "ended": false })),
                }
            }
            (None, Some(to), Some(key)) => {
                let mut fields = Fields {
                    key: Some(key),
                    ..fields
                };
                fields.situation.end = Some(true);
                let posted = self
                    .post_to(caller, issuer, &to, fields, Vec::new())
                    .await?;
                answer(self, posted, &caller.id).await
            }
            _ => Err(Failure::new(
                StatusCode::BAD_REQUEST,
                "end names a situation by exchange, or by to and key",
            )),
        }
    }
}

#[tool_router(router = situations, vis = "pub(super)")]
impl Tools {
    #[tool(
        description = "What is going on now: situations that have started and not ended, sent \
        by you, to you, or to a group you are in, such as an outage or planned maintenance. \
        Check it before disruptive work. One short row each; check reads the whole message."
    )]
    async fn going_on(
        &self,
        Parameters(going_on): Parameters<GoingOn>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let filters = Filters {
            state: going_on.since.is_none().then(|| "open".to_owned()),
            ongoing: Some(true),
            ended_after: going_on.since,
            limit: Some(LISTED),
            ..Filters::default()
        };
        let outcome = async {
            let rows: Vec<Value> = inbox(&self.app, &caller, &filters)
                .await?
                .iter()
                // A withdrawn exchange was sent in error, and a held one
                // never reached its recipients: neither was going on.
                .filter(|view| view["state"] == "open" || view["state"] == "ended")
                .map(row)
                .collect();
            Ok(json!({ "going_on": rows }))
        };
        Ok(result(outcome.await))
    }

    #[tool(
        description = "End a situation that lasts, for everyone it was sent to. A recipient \
        ends it by exchange alone; its sender may also give a final summary and body. A later \
        notify with its key starts a new one."
    )]
    async fn end(
        &self,
        Parameters(end): Parameters<End>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        Ok(result(
            self.end_named(&caller, issuer_of(&parts), end).await,
        ))
    }
}
