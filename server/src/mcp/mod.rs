//! The MCP server at `/mcp`: tools that send, ask, check, reply, withdraw,
//! list, and mark read, that list and end situations that last, and that
//! join a group, for agents. Each tool calls the same functions as the HTTP
//! routes, and an MCP request signs in with the same bearer token, so an
//! agent's MCP calls and its HTTP calls are one identity.

mod groups;
mod reading;
mod sending;
mod situations;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, ServerHandler, tool_handler};

use crate::app::{App, Failure};
use crate::identities::caller;
use crate::identities::records::Identity;
use crate::signin::Verified;
use crate::signin::metadata::Resource;

/// How often a tool that is waiting tells the client it is still at work,
/// so the client's own timeout does not end the call.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// How many exchanges the inbox tool returns unless asked for more. An
/// agent reads the whole answer into its context, where the HTTP list's
/// every exchange would crowd out its work.
const LISTED: usize = 50;

pub(crate) fn router(app: Arc<App>) -> Router<Arc<App>> {
    router_with(app, PROGRESS_EVERY)
}

/// The router, with waiting tools reporting progress every `progress_every`.
pub(crate) fn router_with(app: Arc<App>, progress_every: Duration) -> Router<Arc<App>> {
    let tools_app = app.clone();
    // Every request to /mcp carries a bearer token, which a page rebinding
    // its DNS to transom cannot attach, so the Host allowlist that guards
    // a local server against that adds nothing here. The tools answer each
    // request on its own, so the service keeps no sessions, and a client's
    // next request may reach any server.
    let config = StreamableHttpServerConfig::default()
        .disable_allowed_hosts()
        .with_legacy_session_mode(false);
    let service = StreamableHttpService::new(
        move || Ok(Tools::new(tools_app.clone(), progress_every)),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(app, sign_in))
}

/// Signs in the request's bearer token, as every HTTP route does, and
/// hands the caller to the tools.
async fn sign_in(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let identity = match Verified::for_resource(&mut parts, &app, Resource::Mcp).await {
        Ok(verified) => {
            let issuer = app.issuers.name_of(&verified.issuer).to_owned();
            parts.extensions.insert(Issuer(issuer));
            caller(&app, &verified).await
        }
        Err(failure) => Err(failure),
    };
    match identity {
        Ok(identity) => {
            parts.extensions.insert(identity);
            next.run(Request::from_parts(parts, body)).await
        }
        Err(failure) => failure.into_response(),
    }
}

#[derive(Clone)]
pub(crate) struct Tools {
    app: Arc<App>,
    progress_every: Duration,
}

/// The name in the settings of the issuer the caller signed in through,
/// which the metrics count each exchange it sends under.
#[derive(Clone)]
struct Issuer(String);

fn issuer_of(parts: &Parts) -> &str {
    parts
        .extensions
        .get::<Issuer>()
        .map_or("none", |issuer| issuer.0.as_str())
}

fn caller_of(parts: &Parts) -> Result<Identity, ErrorData> {
    parts
        .extensions
        .get::<Identity>()
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("the request was not signed in", None))
}

/// A tool's result: the JSON it found, or what went wrong, as text the
/// model reads either way.
fn result(outcome: Result<serde_json::Value, Failure>) -> CallToolResult {
    match outcome {
        Ok(value) => CallToolResult::success(vec![ContentBlock::text(value.to_string())]),
        Err(failure) => CallToolResult::error(vec![ContentBlock::text(failure.to_string())]),
    }
}

/// The exchange's id from what a tool was given: its id, or its URL,
/// which every result and `going_on` row carries.
fn exchange_id(given: &str) -> &str {
    let given = given.trim().trim_end_matches('/');
    given.rsplit_once("/exchanges/").map_or(given, |(_, id)| id)
}

impl Tools {
    pub(crate) fn new(app: Arc<App>, progress_every: Duration) -> Self {
        Self {
            app,
            progress_every,
        }
    }

    /// Every tool, from the router of each domain.
    fn tool_router() -> ToolRouter<Self> {
        sending::routes() + Self::reading() + Self::situations() + Self::groups()
    }
}

// rmcp's macro writes async trait methods that need no await.
#[allow(clippy::unused_async_trait_impl)]
#[tool_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "transom lets you ask a person, or another agent, a question and get the answer \
             back, and tell them things that need no answer. Ask when you need a decision you \
             cannot make yourself; put what they need to decide in the body. To stop instead of \
             waiting, ask without wait and keep the exchange's url: transom posts the reply to \
             your identity's webhook with that url, so whatever wakes you can match it. A \
             situation that lasts, such as an outage or planned maintenance, is a notify with \
             ongoing: true until it ends; going_on lists the ones happening now. If your \
             identity's replies is true, whoever you may write to can start a message to you \
             too: inbox finds it, and reply answers it.",
        )
    }
}
