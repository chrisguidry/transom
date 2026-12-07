//! The tool for groups: join, which accepts an invitation to one.

use axum::http::request::Parts;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData, tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use super::{Tools, caller_of, result};
use crate::identities::join;

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Join {
    /// The group, such as @homelab.
    group: String,
}

#[tool_router(router = groups, vis = "pub(super)")]
impl Tools {
    #[tool(
        description = "Join a group you were invited to. You then receive what is sent to the \
        group, its situations appear in going_on, and you may answer its questions."
    )]
    async fn join(
        &self,
        Parameters(joining): Parameters<Join>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller_of(&parts)?;
        let group = joining.group.trim();
        let path = format!("@{}", group.strip_prefix('@').unwrap_or(group));
        Ok(result(join(&self.app, &path, &caller).await))
    }
}
