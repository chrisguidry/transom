# 29, Ongoing

Not built.

transom carries messages about a moment: a notification, or a question
that is open until someone answers it. Some of what reaches a person is
a situation that lasts. A machine starts overheating and is still
overheating. An agent takes the cluster down for an hour of
maintenance. This plan lets an exchange say that a situation has
started, change while it lasts, and end, so that every client and every
agent sees the same set of situations that are going on now.

## The problem

Today a situation reaches transom as two messages. Alertmanager's relay
sends the firing alert and later a resolved message with the same `key`,
which replaces the first (plan 18, "Replacing a message"). Nothing
records that "disk hot on node-3" lasted from 14:02 to 14:40. The two
messages are separate exchanges, and the inbox shows them as separate
rows. A firing alert is a notification, so retention deletes it 2 days
after it arrives, even while it still fires.

Situations with a known end have no place at all. The home lab's agents
open a `planned-disruption` issue on the forge to say "I am doing this
for the next hour", edit its `Expected to last:` line to extend it, and
a daily sweep closes the ones past their window. Triage Sessions read
those issues to decide whether an alert was caused by planned work.

Four kinds of message, and what ends each one:

| Kind | Example | Ends when |
|---|---|---|
| Notification | liken imported a film to the library | Nothing to end; it is about a moment |
| Question | which socks: red, blue, or something else? | A recipient replies, it expires, or it is withdrawn |
| Ongoing, open-ended | node-3 is overheating | Its sender ends it, a recipient ends it, or its lease runs out |
| Ongoing, with a known end | the cluster is in maintenance until 15:00 | The same, and its known end is its deadline |

## Decided

These come from the conversation with Chris on 2026-12-04, from five
reviews of that concept, which read the server, the three clients, and
the home lab's relays and agents, and from design comps of the inbox,
of one exchange from start to end, and of the MCP tools, which Chris
chose among.

- **An ongoing situation is an exchange.** A separate resource would
  need its own consent, push, webhooks, retention, live feed, inbox
  section, and MCP tools, in three clients that keep parity. The
  exchange has all of these already, and plan 18's `key` was made for an
  alert that fires and resolves.
- **The sender opts in** with `ongoing: true` on a send. An ongoing
  exchange stays ongoing until it ends: every later send with the same
  key updates it, whatever else the send says.
- **"Span" is not a word in the product.** The clients call these
  "Ongoing".
- **Addressing does not change.** An ongoing exchange goes to an
  individual or a group, through the consent rules of plan 02. There is
  no board that every identity can read.
- **Only questions take replies.** A message with choices or a `prompt`
  is a question and takes a reply. Every other message refuses one, and
  the clients show no reply box for it. Nothing in the home lab acts on
  a reply to a notification: the relays' `replies.py` keeps only
  replies that name a choice, and simmer's transom Signal wakes only a
  Session that asked. A sender that listens for free text sends a
  `prompt`. This reverses the design's "any message can take a free-text
  reply".
- **No threads.** An agent that needs a second round asks a new
  question.
- **No scheduled start.** An ongoing exchange starts when it is sent.
  The `planned-disruption` issues have no future start either. A later
  plan can add a `scheduled` phase before the exchange opens.
- **One exchange per alert group.** The Alertmanager relay keys by
  `groupKey`, so a burst of 22 crash-looping pods is one row. The
  group's exchange lasts until every alert in it resolves.
- **No acknowledgement.** Nothing says "someone is on it" to the other
  members of a group. Chris is the only person who receives alerts
  today.

## The exchange

### States

A notification stays `open` until retention removes it, as today.
Every path in the server and the clients depends on that: the arrival
push and webhook, urgent repeats, key replacement, withdrawal, and each
client's rule for showing a notification. "A notification ends when it
is sent" is how to think about it, not how it is stored.

An ongoing exchange is `open` while it lasts, and moves to a new final
state, `ended`, when it ends. `expired` keeps its meaning of "nobody
answered in time".

| Field | Meaning |
|---|---|
| `ongoing` | `true` for an ongoing exchange. |
| `started` | When the situation started. The sender may give a time in the past, such as Alertmanager's `startsAt`; otherwise it is the time of the first send. |
| `updated` | The time of the latest revision. |
| `revision` | 1 at the start, and one more for each update. |
| `expires` | The deadline, as today. For an ongoing exchange it is the lease, below. |
| `until` | The known end that the sender gave, or `null` for an open-ended situation. It stays after the exchange ends, so a client can say "ended 18m early". |
| `ended` | When it ended, or `null`. |
| `ended_by` | `sender`, a recipient's handle, or `deadline`. |

The Android and desktop apps refuse a state they do not know, so an app
that has not updated would fail to read the whole list. Both get a
fallback for an unknown state in the release before the server sends
`ended`.

### The lease

Nothing guarantees that a situation's end arrives. The home lab
documents four ways a resolve is lost: an inhibit or a silence swallows
it, and the relay's circuit breaker drops a message while it answers
`200`. A relay that keys by Alertmanager's `groupKey` also loses its
key when the route tree changes. An agent's session can crash before it
sends the end.

So every ongoing exchange has a deadline. `ttl` on an ongoing exchange
counts from the latest send under its key, so each update renews it.

- A situation with a known end sends that end as `until`, a time. Its
  deadline is `until`, and sending again with a later `until` extends
  it. A send gives `ttl` or `until`, not both.
- A sender that repeats while the situation lasts sends a `ttl` a little
  longer than its repeat. Alertmanager resends a firing group every
  `repeat_interval`, 24 hours in the home lab, so its relay sends 25
  hours.
- A send that names neither gets the server's `ongoing_ttl` setting,
  7 days by default. Sonarr and Radarr send their health warning once
  and never repeat it, so a shorter default would end an indexer that
  is still broken.

When the deadline passes, the exchange ends with `ended_by: deadline`.
For an exchange with `until`, that is its planned end. For a `problem`
without one, the clients draw "No end reported" in the fire color and
keep the problem badge, never the resolved one.

### Updates

A send with the key of an open ongoing exchange, from the same sender to
the same recipient, updates it. The message is replaced whole, the
revision goes up by one, and `started` stays. Every update is a
revision, including one that sends the same message again, so a
client that draws the lease or `until` always redraws when it moves.
Alertmanager's daily resend is a quiet revision, by the rules of
Sound below.

Plan 04 says the message leg "never changes". That becomes: the message
leg changes only through its sender's update, and its `revision` says
which one a reader has.

A sender updates by key or by the exchange's URL.
`PATCH /exchanges/{id}/message` takes the same fields as a send. Both
paths share one implementation. `DELETE /exchanges/{id}/message` still
withdraws: for an ongoing exchange that means it was sent in error, and
clients draw that differently from an end.

An update decides in one Redis script whether it applies, writes the
message, the revision, and the deadline, and returns what it wrote.
Every push, webhook, and feed event is built from that result, after
the script, so a replica that lost a race never announces content that
did not apply. Webhooks and pushes carry the revision, and receivers
drop an older one.

Attachment URLs carry the revision, because attachments are served
`immutable`.

### Ending

A sender ends an ongoing exchange with `ended: true` on a send by key, or
on `PATCH /exchanges/{id}/message`. The end may carry final fields, such
as a summary of "Resolved after 38 minutes". It changes only the fields
it gives and keeps the rest, so an agent's "done" keeps the
`Namespaces:` and `Machines:` lines of the body it sent at the start.
If the exchange was a `problem` and the end names no disposition,
transom sets `resolved`.

Any recipient may also end an ongoing exchange, and so may any member
of a group it was sent to. That is the way out when the sender is gone,
and it matches how the home lab runs disruptions today, where a later
session or Chris closes the issue. The end records who did it, and the
sender's webhook hears it. A later send with the same key starts a new
exchange.

A sender's end that finds no open exchange under its key answers
`200 {"ended": false}` and creates nothing. A stateless relay can then
send an end for every success: Gitea CI ends a red build on every green
run, and almost none of those follow a failure. A relay that wants a
notification either way sends one when the answer is `false`.

### Episodes

A stateless relay retries, and its retries arrive out of order. A late
firing send after the resolve would start a situation that nothing ends.
A retried resolve from a flapping alert's first episode would end the
second.

A sender that knows when the situation started sends `started`.
transom keeps the latest ended episode's `started` in the key index,
and ignores an update or end whose `started` is older than the open
exchange's, and a start whose `started` belongs to an episode that
already ended. A sender without such a time accepts the risk, and the
lease bounds it.

### Replies

A reply to an ongoing question does not end the exchange. A reply
answers one revision. An update that carries choices clears the reply,
so the question can be answered again. Without that, Chris could
silence a firing alert once, and never again after the silence runs
out.

A choice can also carry `for`, a duration, such as Silence 1h with
`"for": "1h"`. A reply with that choice lapses when the duration
passes: transom clears it as a revision, and the question waits again.
Alertmanager sends nothing when a silence runs out until its next
24-hour resend, so without `for` the Silence buttons would stay gone
for up to a day while the alert fires.

`PUT /exchanges/{id}/reply` stays idempotent within a revision and
answers `409` to a different reply within it.

"Waiting on you" means a question whose current revision has no reply,
not `state == open`. The view carries that as `waiting`, so no client
computes it again.

### Consent

An update or an end for a key whose exchange exists, held or open, goes
to that exchange and does not ask for consent again. Consent was asked
once for the episode. An exchange that ends while it is held is dropped
when the recipient decides, not opened.

### Retention

An open ongoing exchange is never deleted for its age. Retention counts
from its end. Both the scheduling at send and the backfill that runs at
every server start follow this rule; the backfill today schedules every
open notification from `created`, and would delete a week-old outage at
the next restart.

## Delivery

### Sound

The server decides once, for each revision, whether it makes a sound,
and puts `alert: true` or `false` in the view and the push. The clients
obey it. Today the browser sounds on every push above `low`, and Android
never sounds twice for one exchange, so neither can follow the rule on
its own.

An update makes a sound when its urgency is higher than the highest
urgency that has sounded for this exchange. Nothing else sounds: not a
changed message, not Alertmanager's daily resend, and not an alert
group that grows. The relay is stateless and cannot tell a grown group
from a resend. It gives the group the urgency of its worst alert, so a
group that gains an urgent alert sounds. A sender has no way to force a
sound; a field for that would serve only the Alertmanager relay.

An update that makes a sound marks the exchange unread for every
recipient and is announced as an arrival, so it shows again on a device
where Chris dismissed it. An update that rises to `urgent` schedules the
repeats of plan 18 from the update, and one that drops below `urgent`
cancels them. Every other update redraws quietly and leaves read state
alone.

The end is quiet. A notification that still shows is redrawn with the
end ("Resolved after 42m", the resolved badge, no buttons), and one that
was dismissed stays dismissed. The same holds for every quiet update:
a redraw never brings back a notification that Chris dismissed, on any
client. The end stops urgent repeats and closes Android's full-screen
alert.

### Wake-ups

Each update would otherwise wake every phone of every recipient. The
gateway allows a burst of five and one wake every 15 seconds per phone,
so a temperature that changes every 30 seconds would put an urgent page
behind a queue of redraws.

- Wake-ups are coalesced per device: a device with a wake already queued
  gets no second one.
- A quiet update wakes a phone at normal FCM priority, and an update
  that sounds at high priority. The gateway passes the priority it is
  given.

### Webhooks

| What happened | Sender's webhook | Each recipient's webhook, each member's for a group |
|---|---|---|
| An ongoing exchange starts | nothing; the `201` answers | `received` |
| A revision | nothing | `updated` |
| A recipient replies and it stays open | `replied` | nothing |
| It ends | `ended`, with `ended_by` | `ended`, with `ended_by` |

Notifications and questions keep the events they have today. A Signal
that wakes on `received` is not woken by every redraw, and a Session
that follows a disruption's URL wakes on its `ended`.

No webhook echoes what a party did itself. A sender that ends its own
exchange gets no `ended`, and a sender that is a member of the group it
sent to gets no `received`, `updated`, or `ended` for its own sends.

## Reading

### The list

`GET /@{name}/exchanges` gains two filters:

- `ongoing=true` returns only ongoing exchanges. `state=open&ongoing=true`
  is "what is going on now". `state=open&question=true` stays "what waits
  on me". A firing alert offers a Silence choice, so it is a question
  too, and the `question` filter cannot separate situations from
  questions without `ongoing`.
- `ended_after=<time>` returns exchanges that are open or ended after
  that time. Triage needs it: a disruption that ended at 14:00 covers an
  alert that started at 13:58 and reached triage at 14:01. Retention
  bounds how far back it reaches.

### MCP

- **`notify`** gains `ongoing`, `ended`, `started`, and `until`. The
  descriptions of `key` and `ttl` say how they update and renew.
  `notify` stops advertising `wait`, which it accepts today and
  ignores.
- **`going_on`** takes no required arguments: "What is happening now:
  situations that have started and not ended, sent to you or a group you
  are in. Check before disruptive work." An optional `since` adds the
  ones that ended after that time, as `ended_after` does, so a triage
  agent at 14:01 sees the disruption that ended at 14:00. It returns one
  short row per exchange: URL, sender, recipient, summary, disposition,
  urgency, `started`, `updated`, `expires`, `until`, and key. The body is left out; `check`
  reads it. A listing of 50 full views would cost an agent 15,000 to
  40,000 tokens, by the API review's estimate, for an answer that is
  usually "nothing".
- **`end`** takes an exchange URL, or a recipient and a key, and optional
  final fields, which it merges as an end does. An agent finds a
  separate tool without reading the docs.
- **`check`** with `wait` already waits until an exchange ends, so an
  agent waits out a disruption with one call. Its description says so.
- **`reply`** refuses a message that is not a question with "This
  message asks no question".

The comps measured this on JSON from the server's real view code, at 4
bytes a token. The two new tools and the new `notify` arguments add 564
tokens to the tool list, which is 2,914 today. `going_on` answers for 4
situations in about 390 tokens, and an unfiltered `inbox` takes about
9,500 for the same answer.

### The view

The server computes what every client would otherwise compute for
itself: `ongoing`, `started`, `updated`, `revision`, `until`, `ended`, `ended_by`,
`waiting`, whether it takes a reply, and `alert`. The rules for the
inbox are written three times today, in `server/src/web/inbox.rs`,
Android's `Store.kt`, and the desktop's `inbox/mod.rs`, and the rules
for notifications four times. The clients sort and draw from the view.

## The clients

The web UI, the Android app, and the desktop app change together. This
section records what Chris chose from the design comps.

### The inbox

The inbox has four sections, top to bottom: "Waiting on you",
"Ongoing · N", "Unread · N", and "Earlier". Ongoing sorts urgent
first, then unread, then by `updated`. An ongoing exchange is a row
in Ongoing while it lasts, and a history row in Earlier once it ends.

- An ongoing row uses the row the clients draw today. Its meta line
  says how long it has gone on (`for 40m`) or when it ends
  (`until 15:00`), and the time beside its title is `updated`. Its
  choices, such as Silence, are on the row, as they are on an unread
  alert today.
- A firing alert offers choices but no `prompt`, so it is in Ongoing,
  not "Waiting on you". `waiting` keeps today's rule for that.
- An update that rose to `urgent` carries an `URGENT` tag in the fire
  color and "rose to urgent 2m ago", and is unread again.
- The section has a cap, so that a storm cannot push Unread off the
  screen. Past 3 rows, a read ongoing row shrinks to one line. Past 5,
  rows with the same title merge into one, such as
  "KubePodCrashLooping × 22", and the section ends with "Show N more
  ongoing" and its own "Mark all read". The merge is a function of the
  titles in the list each client already holds, so a live update of
  one exchange redraws the merged row without a second request.
- When nothing waits and nothing is unread, the inbox says "You're all
  caught up. 3 things are still going on."
- An ended episode collapses with the earlier episodes of its key into
  one Earlier row, "Resolved after 22m · 2 times today", by plan 18's
  rule for rows with one key. The open episode says "3rd time today".
- An ended row says how it ended. A `problem` its sender ended has the
  resolved badge and "Resolved after 22m". One whose lease ran out
  keeps the problem badge and says "No end reported in 7d". One with
  `until` says "Ended after 47m", or "Ended 18m early".

### One exchange

An exchange's page draws its current revision, in place, and keeps no
history of earlier revisions. A system notification that still shows
is redrawn in place.

Ending an exchange by hand asks for a confirmation in place that names
who it ends for, such as "End for everyone in @homelab?". An Undo after
one tap would need the client to hold the end for about 5 seconds,
because the server cannot undo an end.

### The tray

The desktop tray lists up to 5 ongoing exchanges under an "Ongoing"
heading, each with a submenu of its choices and Open, as a question has
today. The icon's count stays the number of questions, and its dot
turns red while anything urgent goes on.

## Groups

An ongoing exchange to a group is read per member, as every exchange to
a group is. The same key sent to `@chris` and to `@homelab` makes two
exchanges, which end separately. A sender picks one audience.

An agent that joins a group to see its situations can also answer the
group's questions, since the first member to reply wins. The skills say
that a group with agents in it should receive no question meant for a
person.

## The home lab

This plan changes transom. The home lab's changes land in its own
repository, after the release.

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
episodes is not a situation.

Alerts tuning reads a week back, and the home lab keeps transom's
default `retention` of 2 days. The home lab either sets `retention`
to 8 days or runs tuning every day.

The home lab has no group today; every relay sends to `@chris`. A
`@homelab` group with Chris, the operations Mandate, and the Consoles,
each accepting the invitation in its home script, comes with the
migration.

## Not in this plan

- A scheduled start, as above.
- Acknowledgement, as above.
- A way for a sender to make an update sound.
- Threads, or more than one reply per revision.
- A structured scope field. Agents read the scope from the body, as they
  read the issue's body today.
- Queries past retention.
