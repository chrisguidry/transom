# transom metrics

transom serves these series at `/metrics` on `metrics_listen`, in the
[OpenMetrics](https://openmetrics.io/) text format. The
[`troubleshoot`](SKILL.md) skill says how to read them.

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

- `method` is `GET`, `HEAD`, `POST`, `PUT`, `DELETE`, `PATCH`,
  `OPTIONS`, or `other`. `route` is the route the request matched, such
  as `/exchanges/{id}/reply`. It is empty when no route matches.
  `status` is the response's status code.
- The duration of a request that waits for a reply includes the wait.
  The duration of an event stream ends when the stream starts.
- `kind` on the exchanges is `question` or `notification`. `via` is
  `http` or `mcp`. `issuer` is the issuer's name in the settings, such
  as `authentik` for `TRANSOM_ISSUERS__AUTHENTIK__URL`, or `none` when
  transom does not know the caller's issuer.
- `state` is `replied`, `withdrawn`, `expired`, `declined`,
  `replaced`, or `ended`, for an ongoing exchange that ended.
  `transom_exchanges_created_total` counts only what senders send, so
  it leaves out the questions that `@transom` asks for consent.
  `transom_exchanges_ended_total` counts them when they end.
- `queue` on the deliveries is `webhook`, `push`, or `wake`. A dropped
  delivery failed for as long as its queue keeps trying: a day for a
  webhook, an hour for a push or a wake-up. `outcome` is one of these:
  - `delivered`.
  - `refused`: an answer that trying again does not change.
  - `unreachable`: no answer at all.
  - `busy`: an answer asking to be tried again.
  - `forgotten`: an answer that the device no longer exists. transom
    forgets the device.
- `queue` on the gauges is `webhook`, `push`, `wake`, `repeat`,
  `expiry`, `announcement`, or `lapse`. `announcement` holds the pushes
  and webhooks of an ongoing exchange's changes that no server has sent
  yet, and `lapse` holds the replies whose `for` runs out. The lag is
  how long the earliest item has been due without a server taking it.
  It stays at 0 while the maintenance pass keeps up.
- `reason` is `no_credentials`, `malformed`, `untrusted_issuer`,
  `invalid`, `issuer_unavailable`, `session_ended`, `issuer_ended`, or
  `cross_site`. `session_ended` is a session that was signed out, went
  unused too long, or whose device was forgotten. `issuer_ended` is a
  session whose issuer refused its refresh token.
- `outcome` on the refreshes is one of these:
  - `refreshed`.
  - `ended`: an `invalid_grant` that ended the session.
  - `refused`: any other error from the issuer, or an `invalid_grant`
    of a refresh token that the session had already replaced. The
    session carries on.
  - `unavailable`: transom could not reach the issuer, or the issuer
    did not answer in time. The session carries on.
- `kind` on the Redis errors is `timeout` or `connection`. Redis's own
  error replies are not counted.
