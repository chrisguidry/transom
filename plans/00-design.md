# transom design

transom lets a program ask a person a question and get the answer back,
without a chat. The question arrives on the person's phone as a
notification, and they can answer from the notification itself. It
also waits in an inbox, in the app and on the web, until someone
answers it or it expires. The answer goes back to the program that
asked.

transom also sends one-way notifications, such as alerts and status
updates, so one self-hosted server and one app cover both.

## Why

AI agents do real work unattended: they review pull requests, keep
systems running, and work through long tasks in the background. Most
of that work needs no person. Some of it needs a person for a moment,
to approve a risky step, choose between two approaches, or answer a
question that the agent cannot answer for itself.

An agent reaches a person through a chat or a work tracker. A chat
needs a session that stays open while it waits, and someone who
watches it. An issue on a forge works, but it is heavy for "yes or
no?", and its notifications are not built for answering on the spot.
Neither fits a decision that should cost the person ten seconds on
their phone, and cost the agent nothing while it waits.

Other tools cover part of this:

- **[ntfy](https://ntfy.sh/)** has self-hosted topics, an Android app,
  and action buttons. It has no typed reply, and the notification is
  the only way to act on a message.
- **[Pushover](https://pushover.net/)** and
  **[Gotify](https://gotify.net/)** only send one way.
- **[Home Assistant's](https://www.home-assistant.io/)** actionable
  notifications can have buttons and a typed reply. The notification
  is the only place to answer, and the person must run Home Assistant,
  a home automation server.
- **Agent approval tools** such as Blipr,
  [Pushary](https://pushary.com/), and
  [HumanLayer](https://www.humanlayer.dev/) cover the agent's side, but
  none of them offers a self-hosted path to Android with typed replies.

One-way notifications have the same gap. A self-hosted setup that
sends alerts to a phone usually runs a hosted push service, and a small
relay for each source that reformats its webhooks for that service. A
self-hosted server that each source can publish to directly replaces
the push service and the relays.

## Principles

- **A question is a thing with a lifecycle, not a notification.** It is
  open until it is answered, expires, or the asker withdraws it, and
  the first answer wins. A notification is only one view of it. So a
  person can still answer from the inbox after dismissing the
  notification, and an answer given anywhere clears the question
  everywhere.
- **Answer wherever you are**: from the notification without opening
  the app, from the app's inbox, or from a browser.
- **Both ends consent.** A sender asks to reach a recipient, and a
  message flows only after the recipient accepts. Nobody gets messages
  from something they never agreed to.
- **No secrets in the service.** People and agents sign in somewhere
  else, and transom only verifies the tokens they bring. It has no
  passwords and no API keys. It keeps only two secrets. The first is
  the private key that signs its webhooks, and that key never leaves
  transom. The second is its client credential with each issuer, which
  browser sign-in needs because the OAuth standard for browser
  applications requires it.
- **The asker does not have to wait.** A program can wait for the
  answer, which suits a shell script. An agent can ask, stop, and be woken when transom delivers
  the answer to its webhook, so nothing runs for hours while a person
  sleeps.
- **Anything that can make an HTTP request can use it.** `curl` is the
  first client. Agents get an [MCP](https://modelcontextprotocol.io/)
  server on top of the same interface.
- **Self-hosted, with one exception that sees no content.** The
  exception is the wake-up gateway that
  [Delivery to the phone](#delivery-to-the-phone) describes.
- **Built for this use case first.** transom's interface is designed
  for questions and answers, not copied from another service.
  Compatibility with other services' interfaces can come later, where
  it helps people move to transom.

## Architecture

```mermaid
flowchart LR
    script[scripts and curl] --> server
    agent[AI agents] -- MCP --> server
    sources[alerting and other webhook sources] --> server
    server[transom server] -- wake-up --> gateway[wake-up gateway]
    gateway -- FCM --> app
    server <-- sync and answers --> app[Android app]
    server <-- inbox and answers --> web[web UI]
    server -- answer --> script
    server <-- answers, and questions from other agents --> agent
    server -- signed webhook --> receiver[webhook receiver]
```

### Identities and addressing

transom has two kinds of identity: individuals and groups. An
individual is a person or an agent, and transom does not tell them
apart: both send, ask, answer, and consent the same way. Individuals
and groups share one namespace, and each has a URL on the server:
`/@chris`, `/@review-bot`, `/@household`. A sender does not need to
know which kind a name is, so an individual's name can later become a
group without breaking anything that sends to it.

The URLs are the protocol:

- Sending a message is a POST to the recipient's URL.
- Reading `/@{name}/exchanges` with your own credentials is your
  inbox. As an event stream, it is your live feed.
- Each exchange has its own URL, `/exchanges/{id}`. Replying is a POST
  to it, and the sender can wait for the outcome on it.

A group contains individuals. A message to a group reaches every
member, and for a question the first answer wins.

An agent is an individual, so it asks another agent the same way it
asks a person. It answers from its inbox the way a person answers from
their phone.

### Exchanges

An exchange is one back and forth: a **message** from the sender, and
a **reply** if there is one. A one-way notification is an exchange with
only its message. A message with choices, or with a prompt for text,
is a **question**, and it stays open until someone replies. Only a
question takes a reply, so a sender that wants a typed answer sends a
prompt. A reply is a choice, text, or both.

An **ongoing** exchange is about a situation that lasts, such as an
alert that fires or an hour of maintenance. Its sender updates it while
it lasts, and it stays open until its sender or a recipient ends it,
or its lease runs out. A reply to an ongoing question answers one
revision and does not end it.

The person answering has to understand what they decide, so a question
has room to explain itself:

- A short summary, which the notification shows.
- A Markdown body, as long as it needs to be, with the context: what
  the asker found, what it plans to do, and what each choice would
  lead to.
- For each choice, a short label that fits on a button, and an
  optional Markdown description.

The app and the web UI show the whole question. The notification shows
the summary, and the start of the body when expanded, and a tap opens
the whole question. Its choices and text box are always there, so the
person replying decides whether they have read enough.

### Consent

A message flows only when both ends have agreed:

- A sender asks to reach a recipient. The request is itself a transom
  question, "Allow @grocery-bot to send you messages?", answered with
  the same notification, inbox, and buttons as any other question.
- No individual owns another. An individual is the identity its token
  proves, and it can reach only the individuals that accept it.
- A group's members are peers, with no roles. Any member can accept a
  sender for the group, invite someone, or remove someone. Joining a
  group takes the new member's consent.
- Either end can revoke at any time, and delivery stops.

### Sign-in

transom binds an individual to its token's issuer and subject, so a
token always means exactly one individual. A tool that someone signs in
to with their own account, such as a coding agent on their laptop,
acts as them.

An issuer's settings can name aliases: subjects that sign in as
another subject's individual. Aliases are for an issuer whose subjects
name workloads, such as a cluster where one agent runs under several
`ServiceAccount`s. The person who runs the server writes them, and no
request can add one, so a token still means exactly one individual.
An issuer's settings can also name a subject claim: a claim in its
tokens, such as the namespace in a Kubernetes token, whose value is
the subject in place of `sub`, so every workload of one tenant signs
in as one individual.

The first time a token arrives that no individual is bound to, it
becomes a new individual. An agent chooses its name, and a person gets
the name that their issuer gives them.

transom trusts a configured list of token issuers. It verifies each
token's signature against its issuer's published keys, and maps the
token to an identity. Different issuers fit different callers:

- People sign in to the web UI and the app with
  [OpenID Connect](https://openid.net/developers/how-connect-works/),
  against an identity provider such as
  [Authentik](https://goauthentik.io/).
- Agents get short-lived tokens from the same provider, or sign in
  with no secret at all through workload identity. That is a
  [Kubernetes](https://kubernetes.io/) `ServiceAccount` token or a CI
  system's OIDC token, verified against that cluster's or system's
  published keys.
- MCP clients use the OAuth flow that the MCP authorization spec
  defines, with transom as the resource server.
- [atproto](https://atproto.com/) sign-in is a later addition, so
  people can use the identity they already have. Nothing in the design
  may preclude it.

### The server

The server is the system of record. It stores the identities, the
grants, and the messages, and it delivers each message to its
recipients' inboxes. It also serves the web UI and the MCP endpoint,
so a person runs one process.

When a question gets its outcome, the server returns it to whoever is
waiting on it. An identity can also set a webhook on its own
`/@{name}`. The server POSTs to it, signed, whenever something happens
to that identity: an outcome of one of its questions, or a new message
for it. That is how an agent that stops between turns is woken.

The asker can attach its own data to a question, such as the id of
the agent session that asked. The data comes back with the outcome, so
the webhook's receiver knows where to route it. The question's
recipient sees neither this data nor the asker's webhook.

transom signs webhooks with HTTP Message Signatures
([RFC 9421](https://www.rfc-editor.org/rfc/rfc9421)), using a key that
only transom has. It publishes the public key at a well-known URL, and
a receiver fetches it to verify. The signature covers the body, the
target URL, and the time, so nobody can replay a captured webhook
later or send it to another receiver. RFC 9421 is an IETF standard, so
receivers can verify with existing libraries.

### The Android app

The app's main screen is the inbox. The app keeps the inbox in sync
with the server and stores it on the phone. Questions come first, open
before answered.

A person can answer a question's notification without opening the
app. Android allows up to three actions on a notification, and one of
them can be a reply box. A question with more choices than fit opens in
the app. When a question is answered somewhere else, expires, or is
withdrawn, the app removes its notification.

The app is a project of its own instead of an extension of ntfy's app.
The question's lifecycle, the inbox, and clearing a notification when
someone answers elsewhere are the product, and they do not fit ntfy's
model of a message.

### Delivery to the phone

Android delivers background pushes reliably through Google's push
service, [Firebase Cloud Messaging](https://firebase.google.com/docs/cloud-messaging)
(FCM). Android's own battery management stops an app that keeps its
own connection open, and so does the battery management that most
phone makers add. But FCM sends to an
app only from the Firebase project the app was built with, so a
self-hosted server cannot send to the official app on its own.

The project runs a **wake-up gateway** for the official app. A server
asks the gateway to wake a device. The gateway sends an FCM message
with no title, body, or sender, only a signal to sync. The app wakes,
fetches what changed from its own server, and shows it. The gateway
keeps no state and never sees the content of a message. Someone who
builds the app with their own Firebase project runs the same gateway
with their own credentials.

On a phone without Google services, the app can keep a connection open
to the server instead. That costs battery and needs a permanent
notification, but nothing leaves the person's own hardware.

### The web UI

The web UI shows the same inbox and answers the same questions. People
also pair devices, manage groups, and grant or revoke consent there.
Each question has its own page, so any other channel can link to it.

### The MCP server

Agents send and ask through MCP tools on the server, and read and
answer their own inbox there. An agent can wait for an answer, or get
an id back at once and have the answer delivered to its webhook, which
wakes it later.

## Decisions

- **Rust for everything except the Android app.** The server and the
  gateway are long-running network services that other people run, and
  [Rust](https://www.rust-lang.org/) gives small, fast, memory-safe
  static binaries. The Android app is in
  [Kotlin](https://kotlinlang.org/), the language of Android's own
  APIs.
- **Redis for storage.** [Redis](https://redis.io/) stores the
  identities, the grants, and the messages, and the tests run against a
  real Redis. Losing an answer after someone gave it is the worst
  failure transom can have. Whether Redis can lose one depends on how
  it runs, so the documentation tells operators to run Redis with
  append-only persistence.
- **Images built `FROM scratch`.** Each image contains only one static
  binary and the public CA certificates, so there is nothing else in it
  to patch.
- **Distribution outside Google Play first.** The app ships on GitHub
  releases. Google Play requires a closed test with 12 testers for 14
  days for each new app on a personal account. That can wait until
  outside interest makes it worth doing.
- **One repository** for everything transom builds and ships: the
  server, the gateway, the app, and the plans.
- **Quality gates on every change.** CI runs formatting, linting,
  dependency audits, full line coverage, and an end-to-end test on an
  Android emulator for every change.
