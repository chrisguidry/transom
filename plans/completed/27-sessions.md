# 27, Sessions

Built on 2026-11-26. Recorded on 2026-12-04 from `README.md`, section
"Sessions", and the commit that built it, e2ff3e3. The test results
were not recorded.

## Problem

A session could end on the server while its client kept running for
weeks without noticing. The desktop app's live feed kept delivering
notifications after its session was gone, and Android treated a `401`
as a failure to retry. The web's htmx requests followed a redirect to
the sign-in page and took it for success, so replies were dropped as
sent. And concurrent requests that each refreshed with the same
refresh token ended a session that one of them had just refreshed,
because an issuer that rotates refresh tokens refused all but one.

## The contract

A browser signs in to transom with a session cookie, and the apps with a
session token that starts with `transom_`; both are sessions transom
holds on the server. A client that holds one can rely on this:

- A session ends on the server: when its holder signs out, when its
  issuer refuses to refresh it, when it goes unused for 30 days (a
  browser) or a year (the app), or when the app's device is forgotten.
- Every API request made with a session that has ended is answered
  with `401`, a `WWW-Authenticate` challenge with `realm="transom"` and
  `error="invalid_token"`, and a JSON body such as
  `{"error": "your session has ended; sign in again", "code": "session_ended"}`.
  `code` is one of the `reason` values of `transom_signin_failures_total`,
  which [plan 26](26-metrics.md) lists, such as `session_ended` or `issuer_ended`. A request for a page
  is sent to sign in instead: a page load with a `303` to `/login`, and
  an htmx request, which carries `HX-Request`, with a `401` whose
  `HX-Redirect` names `/login` and the page to come back to.
- A `401` with transom's realm means the session is over: sign the
  person in again, and do not retry. A `401` without that realm, as a
  proxy may send, and a `408`, `429`, `5xx`, or network error, are
  transient: retry with a backoff. A `403` is about permission, not
  the session.
- An event stream opened with a session, the live feed at
  `/@{name}/exchanges` or an exchange's at `/exchanges/{id}`, closes
  when the session ends, with no event of its own. Reconnecting gets
  the `401`.
- When a session ends by signing out, by its issuer, or by its device
  being forgotten, each browser it registered for notifications gets one
  last push, `{"event": "signed-out"}`, and each phone that wakes by FCM
  one last wake-up. Then transom forgets those devices. A session that
  expires unused tells no device; transom forgets its devices before it
  next sends them anything.

A client that signs in with a token from an issuer, as an agent or an
MCP client does, holds no session: on a `401` it gets a new token from
its issuer.
