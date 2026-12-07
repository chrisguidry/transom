//! The MCP server over its real transport, Streamable HTTP, spoken by hand.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::app::App;
use crate::app::testing::{TestApp, decide, request};

mod exchanges;
mod groups;
mod ongoing;

/// One MCP session, as `token`, against the app's /mcp, and the session
/// id the server gave, if it gave one.
struct Session {
    app: Arc<App>,
    router: axum::Router,
    token: String,
    id: Option<String>,
}

fn mcp(app: &Arc<App>) -> axum::Router {
    super::router_with(app.clone(), Duration::from_millis(50)).with_state(app.clone())
}

/// The JSON-RPC messages in an MCP response, which is JSON or a stream of
/// Server-Sent Events.
fn messages(body: &str) -> Vec<Value> {
    if let Ok(value) = serde_json::from_str(body) {
        return vec![value];
    }
    body.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .filter_map(|data| serde_json::from_str(data.trim()).ok())
        .collect()
}

async fn post(
    router: &axum::Router,
    token: &str,
    session: Option<&str>,
    message: &Value,
) -> (StatusCode, Option<String>, Vec<Value>) {
    let mut request = Request::post("/mcp")
        .header("host", "transom.example.com")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream");
    if let Some(session) = session {
        request = request.header("mcp-session-id", session);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::from(message.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let id = response
        .headers()
        .get("mcp-session-id")
        .map(|value| value.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, id, messages(std::str::from_utf8(&body).unwrap()))
}

impl Session {
    async fn open(app: &Arc<App>, token: &str) -> Self {
        let initialize = json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}},
        });
        let router = mcp(app);
        let (status, id, _) = post(&router, token, None, &initialize).await;
        assert_eq!(status, StatusCode::OK);
        let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        post(&router, token, id.as_deref(), &initialized).await;
        Self {
            app: app.clone(),
            router,
            token: token.to_owned(),
            id,
        }
    }

    /// Calls `tool` with `arguments`, and returns every message the call
    /// sent: progress notifications, then the result.
    async fn call_all(&self, tool: &str, arguments: Value, progress: bool) -> Vec<Value> {
        let mut params = json!({ "name": tool, "arguments": arguments });
        if progress {
            params["_meta"] = json!({ "progressToken": "waiting" });
        }
        let call = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": params });
        post(&self.router, &self.token, self.id.as_deref(), &call)
            .await
            .2
    }

    /// Calls `tool`, and returns its result's text as JSON, and whether it
    /// is an error.
    async fn call(&self, tool: &str, arguments: Value) -> (Value, bool) {
        let messages = self.call_all(tool, arguments, false).await;
        let result = &messages.last().unwrap()["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        (
            serde_json::from_str(text).unwrap_or(Value::String(text.to_owned())),
            result["isError"] == true,
        )
    }
}

async fn individual(app: &TestApp, name: &str) -> String {
    let token = app.issuer.token(&ulid::Ulid::generate().to_string());
    request(app, "PUT", &format!("/@{name}"), &token, &[], "").await;
    token
}

/// `@review-bot`, asking over MCP, and `@chris`, who has allowed it.
async fn pair() -> (TestApp, Session, String) {
    let app = TestApp::new().await;
    let agent = individual(&app, "review-bot").await;
    let chris = individual(&app, "chris").await;
    let session = Session::open(&app.app, &agent).await;
    session
        .call("notify", json!({ "to": "@chris", "summary": "hello" }))
        .await;
    decide(&app, &chris, "chris", "allow").await;
    (app, session, chris)
}

#[tokio::test]
async fn signing_in_is_required() {
    let app = TestApp::new().await;
    let (status, _, _) = post(&mcp(&app.app), "not-a-token", None, &json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// The tools the server lists, as `token` sees them.
async fn tools(app: &TestApp, token: &str) -> Vec<Value> {
    let session = Session::open(&app.app, token).await;
    let list = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" });
    let messages = post(&session.router, token, session.id.as_deref(), &list)
        .await
        .2;
    messages[0]["result"]["tools"].as_array().unwrap().clone()
}

#[tokio::test]
async fn lists_its_ten_tools() {
    let app = TestApp::new().await;
    let agent = individual(&app, "review-bot").await;
    let mut names: Vec<_> = tools(&app, &agent)
        .await
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "ask",
            "check",
            "end",
            "going_on",
            "inbox",
            "join",
            "mark_read",
            "notify",
            "reply",
            "withdraw"
        ]
    );
}

/// The names of the arguments `tool` advertises.
fn arguments(tools: &[Value], tool: &str) -> Vec<String> {
    let tool = tools.iter().find(|each| each["name"] == tool).unwrap();
    let mut names: Vec<_> = tool["inputSchema"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn only_notify_advertises_the_fields_of_a_situation() {
    let app = TestApp::new().await;
    let agent = individual(&app, "review-bot").await;
    let tools = tools(&app, &agent).await;
    let situation = ["end", "ongoing", "started", "until", "wait"].map(str::to_owned);
    let advertised = |tool| {
        let names = arguments(&tools, tool);
        situation
            .iter()
            .filter(|name| names.contains(name))
            .cloned()
            .collect::<Vec<_>>()
    };
    let lasts = |tool| {
        let tool = tools.iter().find(|each| each["name"] == tool).unwrap();
        tool["inputSchema"]["$defs"]["Choice"]["properties"]["for"].is_object()
    };
    assert_eq!(
        (
            advertised("notify"),
            advertised("ask"),
            lasts("notify"),
            lasts("ask")
        ),
        (
            ["end", "ongoing", "started", "until"]
                .map(str::to_owned)
                .to_vec(),
            vec!["wait".to_owned()],
            true,
            false
        )
    );
}
