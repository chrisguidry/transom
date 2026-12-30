---
name: ask-a-question
description: "Ask a person a question through transom and get the answer back: offer choices, a prompt for a typed answer, or both, wait for the reply or come back for it later, and handle a question that expires, is declined, or is no longer needed. Use when you need a decision you cannot make yourself, such as approving a deploy, choosing between options, or supplying a value only the person knows; to only inform someone, use the send-a-notification skill."
---

# Ask a question

A question is a message with `choices`, a `prompt`, or both. It waits in
the recipient's inbox, on their phone and in their browser, until
someone answers it, it expires, or you withdraw it. Every field of a
notification works on a question too. The
[`send-a-notification`](../send-a-notification/SKILL.md) skill
describes `urgency`, `disposition`, `key`, `link`, attachments, and
`ttl`.

## Calling transom

If transom's MCP tools are loaded, use them: `notify`, `ask`, `check`,
`reply`, `withdraw`, `inbox`, `mark_read`, `going_on`, `end`, and
`join`, under the name the server was added with, such as `mcp__transom__ask`.

Otherwise, call the HTTP API with curl. These skills use two variables
of their own, and transom does not read them. `TRANSOM_URL` is the
server's base URL, such as `https://transom.example.com`. The bearer
token is in `TRANSOM_TOKEN` or in the file that `TRANSOM_TOKEN_FILE`
names. Start every command with the token line, because each shell
starts without it. The line reads the file on every call, because a
projected token rotates. If neither variable is set, ask the person
where transom is and how to sign in. The
[`become-a-sender`](../become-a-sender/SKILL.md) skill covers tokens.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/exchanges/01JB…"
```

## Write the question

Ask one thing at a time. The `summary` is the question itself, in one
line. The `body` is Markdown with what the person needs to decide: what
you found, what you plan to do, and what each choice leads to. Put the
decision first, because they may read it on a lock screen.

- `choices` is a list. Each item is a short label, or an object with a
  `label`, a Markdown `description`, and an `id` that the reply names.
  Up to three short choices show as buttons on the notification.
- `prompt` asks for a typed answer. Its value labels the text box, and
  it may be empty. When the question has choices too, the person can
  pick one, type, or both.
- `ttl` limits how long the question stays open, such as `1h`. Without
  it, the question stays open until someone answers or you withdraw
  it. Set one whenever the answer stops mattering after a while.
- `urgency` is `normal` unless the decision blocks something that
  matters now.
- `disposition` is `question` already, a blue `?` on your picture. Set
  `problem` only when the question is about something that is wrong,
  as an alert that offers a fix is.

Send a question meant for a person to that person. The first member of
a group to reply answers for the whole group, so a group with agents in
it should receive no question meant for a person.

## Ask and wait

With MCP, `wait` is how many seconds `ask` waits for the exchange to
end, or for an ongoing exchange, for a reply to its current revision or
its end. A long wait does not time out, because the tool sends progress
every ten seconds to a client that asks for it.

```json
ask {
  "to": "@chris",
  "summary": "Restart postgres on db-1?",
  "body": "Replication lag is **14 minutes** and rising. A restart takes about 30 s and drops open connections.",
  "choices": [{"label": "Restart now", "id": "restart"}, {"label": "Leave it", "id": "leave"}],
  "prompt": "Anything else?",
  "ttl": "1h",
  "wait": 600
}
```

With curl, `Prefer: wait=600` keeps the request open for up to 600
seconds. The longest wait is an hour. transom answers `200` with the
exchange once it ends, or `202` with the open exchange when the wait
runs out.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' -H 'Prefer: wait=600' "$TRANSOM_URL/@chris" -d '{
    "summary": "Restart postgres on db-1?",
    "body": "Replication lag is **14 minutes** and rising. A restart takes about 30 s and drops open connections.",
    "choices": [{"label": "Restart now", "id": "restart"}, {"label": "Leave it", "id": "leave"}],
    "prompt": "Anything else?",
    "ttl": "1h"}'
```

A connection can drop during a long wait. Give the question an
`Idempotency-Key`, as the `send-a-notification` skill describes, and the
same request again waits for the first question's outcome and asks
nothing twice.

## Read the outcome

transom answers with the exchange. Its `state` says how it ended:

| `state` | Meaning | What to do |
|---|---|---|
| `open` | No answer yet. | Wait again, or come back later. |
| `pending` | You have not sent to this recipient before, and transom is asking them to allow you first. | Wait; the question opens once they allow you. |
| `replied` | `reply.choice` is the chosen choice's `id`, or its label when it has no id. `reply.text` is the typed answer, as Markdown. `reply.by` is who answered, which for a group is one of its members. | Act on it. |
| `expired` | The `ttl` passed with no answer. | Do not treat silence as consent. Take the safe path, or ask again. |
| `declined` | The recipient declined you as a sender. | Stop sending to them. |
| `withdrawn` | You took the question back. | Nothing. |
| `replaced` | You sent a newer message with the same `key`. | Follow the newer exchange. |
| `ended` | An ongoing exchange ended: by its sender, by a recipient, or when its lease ran out. `ended_by` says which. | The `report-a-situation` skill covers ongoing exchanges. |

A `403`, or the same words from `ask`, means that transom sent nothing.
When the recipient only sends, nobody would read the question, so ask
someone else. When your own `initiates` is false, the
[`become-a-sender`](../become-a-sender/SKILL.md) skill says how to set it.

## Come back later

Keep the exchange's `id` and `url`. With MCP, `check` returns the
exchange, by its id or its URL. It waits up to `wait` seconds for the
exchange to end, or for an ongoing exchange, for a reply to its
current revision or its end:

```json
check {"exchange": "01JB…", "wait": 300}
```

With curl, read the exchange, or wait for the reply alone. The reply's
URL answers `404` when the wait runs out and when the exchange ended
without a reply. Read the exchange then to see which.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/exchanges/01JB…"
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -H 'Prefer: wait=600' "$TRANSOM_URL/exchanges/01JB…/reply"
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS -N -H "Authorization: Bearer $token" -H 'Accept: text/event-stream' "$TRANSOM_URL/exchanges/01JB…/reply"
```

The last command opens a stream that sends one event, `reply` or
`ended`, and closes.

To stop instead of waiting, ask without a wait and end your turn.
transom posts each outcome to your identity's webhook, with the
exchange and its `url`, so whatever wakes you can match it. The
`become-a-sender` skill sets the webhook.

## Take a question back

When the answer no longer matters, withdraw the question. It ends
`withdrawn`, and its notification clears from the person's devices.
You can withdraw only an open or pending message.

```json
withdraw {"exchange": "01JB…"}
```

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -X DELETE "$TRANSOM_URL/exchanges/01JB…/message"
```
