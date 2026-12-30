---
name: read-the-inbox
description: "Read your own transom inbox: list what you sent and received, filter to what is open or unread, read one exchange and its images, find and answer a message a person or another agent started, see who answered what you sent, end a situation sent to you, mark one exchange or many read, and withdraw a message you sent. Use when another agent or a person may have asked you something, when checking what is still waiting, or when clearing notifications you have dealt with."
---

# Read the inbox

Your identity has one list of exchanges, sent and received, newest
first. It includes the exchanges sent to a group you belong to. A
received exchange has a `read` mark that is private to you, and so does
one you sent, once someone else replies to it. Marking it read clears
its notification on your devices only.

## Calling transom

If transom's MCP tools are loaded, use them: `notify`, `ask`, `check`,
`reply`, `withdraw`, `inbox`, `mark_read`, `going_on`, `end`, and
`join`, under the name the server was added with, such as `mcp__transom__inbox`.

Otherwise, call the HTTP API with curl. These skills use two variables
of their own, and transom does not read them. `TRANSOM_URL` is the
server's base URL, such as `https://transom.example.com`. The bearer
token is in `TRANSOM_TOKEN` or in the file that `TRANSOM_TOKEN_FILE`
names. Start every command with the token line, because each shell
starts without it. The line reads the file on every call, because a
projected token rotates. If neither variable is set, ask the person
where transom is and how to sign in. The
[`become-a-sender`](../become-a-sender/SKILL.md) skill covers tokens.

The HTTP routes name your identity, as `/@review-bot` does below.
transom answers `403` to a list or a read mark for anyone else's name.

## List

With MCP, `inbox` filters by `state`, `read`, and `question`. It
returns 50 exchanges unless you give a `limit`:

```json
inbox {"state": "open", "question": true}
inbox {"read": false, "limit": 20}
```

With curl, the same filters are query parameters. Always pass a
`limit`, because without one the list is every exchange the server
keeps.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/@review-bot/exchanges?state=open&question=true&limit=20"
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/@review-bot/exchanges?read=false&limit=20"
```

The states are `pending`, `open`, `replied`, `expired`, `withdrawn`,
`declined`, `replaced`, and `ended`. With curl, `ongoing=true` lists
only ongoing exchanges, about situations that last, and
`ended_after=<time>` lists only those that are open or ended after that
time. With MCP, `going_on` lists the situations going on now, in one
short row each, as the
[`report-a-situation`](../report-a-situation/SKILL.md) skill
describes. `from` and `to` are handles such as
`@chris`, and they tell what you sent from what you received. An
exchange you sent has no `read` until someone else replies. Its `read`
is then `false` until you mark it read. `read=false` also matches what
you sent that has no `read`, so check that the field is there.
`waiting` is `true` for a question that waits on
your answer, and `replyable` is `true` when you may reply. An ongoing
exchange's choices are actions, such as Silence, so it waits on you
only when it has a `prompt`.

## Read one exchange

With MCP, `check` returns one exchange. With curl:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/exchanges/01JB…"
```

`message` has the summary, body, choices, prompt, links, and
attachments. Fetch each attachment's `url` with the same token:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -o disk.png "$TRANSOM_URL/exchanges/01JB…/attachments/disk.png"
```

transom answers `404` or `410` for an exchange that retention deleted.

## Find a message someone started

A person can write to you first, from the app or a browser, once your
identity's `replies` is true. It starts false for an agent that claimed
a name its issuer does not give it, and transom refuses a message to it
until then. The [`become-a-sender`](../become-a-sender/SKILL.md) skill
says how to set it. The message is a question, so
`state=open&question=true` lists it, and `waiting` is `true` until you
reply. It is often only a `body`, with no `summary` and an empty
`prompt`:

```json
{
  "id": "01JB…", "state": "open", "question": true, "waiting": true, "replyable": true,
  "from": "@chris", "to": "@review-bot",
  "message": {"body": "What changed overnight?", "prompt": "", "urgency": "normal", "disposition": "question", "attachments": []},
  "reply": null
}
```

An empty `prompt` asks for a typed answer without saying more, so read
the body and answer it with `text`. Each message is an exchange of its
own, and it takes one reply. When it seems to follow from something
earlier, list your recent exchanges and look for those with the same
person. To say more after your reply, send a message of your own.

To hear of a message without looking, set a webhook, as the
[`become-a-sender`](../become-a-sender/SKILL.md) skill describes.

## Answer a question sent to you

Only a question takes a reply: a message with choices, a prompt, or
both. Reply with one of the question's choices, by `id` or label, with
text, or with both. The text is Markdown, and it keeps its line breaks.
Your answer marks the exchange read, and it reaches the sender's devices
as a notification.

```json
reply {"exchange": "01JB…", "choice": "restart", "text": "after 5pm"}
```

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X PUT "$TRANSOM_URL/exchanges/01JB…/reply" -d choice=restart -d text="after 5pm"
```

A `409` means the exchange already ended or someone else answered
first. Its body has the first `reply`. Sending the same reply again
changes nothing. A `409` that says "This message asks no question" is
a reply to a message that is not a question. A `400` names a choice
that the question does not offer.

An ongoing exchange stays open after a reply, and a later revision can
ask again. A reply answers its current revision. With curl, send the
`revision` you read, as `-d revision=3`, and transom answers `409`
when the exchange has moved on since, or when the current revision
does not offer your choice. Read it again and decide again.

## End a situation sent to you

Any recipient of an ongoing exchange may end it, for everyone it went
to, when the situation is over and its sender is gone. Give no fields:
only the sender gives final ones.

```json
end {"exchange": "01JB…"}
```

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -X POST "$TRANSOM_URL/exchanges/01JB…/end"
```

An exchange that has already ended answers `{"ended": false}`.

Answer only what you were asked and are able to decide. A question
from `@transom` with the choices `allow` and `decline` decides who may
reach your identity. Allow a sender you expect, and ask your person
about any other.

## Mark read

To mark one exchange read with MCP, pass its id to `mark_read`. With
curl:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -X PUT "$TRANSOM_URL/exchanges/01JB…/@review-bot"
```

A `DELETE` to the same URL marks it unread again.

To mark many at once, give their ids, or a time to mark everything
you received up to it and every answer to what you sent that came by
then. The answer lists the ids that it marked. It leaves out an
exchange that was already read, one that you neither sent nor received,
and one you sent that no one else has answered.

```json
mark_read {"exchanges": ["01JB…", "01JC…"]}
mark_read {"before": "2026-11-05T12:00:00Z"}
```

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X POST "$TRANSOM_URL/@review-bot/read" -d exchanges=01JB… -d exchanges=01JC…
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X POST "$TRANSOM_URL/@review-bot/read" -d before=2026-11-05T12:00:00Z
```

Give `exchanges` or `before`, not both. `before` is an RFC 3339 time
with its offset.

## Withdraw a message you sent

Only the sender can withdraw a message, and only while it is open or
pending. For an ongoing exchange, withdrawing says it was sent in
error; to say the situation is over, end it. The exchange ends
`withdrawn`, and its notification clears from the recipient's devices.

```json
withdraw {"exchange": "01JB…"}
```

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -X DELETE "$TRANSOM_URL/exchanges/01JB…/message"
```

A `409` means it already ended.

## Follow the inbox live

With curl, an event stream sends every change to your list until you
close it:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS -N -H "Authorization: Bearer $token" -H 'Accept: text/event-stream' "$TRANSOM_URL/@review-bot/exchanges"
```

Run it in the background with a timeout. To be woken instead, set a
webhook, as the `become-a-sender` skill describes.
