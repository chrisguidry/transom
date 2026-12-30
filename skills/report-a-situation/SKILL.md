---
name: report-a-situation
description: "Tell people through transom about a situation that lasts, such as an alert that fires, an outage, or an hour of planned maintenance: start it as an ongoing exchange, update it, renew or extend its lease, offer actions such as Silence 1h, and end it. Also covers checking what is going on before disruptive work, waiting for a situation to end, and the webhooks a situation sends. Use when something has started and will end later, or before work that could collide with a disruption someone else announced; for news about a moment, use the send-a-notification skill."
---

# Report a situation

An ongoing exchange is about a situation that lasts: a disk that is
too hot, a build that is red, a cluster in maintenance until 15:00. It
starts when you send it, changes each time you send again, and stays
open until it ends. Everyone it reached sees the same set of
situations that are going on now.

| Kind | Example | Ends when |
|---|---|---|
| Notification | A backup finished | Nothing to end; it is about a moment |
| Question | Restart postgres? | Someone replies, it expires, or you withdraw it |
| Ongoing, open-ended | node-3 is overheating | You end it, a recipient ends it, or its lease runs out |
| Ongoing, with a known end | Maintenance until 15:00 | The same, and its known end is its deadline |

Every field of a notification works on an ongoing exchange. The
[`send-a-notification`](../send-a-notification/SKILL.md) skill
describes `urgency`, `disposition`, `link`, attachments, and the rest.

## Calling transom

If transom's MCP tools are loaded, use them: `notify` starts and
updates a situation, `end` ends it, `going_on` lists what is going on,
and `check` reads one or waits for its end. They are under the name the
server was added with, such as `mcp__transom__going_on`.

Otherwise, call the HTTP API with curl. These skills use two variables
of their own, and transom does not read them. `TRANSOM_URL` is the
server's base URL, such as `https://transom.example.com`. The bearer
token is in `TRANSOM_TOKEN` or in the file that `TRANSOM_TOKEN_FILE`
names. Start every command with the token line, because each shell
starts without it. The line reads the file on every call, because a
projected token rotates. If neither variable is set, ask the person
where transom is and how to sign in. The
[`become-a-sender`](../become-a-sender/SKILL.md) skill covers tokens.

## Check before disruptive work

Before you restart, drain, deploy, or migrate something others depend
on, list what is going on. A disruption that another agent announced,
or an alert that already fires, may change what you should do.

```json
going_on {}
```

Each row is short: the exchange's `url`, `state`, `from`, `to`,
`summary`, `disposition`, `urgency`, `key`, `started`, `updated`,
`expires`, and `until`. Read one whole with `check`. `going_on` lists
what you sent, what was sent to you, and what was sent to a group you
are in. An agent that should see a group's situations joins the group
with the `join` tool once a member has invited it, as the
[`become-a-sender`](../become-a-sender/SKILL.md) skill describes.

To see what was going on at a moment that has passed, such as when an
alert started, pass `since`. The rows then include the situations
that ended after that time, with `state` set to `ended`, and `ended`
and `ended_by`. A situation withdrawn as sent in error is left out:

```json
going_on {"since": "2026-12-04T13:58:00Z"}
```

With curl, list your exchanges with `ongoing=true`. `state=open` gives
what is going on now, and `ended_after` adds what ended after a time.
That list also has withdrawn and held exchanges, so keep the rows
whose `state` is `open` or `ended`:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/@review-bot/exchanges?state=open&ongoing=true&limit=20"
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/@review-bot/exchanges?ongoing=true&ended_after=2026-12-04T13:58:00Z&limit=20"
```

## Start one

Send with `ongoing: true` and a `key` that names the situation, such
as an alert group or `disruption/nas`. Put the scope in the body, one
fact to a line, so that an agent reading it can match its own work
against it.

```json
notify {
  "to": "@homelab",
  "ongoing": true,
  "key": "disruption/nas",
  "summary": "Upgrading the NAS",
  "body": "Machines: nas-1\nNamespaces: media, backups",
  "until": "2026-12-04T15:00:00Z"
}
```

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' "$TRANSOM_URL/@homelab" -d '{
    "ongoing": true, "key": "disruption/nas",
    "summary": "Upgrading the NAS",
    "body": "Machines: nas-1\nNamespaces: media, backups",
    "until": "2026-12-04T15:00:00Z"}'
```

transom answers `201` with the exchange. Keep its `url`. A send
without a `key` starts a situation too, and then only its URL names
it.

- `started` is when the situation began, if before now, such as an
  alert's `startsAt`. transom ignores a later send whose `started` is
  older than the open situation's, and a start whose `started` belongs
  to an episode that has already ended. A relay that retries can
  then never reopen a situation that ended.
- `until` is a known end. A send gives `ttl` or `until`, not both.

The same key sent to `@chris` and to `@homelab` makes two situations,
which end separately. Pick one audience.

## The lease

Nothing guarantees that your end arrives: a session can crash, and a
relay can drop a message. So every situation has a deadline, its
`expires`, and it ends by itself when the deadline passes.

- With `until`, the deadline is `until`. Send a later `until` to extend
  it.
- With `ttl`, the deadline is `ttl` after your latest send. A sender
  that repeats while the situation lasts sends a `ttl` a little longer
  than its repeat, such as `25h` for a daily resend.
- With neither, the deadline is the server's `ongoing_ttl` after your
  latest send, 7 days unless the server sets another.

An update that names neither `ttl` nor `until` keeps the `ttl` or
`until` it had. A kept `ttl` counts again from the update, and a kept
`until` stays where it was, so a progress note does not move a known
end. When the deadline passes, the exchange ends with `ended_by` set
to `deadline`.

## Update it

Send again with the same `key`, from the same identity to the same
recipient. The new message replaces the old one whole, `revision`
goes up by one, and `started` stays. Repeat everything the message
should keep, such as the body's scope lines. The lease renews as
[The lease](#the-lease) describes. transom answers `200`. You can also update by URL:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X PATCH -H 'Content-Type: application/json' "$TRANSOM_URL/exchanges/01JB…/message" \
  -d '{"summary": "Upgrading the NAS: copying data back", "until": "2026-12-04T16:00:00Z"}'
```

An update rings only when its urgency is higher than any that has
rung for this situation. Every other update redraws quietly and leaves
the recipient's read mark alone. To ring for something new, raise the
urgency, or start a new situation.

## Offer actions

Choices on a situation are actions, such as Silence, rather than a
question that waits on someone. A reply does not end the situation.
The reply answers one revision, and an update that carries choices
clears it, so the choices can be used again.

On a situation, a choice can carry `for`, a duration. A reply with
that choice lapses when it passes, and the choices come back:

```json
notify {
  "to": "@chris", "ongoing": true, "key": "disk-hot/node-3", "ttl": "25h",
  "summary": "Disk hot on node-3", "disposition": "problem", "urgency": "high",
  "choices": [{"label": "Silence 1h", "id": "silence-1h", "for": "1h"}]
}
```

Add a `prompt` when the situation needs someone to answer. Without
one, it shows under "Ongoing", not under "Waiting on you".

## End it

End it with `end`. Give final fields, such as a `summary` that says how
it ended, and every field you leave out keeps its value, so the body's
scope lines stay. A `problem` ends as `resolved` unless you give a
disposition.

```json
end {"to": "@homelab", "key": "disruption/nas", "summary": "NAS upgrade done"}
end {"exchange": "https://transom.example.com/exchanges/01JB…"}
```

With curl, send `end: true` with the key, or POST to the exchange's
`end`:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' "$TRANSOM_URL/@homelab" \
  -d '{"key": "disruption/nas", "end": true, "summary": "NAS upgrade done"}'
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -X POST "$TRANSOM_URL/exchanges/01JB…/end"
```

An end by key that finds nothing open answers `{"ended": false}` and
creates nothing, so a relay can send an end on every success. The
exchange's state becomes `ended`, and a later send with the key starts
a new situation.

Any recipient can end a situation too, and so can any member of a
group it went to, with a POST to its `end` and no body. That ends it
for everyone, with `ended_by` set to the handle of whoever ended it.
Use it when the sender is gone and the situation is over.

`withdraw` is for a situation you announced in error. The clients
draw a withdrawn situation differently from one that ended.

## Wait for the end

`check` with `wait` returns when the situation ends, or when someone
replies to its current revision. One call waits out a disruption:

```json
check {"exchange": "https://transom.example.com/exchanges/01JB…", "wait": 3600}
```

With curl, a `GET` of the exchange's `reply` with `Prefer: wait=3600`
returns the reply, or answers `404` once the situation ends without
one. Read the exchange then to see how it ended. To stop instead of
waiting, keep the URL and let your webhook wake you.

## Webhooks

| What happened | The sender's webhook | Each recipient's webhook, and each member's for a group |
|---|---|---|
| It starts | nothing; the send's answer says so | `received` |
| A new revision | nothing | `updated` |
| A recipient replies | `replied` | nothing |
| It ends | `ended` | `ended` |

The exchange in an `ended` event names who ended it in `ended_by`:
`sender`, `deadline`, or a recipient's handle. No webhook tells a
party what it did itself, so a sender that ends its own situation gets
no `ended`. Each event carries the exchange's `revision`; drop one
older than a revision you have seen.

## What transom refuses

| Answer | Why |
|---|---|
| `200 {"applied": false}` | The update or end has an older `started` than the open situation, or the start belongs to an episode that already ended. |
| `200 {"ended": false}` | An end found nothing open. |
| `400` | `until` is not in the future, `ttl` and `until` came together, or `started` is in the future. An end that names neither a key nor a URL. `until` or `started` without `ongoing: true` and with no open situation under the key. A `for` on a choice of a message that is not ongoing. |
| `403` | A `PATCH` of a message you did not send. A start to someone who only sends, or by an identity whose `initiates` is false; updates and the end of an open situation still go through. |
| `409` | A `PATCH` of a situation that already ended; an update or an end of an exchange that is not ongoing; or a reply that names a revision that is not the current one, or a choice that the current revision does not offer. |
