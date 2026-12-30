---
name: send-a-notification
description: "Tell a person something through transom that needs no answer: a finished task, a status change, an alert, or its resolution. Covers choosing an urgency honestly, a disposition that says whether it is a problem or a resolution, a key so a later message replaces an earlier one, links with titles, a Markdown body, images, and a time to live. Use when work should reach someone's phone or browser and nobody has to decide anything; to ask for a decision, use the ask-a-question skill; for a situation that lasts until it ends, such as an outage, use the report-a-situation skill."
---

# Send a notification

A notification is a message with no choices and no prompt. It reaches
the recipient's phone and browsers, and it takes no reply. To hear
back, ask a question, as the
[`ask-a-question`](../ask-a-question/SKILL.md) skill describes. A
message needs a `summary`, a `body`, or both.

A notification is about a moment. When it is about a situation that
lasts, such as an alert that fires until it resolves, or maintenance
until 15:00, send it as an ongoing exchange instead, as the
[`report-a-situation`](../report-a-situation/SKILL.md) skill describes.
It then shows as going on until it ends, and the end updates it in
place.

## Calling transom

If transom's MCP tools are loaded, use them: `notify`, `ask`, `check`,
`reply`, `withdraw`, `inbox`, `mark_read`, `going_on`, `end`, and
`join`, under the name the server was added with, such as `mcp__transom__notify`.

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
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/@chris" -d "Backup finished in 4m"
```

A recipient is a name with its `@`, such as `@chris`. A group such as
`@household` sends the message to every member. transom answers `201`
with the exchange's `id`, `url`, and `state`.

transom does not push a message to its sender, so a message to your
own identity notifies no one. When the MCP tools signed in as the
person you are writing to, send with curl and your own token.

## Choose the urgency

| Urgency | What the person gets | Use it for |
|---|---|---|
| `very-low` | Silent, in the phone's shade only; no browser notification. | A record they may look at later. |
| `low` | Silent, with an icon in the phone's status bar. | Routine results, and an alert's resolution. |
| `normal` | A notification with sound. The default. | Work finished that they are waiting on. |
| `high` | A heads-up notification with sound, kept up in the browser. | Something broken that they should look at soon. |
| `urgent` | Rings through Do Not Disturb on a phone that allows it, and rings again 5, 15, and 30 minutes after it arrives until someone reads or answers it. | Something that needs a person now, even asleep: an outage, data at risk. |

Pick the lowest urgency that is true. A person who is woken for
something that could wait stops trusting `urgent`. Most of an agent's
messages are `low` or `normal`.

## Say what kind of news it is

The `disposition` shows as a badge on your identity's picture, in the
inbox and on the notification. The recipient scans a list of messages
by it. It does not change how transom delivers the message, which only
the urgency decides.

| Disposition | Badge | Use it for |
|---|---|---|
| `problem` | Red, `!` | Something is wrong: a failed run, an alert that fires, an error you could not get past. |
| `resolved` | Green, check mark | A problem you reported earlier has ended. Send it with the problem's `key`. An ongoing problem that ends without a disposition becomes `resolved` by itself. |
| `question` | Blue, `?` | Something needs an answer. A message with choices or a prompt is one already. |
| `informational` | None | Anything else: finished work, a status, a record. The default. |

Leave out `disposition` for ordinary news. Never put an emoji in the
summary to show the kind of news. Set `problem` only when something is wrong, not
for work that finished with a note. Set `resolved` only for the end of
a problem, not for any success.

## Send one

With MCP:

```json
notify {
  "to": "@chris",
  "summary": "Nightly backup finished",
  "body": "Wrote **412 GB** to the NAS in 4m 12s. No errors.",
  "urgency": "low",
  "link": [{"href": "https://grafana.example.com/d/backups", "title": "Backup dashboard"}],
  "ttl": "1d"
}
```

With curl, as JSON:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' "$TRANSOM_URL/@chris" -d '{
    "summary": "Nightly backup finished",
    "body": "Wrote **412 GB** to the NAS in 4m 12s. No errors.",
    "urgency": "low",
    "link": [{"href": "https://grafana.example.com/d/backups", "title": "Backup dashboard"}],
    "ttl": "1d"}'
```

The same fields work as headers on a plain-text body, which is the
message's `body`:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -H 'Summary: Nightly backup finished' -H 'Urgency: low' \
  -H 'Link: <https://grafana.example.com/d/backups>; rel="related"; title="Backup dashboard"' \
  "$TRANSOM_URL/@chris" -d "Wrote 412 GB to the NAS in 4m 12s."
```

Use JSON when a value has non-ASCII text or a newline. Use it also
when the body could read as a form, such as `summary=…&ttl=…`. transom
reads a form body whose names are all message fields as those fields.

- `summary` is the one line the notification shows. Say plainly what
  happened.
- `body` is Markdown.
- `link` is a list. Each item is a URL, or an object with `href`,
  `rel`, and a `title` that labels the link's button, such as "View
  run". transom accepts only `http` and `https` URLs.
- `ttl` is how long the message stays open: seconds, or a duration such
  as `90m`, `1h`, or `2d`. Once it passes, the exchange ends `expired`.
- `metadata` is a map of strings. It comes back to you with the
  exchange, and the recipient never sees it.

## Replace an earlier message with a key

A `key` names what the message is about, such as an alert's
fingerprint or a job's name. A new message from you to the same
recipient with the same key replaces the earlier one while it is open.
When the earlier one is an open ongoing exchange, the new message
updates it instead, as the `report-a-situation` skill describes.
The earlier exchange ends `replaced`, and the new one names it in
`replaces`. The recipient's devices show one notification for the key.

Send a resolution at `low`, so it updates quietly, and with the
disposition `resolved`, so its badge turns to the check mark.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -H 'Urgency: high' -H 'Disposition: problem' -H 'Key: disk-full-nas' \
  -H 'Summary: The NAS disk is 97% full' \
  "$TRANSOM_URL/@chris" -d "The backup volume will fill in about 2 hours."
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -H 'Urgency: low' -H 'Disposition: resolved' -H 'Key: disk-full-nas' \
  -H 'Summary: The NAS disk is back to 71%' \
  "$TRANSOM_URL/@chris" -d "Pruned old snapshots."
```

With MCP, pass `"key": "disk-full-nas"` and `"disposition": "problem"`
or `"resolved"` to `notify`.

## Attach images

A message can have up to 10 PNG, JPEG, GIF, or WebP images, at most
5 MiB each and 20 MiB in all. The body shows an image inline when it
names the image, as `![the graph](disk.png)`. The expanded
notification shows the first image.

With curl, send a multipart form. Each file part is an attachment,
named by its file name:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -F summary="The NAS disk is filling" -F body="![the last day](disk.png)" \
  -F attachments=@disk.png "$TRANSOM_URL/@chris"
```

With MCP, or in a JSON body, each attachment is a `name` and its bytes
in base64 as `data`:

```json
notify {
  "to": "@chris",
  "summary": "The NAS disk is filling",
  "body": "![the last day](disk.png)",
  "attachments": [{"name": "disk.png", "data": "iVBORw0KGgo…"}]
}
```

## Send again without sending twice

When a send fails and you cannot tell whether transom took it, such as
after a timeout, send it again with the same `Idempotency-Key`. transom
does what the first one asked once, and answers the second with the
first one's exchange and status. Make a new key for each message, and
give it on the first try:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  --max-time 30 --retry 3 --retry-connrefused -H 'Idempotency-Key: backup-2026-11-05' \
  "$TRANSOM_URL/@chris" -d "Backup finished in 4m"
```

A key is 1 to 64 printable ASCII characters. It is yours alone, and
transom keeps it for 7 days. It names the send, whatever the second
one says, so a different message needs a different key. It works with
every kind of body, on a question, and on an ongoing exchange. A send
that transom refused, such as with a `400`, leaves its key unused. The
MCP tools take no key. This is not the message's `key`, which replaces
an earlier message with a new one.

## If it does not arrive

Read the exchange's `state`:

- `open`: delivered.
- `pending`: you have not sent to this recipient before, and transom is
  asking them to allow you. The `become-a-sender` skill covers consent.
- `declined`: the recipient declined you as a sender.

A `404` means no one has that name. A `403` means that the recipient
only sends and reads no messages, or that you start no exchanges; the
answer says which, and nothing was sent. The
[`become-a-sender`](../become-a-sender/SKILL.md) skill covers both
settings. A `400` says which field is
wrong. A `401` means the token is missing, expired, or from an issuer
that transom does not trust.
