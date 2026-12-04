---
name: connect-claude-ai
description: "Add a transom server to claude.ai as a custom connector, so Claude can notify you and ask you questions through transom's MCP server: allow the connector's redirects at the issuer, set public_url and the issuer's client, and enter the client in the connector's advanced settings. Use when adding transom to claude.ai or Claude's apps, or when the connector's sign-in fails."
---

# Connect transom to claude.ai

A [claude.ai](https://claude.com/) custom connector signs you in to
transom's [MCP](https://modelcontextprotocol.io/) server through the
issuer of transom's browser sign-in. The connector then acts as you,
under the same identity as your browser.

The connector finds the issuer on its own. transom answers an MCP
request without a token with a `401`, and its `WWW-Authenticate` header
points to `/.well-known/oauth-protected-resource/mcp`. That document
names every issuer that has a `client_id`.

1. At the issuer, allow transom's client to redirect to
   `https://claude.ai/api/mcp/auth_callback` and
   `https://claude.com/api/mcp/auth_callback`, as well as transom's own
   `/login/callback`.
2. Set transom's `public_url`, for example
   `TRANSOM_PUBLIC_URL=https://transom.example.com`, and give the issuer
   its `client_id` and `client_secret`. The issuer issues the
   connector's access tokens to that client, so the issuer's `audience`
   must equal the `client_id`.
3. In claude.ai, add a custom connector with the URL
   `https://transom.example.com/mcp`. Under its advanced settings, enter
   the same client ID and client secret. The connector cannot register
   a client of its own, because issuers such as
   [Authentik](https://goauthentik.io/) do not offer dynamic client
   registration.

Check that transom names the issuer:

```sh
curl -sS https://transom.example.com/.well-known/oauth-protected-resource/mcp
```

The [`install`](../install/SKILL.md) skill has the rest of an issuer's settings.
