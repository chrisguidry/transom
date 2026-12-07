# 29, Ongoing

Closed 2026-12-07. Built: all of it.

transom carries messages about a moment: a notification, or a question
that is open until someone answers it. Some of what reaches a person is
a situation that lasts: a machine is overheating, or an agent takes the
cluster down for an hour of maintenance. This plan lets an exchange say
that a situation has started, change while it lasts, and end, so that
every client and agent sees the same set of situations going on now.

## The problem

Alertmanager's relay sends a firing alert, and later a resolved message
with the same `key` that replaces it (plan 18, "Replacing a message").
Nothing records that "disk hot on node-3" lasted from 14:02 to 14:40.
The two messages are separate exchanges and separate inbox rows. A
firing alert is a notification, so retention deletes it 2 days after it
arrives, even while it still fires. Situations with a known end have no
place at all. The home lab's agents open a `planned-disruption` issue on
the forge to say "I am doing this for the next hour", edit its `Expected
to last:` line to extend it, and a daily sweep closes the ones past
their window. Triage Sessions read those issues to decide whether
planned work caused an alert.

| Kind | Example | Ends when |
|---|---|---|
| Notification | liken imported a film to the library | Nothing to end; it is about a moment |
| Question | which socks: red, blue, or something else? | A recipient replies, it expires, or it is withdrawn |
| Ongoing, open-ended | node-3 is overheating | Its sender ends it, a recipient ends it, or its lease runs out |
| Ongoing, with a known end | the cluster is in maintenance until 15:00 | The same, and its known end is its deadline |

## Decided

From the conversation with Chris on 2026-12-04, five reviews of that
concept that read the server, the three clients, and the home lab's
relays and agents, and the design comps of the inbox, of one exchange
from start to end, and of the MCP tools, which Chris chose among:

| Decision | Why |
|---|---|
| An ongoing situation is an exchange. | A separate resource would need its own consent, push, webhooks, retention, live feed, inbox section, and MCP tools, in three clients that keep parity. The exchange has all of these, and plan 18's `key` was made for an alert that fires and resolves. |
| The sender opts in with `ongoing: true` on a send. | An ongoing exchange stays ongoing until it ends: every later send with the same key updates it, whatever else the send says. |
| "Span" is not a word in the product. | The clients say "Ongoing". |
| Addressing does not change. | An ongoing exchange goes to an individual or a group, through the consent rules of plan 02. No board exists that every identity can read. |
| Only questions take replies. | A message with choices or a `prompt` is a question. Every other message refuses a reply, and the clients show no reply box for it. Nothing in the home lab acts on a reply to a notification: the relays' `replies.py` keeps only replies that name a choice, and simmer's transom Signal wakes only a Session that asked. A sender that listens for free text sends a `prompt`. This reverses the design's "any message can take a free-text reply". |
| No threads. | An agent that needs a second round asks a new question. |
| No scheduled start. | An ongoing exchange starts when it is sent; the `planned-disruption` issues have no future start either. A later plan can add a `scheduled` phase before the exchange opens. |
| One exchange per alert group. | The Alertmanager relay keys by `groupKey`, so 22 crash-looping pods are one row, which lasts until every alert in the group resolves. |
| No acknowledgement. | Nothing tells the other members of a group that someone is on it. Chris is the only person who receives alerts today. |

## The exchange

### States

A notification stays `open` until retention removes it, as before: the
arrival push and webhook, urgent repeats, key replacement, withdrawal,
and each client's rule for showing a notification all depend on that. "A
notification ends when it is sent" is how to think about it, not how it
is stored. An ongoing exchange is `open` while it lasts, and moves to a
new final state, `ended`, when it ends. `expired` keeps its meaning of
"nobody answered in time".

| Field | Meaning |
|---|---|
| `ongoing` | `true` for an ongoing exchange. |
| `started` | When the situation started. The sender may give a time in the past, such as Alertmanager's `startsAt`; otherwise it is the time of the first send. |
| `updated` | The time of the latest revision. |
| `revision` | 1 at the start, and one more for each update and for the end. |
| `expires` | The deadline, as today. For an ongoing exchange it is the lease, below. |
| `until` | The known end that the sender gave, or `null` for an open-ended situation. It stays after the exchange ends, so a client can say "ended 18m early". |
| `ended` | When it ended, or `null`. |
| `ended_by` | `sender`, a recipient's handle, or `deadline`. |
| `alerted` | The latest revision that sounded, by the rules of Sound. |
| `alerted_at` | When that revision was sent. |
| `reply_revision` | Stored only: the revision a reply answered. |
| `sounded_urgency` | Stored only: the highest urgency that has sounded. |

The exchange's hash stores each field but `expires` under its name. The
Android and desktop apps refuse a state they do not know; Rollout says
how they learn `ended` before the server sends it.

### The lease

Nothing guarantees that a situation's end arrives. The home lab
documents four ways a resolve is lost: an inhibit or a silence swallows
it, and the relay's circuit breaker drops a message while it answers
`200`. A relay that keys by `groupKey` also loses its key when the route
tree changes, and an agent's session can crash before it sends the end.
So every ongoing exchange has a deadline. `ttl` counts from the latest
send under its key, so each update renews it.

| A send that | Gets the deadline |
|---|---|
| Gives `until`, a time, for a known end | `until`; a later `until` extends it. A send gives `ttl` or `until`, not both. |
| Repeats while the situation lasts | Its `ttl`, a little longer than its repeat. Alertmanager resends a firing group every `repeat_interval`, 24 hours in the home lab, so its relay sends 25h. |
| Starts the exchange and names neither | The server's `ongoing_ttl` setting, 7 days by default. Only a first send gets it. Sonarr and Radarr send their health warning once and never repeat it, so a shorter default would end an indexer that is still broken. |
| Updates and names neither | The `ttl` or `until` the exchange had; it does not fall back to `ongoing_ttl`. |

When the deadline passes, the exchange ends with `ended_by: deadline`:
with `until`, its planned end, and for a `problem` without one, "No end
reported", as The inbox draws it. The script that ends a lapsed exchange
checks again that its score in `expiries` is still at or before now, so
an update that renewed the lease in the meantime keeps it open. A lease
that runs out while the exchange is held for consent ends it with
`ended_by: deadline`.

### Updates

A send with the key of an open ongoing exchange, from the same sender to
the same recipient, updates it: the message is replaced whole, the
revision goes up by one, and `started` stays. Every update is a
revision, even one that repeats the message, so a client that draws the
lease or `until` always redraws when it moves. Alertmanager's daily
resend is a quiet revision, by the rules of Sound. Plan 04's message leg
that "never changes" now changes only through its sender's update, and
its `revision` says which one a reader has. A sender updates by key or
with `PATCH /exchanges/{id}/message`, which takes the same fields as a
send; both share one implementation. `ongoing` does not require `key`;
an exchange without one is updated by its URL. `DELETE
/exchanges/{id}/message` still withdraws: for an ongoing exchange that
means it was sent in error, and clients draw that differently from an
end. An ongoing exchange's key index is a hash,
`ongoing:{sender}:{recipient}:{key}`, with the fields `id` and
`last_ended_started`. It covers an exchange held for consent as well as
an open one. A key that is not ongoing keeps today's index. Create and
update are one Redis script. It reads the key index, either updates the
open or held ongoing exchange or creates a new one, and returns which.
An `ongoing: true` send that finds an open exchange that is not ongoing
under the same key replaces it, as today, with `replaced`, and starts
the ongoing exchange. The script writes the message, the revision, the
deadline, and the retention schedule.

For ongoing exchanges only, the same script writes an outbox item to a
`Queue`, such as `announce:{id}:{revision}`, with its kind: start, quiet
update, sounding update, end, or reply. A queue worker builds every
push, webhook, and feed event from the exchange as stored, so a replica
that lost a race never announces content that did not apply. The worker
skips a quiet update whose revision is older than the stored one,
because the later item announces it. It never skips a sounding update or
an end. A retried start, sounding update, or held exchange's item whose
exchange has since ended sends nothing. Webhooks and pushes carry the
revision, and receivers drop an older one. Attachments are served
`immutable`, so their URLs carry the revision,
`.../attachments/{name}?revision={n}`; a URL without one is served
`no-cache`.

| Request | Answer |
|---|---|
| A send that creates an ongoing exchange | `201`, as today |
| An update | `200` with the exchange's `Location` |
| An update or end that the check in Episodes ignores | `200 {"applied": false}` |
| A sender's end that finds no open exchange under its key | `200 {"ended": false}` |
| `until` at or before now, `ttl` with `until`, or `started` in the future | `400` |
| `end`, `until`, or `started` without `ongoing`, when no open ongoing exchange is under the key, except `end` by key | `400` |
| `for` on a choice of an exchange that is not ongoing | `400` |
| A recipient's `POST /exchanges/{id}/end` with body fields | `400` |
| A reply to a message that is not a question | `409` "This message asks no question" |
| A reply to a revision that is not the current one, or with a choice the current revision does not offer | `409` |
| An attachment URL for a revision that is not the current one | `404` |

### Ending

A sender ends an ongoing exchange with `end: true` on a send by key, on
`PATCH /exchanges/{id}/message`, or with `POST /exchanges/{id}/end`. The
field is `end`, because `ended` is the view's time. The end may carry
final fields, such as a summary of "Resolved after 38 minutes". An
update replaces the message whole, but an end changes only the fields it
gives, so an agent's "done" keeps the `Namespaces:` and `Machines:`
lines of the body it sent at the start. Every end of a `problem` except
one by the deadline sets `resolved`, unless the end names a disposition. A sender's end while the
exchange is held for consent ends it with `ended_by: sender`. A sender's
end that finds no open exchange creates nothing, so a stateless relay
can send an end for every success: Gitea CI ends a red build on every
green run, though almost none follow a failure. A relay that wants a
notification either way sends one when the answer is `false`. Any
recipient, and any member of a group it was sent to, may also end it
with `POST /exchanges/{id}/end` and no body fields. That is the way out
when the sender is gone, and it matches the home lab's disruptions
today, where a later session or Chris closes the issue. The end records
who did it, and the sender's webhook hears it. A later send with the
same key starts a new exchange.

### Episodes

A stateless relay's retries arrive out of order. A late firing send
after the resolve would start a situation that nothing ends, and a
retried resolve from a flapping alert's first episode would end the
second. So a sender that knows when the situation started sends
`started`. transom keeps the latest ended episode's `started` in the key
index, as `last_ended_started`, and ignores an update or end whose
`started` is older than the open exchange's, and a start whose `started`
belongs to an episode that already ended. A sender without such a time
accepts the risk, and the lease bounds it.

### Replies

A reply to an ongoing question does not end the exchange or touch its
lease. A reply answers one revision, and an update that carries choices
clears it, so the question can be answered again. Without that, Chris
could silence a firing alert once, and never again after the silence
runs out. A choice can carry `for`, a duration, such as Silence 1h with
`"for": "1h"`. A reply with that choice lapses when the duration passes:
transom clears it as a revision, and the question waits again.
Alertmanager sends nothing when a silence runs out until its next
24-hour resend, so without `for` the Silence buttons would stay gone for
up to a day while the alert fires. Only an ongoing exchange's choices
may carry `for`. The reply's script adds `{id}:{revision}` to a `lapses`
queue. When it comes due, the worker clears the reply only if
`reply_revision` is unchanged and the exchange is open, and announces a
quiet revision.

`PUT /exchanges/{id}/reply` takes an optional `revision`. It stays
idempotent within a revision and answers `409` to a different reply
within it. The script checks the state, the `revision`, and the choice,
refuses with `409` as Updates lists, and returns an explicit `accepted`
status that the Rust side reads, so a replica never announces a reply
the script refused. The view carries two fields, so no client computes
them again. `replyable` means the exchange is an open question, and its
current revision has no reply. `waiting` means it is `replyable`, and,
if it is ongoing, it has a `prompt`; an exchange that is not ongoing
keeps today's rule. "Waiting on you" means `waiting`, not `state ==
open`. `wait` on an ongoing exchange, in MCP's `ask` and `check` and in
the HTTP wait, returns on a reply to the current revision or on the end.

### Consent

An update or an end for a key whose exchange exists, held or open, goes
to that exchange and does not ask for consent again: consent was asked
once for the episode. An exchange that ends while it is held, by its
lease or by its sender, is never opened. The recipient's later decision
still records consent for the sender, but does not open the exchange.

### Retention

An open ongoing exchange is never deleted for its age: the end schedules
its retention from `ended`. Both `aging()` at send and the backfill that
runs at every server start skip an open ongoing exchange. The backfill
schedules every other open notification from `created`, and would
otherwise delete a week-old outage at the next restart.

## Delivery

### Sound

The server decides once, for each revision, whether it makes a sound.
The view and the push carry `alerted`, the latest revision that sounded,
and the push also carries `revision`. Each client remembers the last
revision it sounded for, and sounds when `alerted` is higher. Before
this plan the browser sounded on every push above `low`, and Android
never sounded twice for one exchange, so neither could follow the rule
on its own. An update sounds when its urgency is higher than the highest
urgency that has sounded for this exchange. Nothing else sounds: not a
changed message, not Alertmanager's daily resend, and not an alert group
that grows. The stateless relay cannot tell a grown group from a resend,
so it gives the group the urgency of its worst alert, and a group that
gains an urgent alert sounds. A sender has no way to force a sound; a
field for that would serve only the Alertmanager relay.

An update that sounds marks the exchange unread for every recipient and
is announced as an arrival, so it shows again on a device where Chris
dismissed it. For a group, that removes it from every member's read set
and publishes the read change to each member. Only a start and a
sounding update schedule plan 18's urgent repeats, from the time they
are sent; an update below `urgent` and an end cancel them. Every other
update redraws quietly and leaves read state alone. The end is quiet. A
notification that still shows is redrawn with the end ("Resolved after
42m", the resolved badge, no buttons). A redraw, for the end or any
quiet update, never brings back a notification that Chris dismissed, on
any client. The end stops urgent repeats and closes Android's
full-screen alert. Each client's "since" filter for notifications
compares `updated`, not `created`.

| Client | How a quiet redraw leaves a dismissed notification alone |
|---|---|
| Android | Redraws only a notification in `activeNotifications`. Drops `setTimeoutAfter` for an ongoing exchange. |
| Desktop | Updates only a notification whose tag it still tracks as showing. Any `NotificationClosed` stops the tracking. |
| Web | Sends no web push for a quiet revision; an open page redraws from the live feed. A sounding update's web push uses the exchange's topic, as today. The service worker sets `renotify` only when the push sounds. |

### Wake-ups

Each update would otherwise wake every phone of every recipient. The
gateway allows a burst of five and one wake every 15 seconds per phone,
so a temperature that changes every 30 seconds would put an urgent page
behind a queue of redraws. Wake-ups are coalesced under one wake key per
device, `wake:{identity}:{device}`: a device with a wake already queued
gets no second one, and the queued wake keeps the higher of the two
priorities. A wake that was already sent does not absorb a new one. A
quiet update wakes a phone at normal FCM priority, and an update that
sounds at high priority. The gateway passes the priority it is given,
from an optional `priority`, `high` or `normal`, which defaults to
`high` and which it does not require. The server sends `priority` only
when it is `normal`, and on a `400` retries once without it, so a
gateway that does not know the field still wakes the phone.

### Webhooks

| What happened | Sender's webhook | Each recipient's webhook, each member's for a group |
|---|---|---|
| An ongoing exchange starts | nothing; the `201` answers | `received` |
| A revision | nothing | `updated` |
| A recipient replies and it stays open | `replied` | nothing |
| It ends | `ended`, with `ended_by` | `ended`, with `ended_by` |

Notifications and questions keep the events they had. A Signal that
wakes on `received` is not woken by every redraw, and a Session that
follows a disruption's URL wakes on its `ended`. The server announces
four kinds, a start, a quiet update, a sounding update, and an end, and
each announcement takes the actor, so no webhook echoes what a party did
itself: a sender that ends its own exchange gets no `ended`, and a
sender that is a member of the group it sent to gets no `received`,
`updated`, or `ended` for its own sends.

## Reading

### The list

`GET /@{name}/exchanges` gains two filters:

| Filter | Returns |
|---|---|
| `ongoing=true` | Only ongoing exchanges. `state=open&ongoing=true` is "what is going on now", and `state=open&question=true` stays "what waits on me". A firing alert offers a Silence choice, so it is a question too, and `question` cannot separate situations from questions without `ongoing`. |
| `ended_after=<time>` | Exchanges that are open or ended after that time. Triage needs it: a disruption that ended at 14:00 covers an alert that started at 13:58 and reached triage at 14:01. Retention bounds how far back it reaches. |

### MCP

| Tool | What changed |
|---|---|
| `notify` | Gains `ongoing`, `end`, `started`, and `until`. The descriptions of `key` and `ttl` say how they update and renew. It stops advertising `wait`, which it accepted and ignored. |
| `going_on` | New, with no required arguments: "What is happening now: situations that have started and not ended, sent to you or a group you are in. Check before disruptive work." It lists what the caller sent as well as received, leaves out held exchanges, and returns at most 50 rows. An optional `since` adds the ones that ended after that time, as `ended_after` does, so triage at 14:01 sees the disruption that ended at 14:00; with `since` it lists only open and ended exchanges, not withdrawn or declined ones. Each row is URL, sender, recipient, summary, disposition, urgency, `state`, `started`, `updated`, `expires`, `until`, and key; `check` reads the body. 50 full views would cost an agent 15,000 to 40,000 tokens, by the API review's estimate, for an answer that is usually "nothing". |
| `end` | New, so an agent finds it without reading the docs. It takes an exchange URL, or a recipient and a key, and the optional final fields `summary` and `body`, which it merges as an end does. |
| `check`, `ask` | With `wait`, return on a reply to the current revision or on the end, so an agent waits out a disruption with one call, as `check`'s description says. |
| `reply` | Refuses a message that is not a question with "This message asks no question". |
| `join` | New: accepts a pending invitation to a group, as Groups says. |

The comps measured on JSON from the server's real view code, at 4 bytes
a token, that `going_on` answers for 4 situations in about 390 tokens,
where an unfiltered `inbox` takes about 9,500. They predicted that the
two new tools and the new `notify` arguments would add 564 tokens to the
tool list. The build measured 2,918 tokens before, and 774 more with
those changes before `join` was added; with `join` it is about 3,700.

### The view

The server computes what every client would otherwise compute:
`ongoing`, `started`, `updated`, `revision`, `until`, `ended`,
`ended_by`, `waiting`, `replyable`, `alerted`, `alerted_at`, which gives
"rose to urgent 2m ago", and `to_group`. The inbox rules were written
three times, in `server/src/web/inbox.rs`, Android's `Store.kt`, and the
desktop's `inbox/mod.rs`, and the notification rules four times. The
clients sort and draw from the view.

## The clients

### The inbox

All three clients change together, as Chris chose from the design comps.
The inbox has four sections, top to bottom: "Waiting on you", "Ongoing ·
N", "Unread · N", and "Earlier". "Waiting on you" holds the `waiting`
exchanges, ongoing or not. Ongoing holds the open ongoing exchanges that
are not waiting, urgent first, then unread, then by `updated`. An
ongoing exchange is a history row in Earlier once it ends, read or not.
The Earlier cutoff and every row's time use `updated`, and an end sets
`updated` to `ended`.

| Row | How the clients draw it |
|---|---|
| Ongoing | The row the clients draw today. Its meta line says how long it has gone on (`for 40m`) or when it ends (`until 15:00`), the time beside its title is `updated`, and its choices, such as Silence, are on the row, as on an unread alert. A firing alert offers choices but no `prompt`, so it is in Ongoing, not "Waiting on you". |
| Risen to `urgent` | An `URGENT` tag in the fire color and "rose to urgent 2m ago", from `alerted_at`, and unread again. |
| Ended | Says how it ended. A `problem` that its sender or a recipient ended has the resolved badge and "Resolved after 22m". A `problem` whose lease ran out keeps the problem badge, never the resolved one, and says "No end reported in 7d" in the fire color, counted from `started` to `ended`. One with `until` says "Ended after 47m", or "Ended 18m early", which compares `ended` with the last `until`. |
| Ended, with earlier episodes | Collapses with the earlier episodes of its key into one Earlier row, "Resolved after 22m · 2 times today", by plan 18's rule for rows with one key; the open episode says "3rd time today". The count is of the key's episodes in the list the client holds, and shows only when at least 2 of them started today, in the device's local time. |

The resolved badge follows `disposition == resolved`, which the server
sets as Ending says. A duration uses the single
largest whole unit, with a floor of 1m. `until` shows the time if it is
today, the weekday and time if it is within 6 days, and the date and
time otherwise. The section has a cap, so that a storm cannot push
Unread off the screen. Once it has more than 3 rows, every read row is
one line. Past 5, rows with the same title, by each client's title
function, merge into one, such as "KubePodCrashLooping × 22", which sits
where its first member sorts, offers no choices, and expands in place to
its members on all three clients. The section shows its first 5 rows,
then "Show N more ongoing", and has its own "Mark all read". The merge
is a function of the titles in the list each client already holds, so a
live update of one exchange redraws the merged row without a second
request. Only when nothing waits and nothing is unread, ongoing
exchanges included, does the inbox say "You're all caught up. 3 things
are still going on." Image caches key by the exchange's id and revision,
and take the attachment URL from the view.

### One exchange

An exchange's page draws its current revision in place, with no history
of earlier revisions, and a system notification that still shows is
redrawn in place. The web page does not swap in a live update while its
reply box has focus or text. Ending an exchange by hand, on all three
clients, asks for a confirmation in place that names who it ends for,
such as "End for everyone in @homelab?". There is no Undo: the server
cannot undo an end, so an Undo would need the client to hold the end for
about 5 seconds after the tap. The apps' outbox queues an end made
offline, as it queues a reply, under a new kind. The web UI has no
offline outbox, so an end that cannot reach the server asks to try
again. The sender sees both Withdraw, for a message sent in error, and
End.

### The tray

The desktop tray lists the questions first, then up to 5 ongoing
exchanges under an "Ongoing" heading, each with a submenu of its choices
and Open, as a question has. The icon's count stays the number of
questions. Its dot turns red while any urgent ongoing exchange is open,
drawn as a full-color pixmap or a non-symbolic icon, and the attention
dot also lights for an unread ongoing exchange.

## Groups

An ongoing exchange to a group is read per member, as every exchange to
a group is. The same key sent to `@chris` and to `@homelab` makes two
exchanges, which end separately; a sender picks one audience. An agent
that joins a group to see its situations can also answer the group's
questions, since the first member to reply wins, so the skills say that
a group with agents in it should receive no question meant for a person.
An invitee can join by itself: a PUT of its own name under
`/@{group}/members/`, or the MCP `join` tool, accepts its pending
invitation. The `@homelab` members join this way, without matching an
invitation's summary text.

## Rollout

The plan ships in two releases, because the Android and desktop apps
refuse a state they do not know, and an app that has not updated would
fail to read the whole list.

| Part | What the first release adds |
|---|---|
| Android | `State.ENDED`, and `State.UNKNOWN`, which counts as final. A state it does not know decodes as `State.UNKNOWN`. |
| Desktop | `Ended`, and an `Unknown` state through `#[serde(other)]`, which counts as final. Its feed does not drop an event silently on a decode failure it can recover from. |
| Server | `Ended` in `State`, which it parses and never writes yet. The REPLY script's explicit `accepted` status, from Replies, so an old replica never announces a reply the script refused. |
| View | `waiting` and `replyable`, computed by today's rules. Each client uses them when they are present, and falls back to its own rule when they are absent. The clients already ignore JSON fields they do not know. |

The second release is everything else. Before it ships, the first
release is deployed to the server, the desktop app is updated, and the
phone takes it through Obtainium, so that no client meets `ended` before
it can read it. Senders start sending `ongoing` only after the server's
rollout of the second release finishes, because a replica of the
previous release expires an ongoing exchange as `expired` and ends it on
a reply. Once ongoing exchanges exist, rolling back past the second
release is unsafe: the previous release's startup backfill schedules
them for deletion from `created`.

## The home lab

This plan changes transom. The home lab's changes land in its own
repositories after this release.

| Sender | Today | With this plan |
|---|---|---|
| Alertmanager relay | Firing question with Silence, then a separate resolved message built from `startsAt` and `endsAt` | One ongoing question keyed by `groupKey`, `ttl` 25h, `started` from `startsAt`, and the urgency of the group's worst alert, where today it takes the first alert's; ended when the group's `status` is `resolved`. Each Silence choice carries `for`. The resolved branch of `format_single_alert` goes away. |
| Silence reply | `ended` webhook with `replied` | `replied` webhook. The success follow-up goes away, since the exchange shows the reply. A failure follow-up uses its own key. |
| Sonarr and Radarr health | `Health` and a separate `HealthRestored` | `Health` starts, `HealthRestored` ends. It has no resend, so the 7-day `ongoing_ttl` bounds a lost restore. |
| Flux | Error, then a success with no `resolved` | HelmRelease error starts, success ends, and transom sets `resolved`. Kustomization failures stay notifications, since Flux sends no success for them. |
| Gitea CI | Failures only | A failure starts; every success sends an end, which is a no-op unless a failure is open. |
| Planned disruptions | A `planned-disruption` issue on the forge | An ongoing exchange to `@homelab` with `ttl`, a key such as `disruption/nas`, and the `Namespaces:` and `Machines:` lines in its body. Sending again with the key extends it. The issue sweep's first section goes away. |
| Triage | Reads open and closed issues, and comments on a disruption's issue with each alert it covered | `going_on` with `since`, or `ongoing=true&ended_after=<startsAt>`, and follows a disruption's URL to wake on its end. It records nothing. |
| Alerts tuning | Reads the alerts a week of disruption issues covered | Lists the week's ended exchanges with `ended_after`, and matches each alert whose `started` to `ended` overlaps a disruption's. |

The library relay's bursts stay notifications: a run of imported
episodes is not a situation. Alerts tuning reads a week back, and the
home lab keeps transom's default `retention` of 2 days, so the home lab
either sets `retention` to 8 days or runs tuning every day. The home lab
has no group today; every relay sends to `@chris`. A `@homelab` group
with Chris, the operations Mandate, and the Consoles comes with the
migration. Each member joins by itself in its home script, with a PUT of
its own name under `/@homelab/members/` or the MCP `join` tool.

## Not in this plan

A scheduled start and acknowledgement, as above; a way for a sender to
make an update sound; threads, or more than one reply per revision; a
structured scope field, since agents read the scope from the body, as
they read the issue's body today; and queries past retention.

## Built

The server passed 691 tests and the gateway 44, with 100% line coverage.
The desktop app passed 349 tests, and ran against a local server on a
private message bus with a headless Weston. The Android app passed 726
tests, with 100% coverage, and `android/end-to-end.sh` passed on an
emulator. The web UI was checked in a browser against a local server: an
update that arrived while the reply box held text did not redraw the
page, End asked for its confirmation in place, and ended rows used the
wording of The inbox. Two reviews of the server found eight problems,
and each was fixed with a test. Consent dropped the lease of a held
ongoing exchange. A retried announcement could push after the end.
Concurrent updates could restore an old `until`. A requeued wake kept a
high priority. A gateway of the previous release refused `priority`.
Retention could expire an open ongoing exchange that an old replica had
scheduled. Attachment bytes could be read for the wrong revision. The
metrics left out the new queues.
