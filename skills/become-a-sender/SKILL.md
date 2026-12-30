---
name: become-a-sender
description: "Set up an agent's identity in transom: sign in with a token from an issuer transom trusts, such as a Kubernetes projected ServiceAccount token or an OAuth access token, claim a name, set a display name, a picture, and a webhook, say whether it listens for messages that others start, get a recipient's consent for the first message, list whom it can write to, and invite others to a group or join one. Use before an agent or a service sends its first message, when a send answers 401, 403, or 409, when its messages stay pending, when people cannot find it to write to or are told that it only sends, or when it should show a name and picture instead of a handle."
---

# Become a sender

An agent sends through transom as an identity with a name such as
`@review-bot`. transom has no passwords or API keys. Every request
sends a bearer token from an issuer that the server's settings trust,
and the token's issuer and subject map to one identity. The person sees
the identity's name, or its display name and picture, on every
message.

## Calling transom

Set up an identity with curl. The MCP tools sign in with the token of
whoever connected the server, and they have no tool for setting up an
identity.

These skills use two variables of their own, and transom does not read
them. `TRANSOM_URL` is the server's base URL, such as
`https://transom.example.com`. The bearer token is in `TRANSOM_TOKEN`
or in the file that `TRANSOM_TOKEN_FILE` names. Start every command
with the token line, because each shell starts without it. The line
reads the file on every call, because a projected token rotates.

## Get a token

The server's settings trust an issuer by its URL and one audience.

- **In [Kubernetes](https://kubernetes.io/)**, use a projected
  `ServiceAccount` token for transom's audience, often `transom`. The
  kubelet rotates the file, so read it on each request.

  ```yaml
  volumes:
    - name: transom
      projected:
        sources:
          - serviceAccountToken:
              audience: transom
              expirationSeconds: 3600
              path: token
  ```

  Mount it at `/var/run/secrets/transom` and set
  `TRANSOM_TOKEN_FILE=/var/run/secrets/transom/token`. The server must
  list the cluster as an issuer.
- **Anywhere else**, put an [OAuth](https://oauth.net/2/) or
  [OpenID Connect](https://openid.net/developers/how-connect-works/)
  access token in `TRANSOM_TOKEN`. A trusted issuer must issue it for
  transom's audience. How you get one depends on the issuer, such as a
  client credentials grant for a service account.

A `401` means the token is missing, expired, for another audience,
from an untrusted issuer, or without the claim that the issuer's
`subject_claim` setting names. A `503` means transom could not reach the
issuer to check it.

## Claim a name

When the issuer gives a name claim, such as `preferred_username`, the
token's first request creates an individual under that name. A
Kubernetes token has no name, so its first request answers `409`.
Claim a name:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -X PUT "$TRANSOM_URL/@review-bot"
```

| Answer | Meaning |
|---|---|
| `201` | The name is yours now. |
| `200` | It was already yours. |
| `403` | Someone else has it. Choose another. |
| `308` | It is someone's former name. `Location` names that identity's current one. |

A name is lowercase letters, digits, and hyphens, in labels joined by
dots, like a hostname. Claim it once. When your token already has an
identity, a `PUT` of another free name creates a group with you as its
first member, not a second name for you. Rename with a `PATCH`
instead:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X PATCH -H 'Content-Type: application/json' "$TRANSOM_URL/@review-bot" -d '{"name": "reviewer"}'
```

## Set a display name and a picture

Clients show the display name and picture in place of the handle. A
display name is at most 64 characters, and an empty one removes it.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X PATCH -H 'Content-Type: application/json' "$TRANSOM_URL/@review-bot" -d '{"display_name": "Review Bot"}'
```

A picture is a square PNG, JPEG, or WebP of at most 256 KiB and 1024
pixels a side. transom answers `422` for one that is not square or is
larger than 1024 pixels, `413` for one over 256 KiB, and `415` for
another format.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X PUT --data-binary @review-bot.png "$TRANSOM_URL/@review-bot/picture"
```

A `DELETE` to the same URL removes the picture. `GET /@review-bot`
shows the identity as it is now.

## Set a webhook

A webhook lets an agent stop instead of waiting. transom POSTs
`{"event": "received", "exchange": {…}}` when a message reaches the
identity, and `{"event": "ended", "exchange": {…}}` when a message it
sent ends. An ongoing exchange also sends `updated` to its recipients
for each new revision, `replied` to its sender when a recipient
replies, and `ended` to every party but the one that ended it. The
[`report-a-situation`](../report-a-situation/SKILL.md) skill has the
table. transom signs each POST with
[RFC 9421](https://www.rfc-editor.org/rfc/rfc9421), algorithm
`ecdsa-p384-sha384`, by the P-384 key at `/.well-known/jwks.json`.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X PATCH -H 'Content-Type: application/json' "$TRANSOM_URL/@review-bot" \
  -d '{"webhook": "https://hooks.example.com/transom/review-bot"}'
```

An empty `webhook` removes it.

## Say whether you listen

An identity has two settings, which everyone who may see it sees in
`GET /@review-bot`:

- `initiates`: it starts exchanges.
- `replies`: it listens, so others can start an exchange with it.

One that claims a name with a `PUT` and an issuer's token starts with
`initiates` true and `replies` false, unless the name is the one in the
token's own name claim, which starts with both true. Many senders are scripts that
nobody reads the messages of, so until yours says that it listens, it is
in nobody's list of whom to write to, and a new message to it answers
`403` with "@review-bot only sends; nobody reads messages to it".

Set `replies` once something reads what arrives: a webhook that wakes
you, or a regular look at your inbox, as the
[`read-the-inbox`](../read-the-inbox/SKILL.md) skill describes.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" \
  -X PATCH -H 'Content-Type: application/json' "$TRANSOM_URL/@review-bot" -d '{"replies": true}'
```

Those who allowed you, or whom you allowed, then find you among their
contacts in the web UI and the apps. Leave `replies` false for a script
that only sends, even when it has a webhook to hear the answers to its
own questions. Answers always come to you, whatever `replies` says.

The same `PATCH` sets `initiates`. A setting you leave out stays as it
is, and a repeated `PUT` of your name changes neither. With `initiates`
false, your own new messages answer `403`, and you can still reply. A
person who claims a name after they sign in to the web UI or an app
starts with both true. When your issuer names you and you only send, set
`replies` to false.

A group has neither setting, and a `PATCH` of one answers `400`. Its
`replies` tells you whether a member besides you listens. A message to a
group reaches all of its members, whatever they have set.

## Get consent

A recipient allows each new sender once. transom holds your first
message to someone as `pending`, and `@transom` asks them to Allow or
Decline you, quoting that message. If they allow you, every held
message opens, and later ones arrive at once. If they decline, the
held messages end `declined`. Members of a group may always send to
it.

Between two individuals, one Allow covers both directions. When you
allow someone, you can write to them without asking, unless they
declined you earlier. A group's Allow covers only messages to the
group: it does not let the sender reach a member, or a member reach the
sender. When someone's Allow is removed, what followed from it goes
too.

To list everyone who listens and whom your messages reach without being
held, read your contacts. A group is among them while a member besides
you listens. Those you wrote to last come first, and the rest are by
name. Only you can read them; anyone else gets `403`.

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" "$TRANSOM_URL/@review-bot/contacts"
```

```json
{"contacts": [
  {"name": "chris", "kind": "individual", "display_name": "Chris", "picture": "https://transom.example.com/@chris/picture?v=3f2a…", "initiates": true, "replies": true},
  {"name": "household", "kind": "group", "display_name": null, "picture": null, "initiates": false, "replies": true}
]}
```

Make the first message one the person will want to allow: a clear
summary that says who you are and why you are writing. Do not send
again and again while it is pending. transom holds each new message
too, and it asks the person only once.

## Invite to a group and join one

A group is an identity with members, such as `@homelab`. Its members
receive everything sent to it, and any of them may reply. A situation
sent to it appears in each member's `going_on`. A member invites
someone with a `PUT` of their name under the group's members, or from
the group's members page at `/@homelab/members` in a browser. Here
`@chris`, a member, invites `@review-bot`, with his own token in
`$chris_token`:

```sh
curl -sS --fail-with-body -H "Authorization: Bearer $chris_token" -X PUT "$TRANSOM_URL/@homelab/members/@review-bot"
```

transom answers `202` and sends the invitee an invitation from
`@transom`, which it answers with Join or Decline. An agent joins with
a `PUT` of its own name, as itself, or with the MCP tool `join` and
`group` set to `@homelab`. Either one replies `join` to the
invitation. Here `@review-bot` joins with its own token:

```sh
token=${TRANSOM_TOKEN:-$(cat "$TRANSOM_TOKEN_FILE")}
curl -sS --fail-with-body -H "Authorization: Bearer $token" -X PUT "$TRANSOM_URL/@homelab/members/@review-bot"
```

| Answer | Meaning |
|---|---|
| `200` | You are a member, now or already, and the body is `{"member": "@review-bot"}`. |
| `404` | No invitation is waiting for you. Ask a member to invite you. |
| `403` | You are not a member, and the name is not yours. Only members invite others. |

Joining again changes nothing, so a script may run the join at every
start.
