---
name: troubleshoot
description: "Find out why a transom server misbehaves from its health check, its log, and its Prometheus metrics: Redis that cannot be reached, sign-ins that fail, webhooks, pushes, and wake-ups that are not delivered, queues that fall behind, and an ongoing exchange that does not end or ring. Gives the log's lines, the metrics and their labels, and a PodMonitor that scrapes them. Use when transom answers 503, a person or an agent cannot sign in, a webhook or a notification does not arrive, or when setting up monitoring and alerts for transom."
---

# Troubleshoot transom

## The health check

`GET /healthz` answers `200` and `ok` while transom can reach Redis, and
`503` and `Redis is unreachable` while it cannot.

```sh
curl -sS -w ' %{http_code}\n' https://transom.example.com/healthz
```

## The log

transom logs one line to stderr for each request and one for each
webhook and push it delivers. A request's line has the path, the
status, the caller's issuer and subject, and the reason for a failure.
transom never logs a query, a header, a body, or a push endpoint.
`RUST_LOG=debug` adds the health checks.

```
INFO request{method=PUT path=/exchanges/01M90T2CN8PMBK22752YS3TPKG/reply route=/exchanges/{id}/reply issuer="https://auth.example.com/application/o/transom/" subject="u-1"}: transom::logs: answered status=200 ms=10
```

## Metrics

Set `metrics_listen`, such as `TRANSOM_METRICS_LISTEN=0.0.0.0:9090`, and
transom serves [Prometheus](https://prometheus.io/) metrics at
`/metrics` on that address. Without it, transom serves no metrics. The
port that people reach never serves them. Keep the metrics address out
of any `Service` or proxy that the public reaches.

Each server counts only what it did, so sum a counter across servers.
transom reads the queue gauges from Redis at each scrape, so every
server reports the same values. Take their `max` in a query. While
Redis is down, the response leaves out the queue gauges.

[`metrics.md`](metrics.md) lists every series, its labels, and the
values of each label.

With the [prometheus-operator](https://prometheus-operator.dev/), a
`PodMonitor` scrapes a container port named `metrics`:

```yaml
apiVersion: monitoring.coreos.com/v1
kind: PodMonitor
metadata:
  name: transom
spec:
  selector:
    matchLabels:
      app: transom
  podMetricsEndpoints:
    - port: metrics
```

## What to look at

| Symptom | Where to look |
|---|---|
| `/healthz` answers `503` | Redis: the `transom_redis_errors_total` counter, by `kind`. |
| A person or an agent cannot sign in | `transom_signin_failures_total` by `reason` and `issuer`. `untrusted_issuer` is a token from an issuer that the settings do not name, `invalid` a token that the issuer's keys or claims reject or that has no string at the issuer's `subject_claim`, and `issuer_unavailable` an issuer that transom could not reach. |
| A client was signed out | `transom_session_refreshes_total` with `outcome="ended"`: the issuer refused the session's refresh token. |
| A webhook, push, or wake-up does not arrive | `transom_delivery_attempts_total` by `queue` and `outcome`, and `transom_deliveries_dropped_total`. The log has one line for each delivery. |
| Messages arrive late | `transom_queue_lag_seconds` by `queue`. It stays at 0 while the maintenance pass keeps up. |
| An ongoing exchange stays open after its sender stopped | Its `expires`, the lease: each send under its key renews it, and it ends there with `ended_by` set to `deadline`. The `expiry` queue's lag. |
| An update to an ongoing exchange does not ring | Nothing is wrong. An update rings only when its urgency is higher than any that has rung for the exchange, and every other update redraws quietly. |
| A webhook about an ongoing exchange does not arrive | No webhook tells a party what it did itself, so a sender gets no `ended` for its own end. The [`report-a-situation`](../report-a-situation/SKILL.md) skill lists who gets which event. |
