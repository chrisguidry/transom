# transom metrics

The series that transom serves at `/metrics` on `metrics_listen`, in the
[OpenMetrics](https://openmetrics.io/) text format. The `troubleshoot`
skill says how to read them.

| Series | Type | Labels |
|---|---|---|
| `transom_build_info` | gauge, always 1 | `version`: the release, or `dev` |
| `transom_http_requests_total` | counter | `method`, `route`, `status` |
| `transom_http_request_duration_seconds` | histogram | `method`, `route` |
| `transom_exchanges_created_total` | counter | `kind`, `issuer`, `via` |
| `transom_exchanges_ended_total` | counter | `kind`, `state` |
| `transom_delivery_attempts_total` | counter | `queue`, `outcome` |
| `transom_deliveries_dropped_total` | counter | `queue` |
| `transom_queue_items` | gauge | `queue` |
| `transom_queue_lag_seconds` | gauge | `queue` |
| `transom_maintenance_failures_total` | counter | none |
| `transom_signin_failures_total` | counter | `reason`, `issuer` |
| `transom_session_refreshes_total` | counter | `outcome`, `issuer` |
| `transom_redis_errors_total` | counter | `kind` |
| `transom_subscriptions` | gauge | none |

The labels take these values:

- `method` is `GET`, `HEAD`, `POST`, `PUT`, `DELETE`, `PATCH`,
  `OPTIONS`, or `other`. `route` is the route the request matched, such
  as `/exchanges/{id}/reply`, or empty for a path no route matches.
  `status` is the response's status code. The duration of a request that
  waits for a reply includes the wait, and an event stream's ends when
  the stream starts.
- `kind` on the exchanges is `question` or `notification`. `issuer` is
  the issuer's name in the settings, such as `authentik` for
  `TRANSOM_ISSUERS__AUTHENTIK__URL`, or `none` when the caller's issuer
  is not known. `via` is `http` or `mcp`.
- `state` is `replied`, `withdrawn`, `expired`, `declined`, or
  `replaced`. The questions that `@transom` asks for consent are counted
  when they end, but they are not counted in
  `transom_exchanges_created_total`, which counts what senders send.
- `queue` on the deliveries is `webhook`, `push`, or `wake`. `outcome`
  is `delivered`; `refused`, an answer that trying again does not
  change; `unreachable`, no answer at all; `busy`, an answer asking to
  be tried again; or `forgotten`, an answer that the device no longer
  exists, which transom forgets. A dropped delivery failed for as long
  as its queue keeps trying: a day for a webhook, an hour for a push or
  a wake-up.
- `queue` on the gauges is `webhook`, `push`, `wake`, `repeat`, or
  `expiry`. The lag is how long the earliest item has been due without a
  server taking it, and stays at 0 while the maintenance pass keeps up.
- `reason` is `no_credentials`, `malformed`, `untrusted_issuer`,
  `invalid`, `issuer_unavailable`, `session_ended`, `issuer_ended`, or
  `cross_site`. `session_ended` is a session that was signed out, went
  unused too long, or whose device was forgotten, and `issuer_ended`
  one whose issuer refused its refresh token.
- `outcome` on the refreshes is `refreshed`; `ended`, an
  `invalid_grant` that ended the session; `refused`, any other error
  from the issuer, or an `invalid_grant` of a refresh token the session
  had already replaced, after which the session carries on; or
  `unavailable`, an issuer that could not be reached or did not answer
  in time, after which the session carries on too.
- `kind` on the Redis errors is `timeout` or `connection`. Redis's own
  error replies are not counted.
