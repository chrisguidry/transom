---
name: connect-claude-ai
description: "Add a transom server to claude.ai as a custom connector, so Claude can notify you and ask you questions through transom's MCP server: allow the connector's redirects at the issuer, set public_url and the issuer's client, and enter the client in the connector's advanced settings. Use when adding transom to claude.ai or Claude's apps, or when the connector's sign-in fails."
---

# Connect transom to claude.ai

[claude.ai](https://claude.com/)'s custom connectors sign a person in to
transom's [MCP](https://modelcontextprotocol.io/) server through the
issuer that transom's browser sign-in uses. The connector then acts as
the person who signs in, under the same identity as their browser.

transom answers an MCP request without a token with a `401`. Its
`WWW-Authenticate` header names transom's OAuth protected resource
metadata, at `/.well-known/oauth-protected-resource/mcp`, and that
document names every issuer with a `client_id`.

1. At the issuer, allow transom's client to redirect to
   `https://claude.ai/api/mcp/auth_callback` and
   `https://claude.com/api/mcp/auth_callback`, as well as transom's own
   `/login/callback`.
2. Set transom's `public_url`, for example
   `TRANSOM_PUBLIC_URL=https://transom.example.com`, and give the issuer
   its `client_id` and `client_secret`. The issuer issues the
   connector's access tokens to that client, so its `audience` must
   equal the `client_id`.
3. In claude.ai, add a custom connector with the URL
   `https://transom.example.com/mcp`. Under its advanced settings, enter
   the same client ID and client secret. Issuers such as
   [Authentik](https://goauthentik.io/) do not offer dynamic client
   registration, so the connector cannot register a client of its own.

Check that transom names the issuer:

```sh
curl -sS https://transom.example.com/.well-known/oauth-protected-resource/mcp
```

The `install` skill covers the rest of an issuer's settings.
