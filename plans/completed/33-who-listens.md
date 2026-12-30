# 33, Who listens

Proposed and built on 2026-12-30. The tests passed, as "Tests"
describes.

## Problem

Since [plan 32](32-start-a-message.md) a person can start a message to
an agent, and `GET /@{name}/contacts` lists everyone they allowed. Many
of those are scripts that only send, such as a deploy notifier or an
alert relay. The server takes a message to one and shows it as sent, and
nobody ever reads it.

A webhook does not tell the two apart. A relay can have one only to hear
the answers to its own questions. Only the sender knows whether it
reads what others start, so it has to say.

## Design

Every individual has two settings:

- `initiates`: it starts exchanges.
- `replies`: it listens, so others can start an exchange with it.

Both are part of an identity's description, so whoever may see an
identity sees them: in `GET /@{name}`, in the answers to `PUT` and
`PATCH`, and in the contacts. `PATCH /@{name}` sets either, by the same
people who may change its display name and webhook, and a setting left
out stays as it is.

```sh
curl transom/@deploys                                     # {"name": "deploys", …, "initiates": true, "replies": false}
curl -X PATCH transom/@review-bot -d '{"replies": true}'  # it listens now
curl -d "Hello?" transom/@deploys                         # 403 {"error": "@deploys only sends; nobody reads messages to it"}
```

### What each identity starts with

| Made by | `initiates` | `replies` |
|---|---|---|
| The issuer's name claim, at the first request | true | true |
| `PUT /@{name}` signed in to a session | true | true |
| `PUT /@{name}` with an issuer's token, of the name in its own name claim | true | true |
| `PUT /@{name}` with an issuer's token, of any other name | true | false |
| Before this was built | true | true |

A token whose issuer names it `alice` makes the same `@alice` whether its
first request is a `GET` or a `PUT /@alice`. The two read the name claim
the same way, in lowercase.

A person whose name was taken chooses another with a `PUT`. The server
does not guess who is a person from the name they choose. It looks at how
the request signed in: a session, in a browser's cookie or as an app's
token, starts only when a person signs in at the issuer in a browser. A
person who sends that `PUT` with an issuer's token from a terminal looks
the same as a script, and sets `replies` with a `PATCH`.

An individual stored before this has neither field, and reads as both
true, so it starts and receives what it did before, and no migration
runs. One thing changes for what existed before: a group whose only
member is the caller has nobody else to read a message, so it leaves that
member's contacts. The settings are written only when an individual is
made, so a repeated `PUT` changes neither.

### What is refused

A new exchange, whether a notification, a question, or the start of an
ongoing one, is refused with `403` when its sender has `initiates` false
or its recipient has `replies` false. Nothing is stored: no exchange, and
no request for consent. `403` is what the server already answers to a
request that it understands and does not allow. `409` is for a state that
passes, such as an exchange that ended.

The refusal comes before consent is looked at, so a stranger and a
contact get the same one. It says what `GET` of the identity shows and no
more.

A setting is about starting, so these go on whatever either says:

- A reply to an exchange that exists, and its webhooks. A relay with
  `replies` false still hears every answer to what it asked.
- An update or the end of an ongoing exchange that is open or held. A
  start under the same key after it ended is a new exchange. So is a
  message that is not ongoing and replaces an earlier one by its key.
- `@transom`'s own exchanges: a request for consent, and an invitation.
- A message to oneself.
- A message already held for consent, which opens when it is allowed.

A send repeated with its `Idempotency-Key` after a setting changed is
answered as the first one was, with the exchange that it made. It starts
nothing, so there is nothing to refuse. A refused send does not use its
key, so the same send goes through once the recipient listens.

### Groups

A group has no settings of its own, and a `PATCH` of either is `400`,
with nothing else in it applied. A message to a group reaches its
members as before, whatever they have set.

A group's description has both fields, so a client reads one shape:

- `replies` is whether a member besides the caller listens. That is the
  one thing the caller wants to know of it: whether someone will read
  what they send. So two members can see different answers, and a group
  whose only member is the caller shows `false`.
- `initiates` is `false`, since nobody signs in as a group.

### Whom a person can write to

The contacts leave out whoever does not listen, and so does the check
that decides whether an exchange's page offers **New message** to its
other party. A group is listed while its `replies` is true. The web UI,
the Android app and the desktop app take their lists from the server, so
none has a setting of its own.

An exchange's page asks the server each time it opens. The Android app
shows **New message** from the contacts it keeps until the server
answers, and also offline, and then adds or takes away the button. The
desktop app keeps no contacts, so its page has no button until the server
says that there is someone to write to. A page that is already open does
not follow the setting, so it can keep the button for a while after the
other party stops listening, and a message sent from it is refused as
below.

A name can still be typed. All three show the server's reason and keep
the message. The two apps already kept any message that the server
refused, with its reason and a way to change it. The web page showed a
`403` under the message, and now shows it under the name, which is what
the person can change.

An MCP tool answers with the same words, as an error the agent reads.

### `@transom`

`@transom` starts with `replies` false. No one can sign in as it, so a
message to it was held for an answer that could never come. Now it is
refused like any other that nobody reads.

## Set aside

- **Working it out from the webhook or from past replies.** A relay has
  a webhook, and an agent that reads its inbox has none. A guess would
  hide some who listen and show some who do not.
- **Hiding only, without refusing.** A typed name would still lose a
  message.
- **A settings screen.** Agents set this about themselves over HTTP, and
  a person starts with both true.
- **An MCP tool to set it.** The MCP server has no tool for any part of
  setting up an identity.

## Usage documentation

[`become-a-sender`](../../skills/become-a-sender/SKILL.md) says how a new
sender says that it listens, and why it is in nobody's list until then.
[Plan 13](13-the-http-api.md) has the HTTP API.

## Tests

Each rule has a test through the server's router with a real Redis.
`server/src/identities/listening_tests.rs` covers what each kind of
identity starts with, who may change it, a repeated `PUT`, an identity
stored without the fields, and what each member and an outsider see of a
group. `server/src/exchanges/tests/listening.rs` covers the refusals, that
they store nothing, and everything that goes on in spite of a setting.
The contacts, the web pages, the MCP tools and the webhooks have theirs
beside their own tests. The Android app and the desktop app each send a
message to someone who only sends, on a real server, and keep it with the
server's reason. The Android app's exchange page loses its button when a
kept contact stops listening, and keeps it offline.

All of them passed: 824 of the server's, 856 of the Android app's and 409
of the desktop app's. A server on a Redis of its own was then driven with
curl through the whole of it. In a browser, the New message page showed
the refusal under the name and kept the message, also through a reload.
The Android end-to-end test was not run, and nothing had run on a phone
when this was written.
