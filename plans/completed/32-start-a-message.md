# 32, Start a message

Proposed on 2026-12-29. Built on 2026-12-30: all of it, in the server,
the web UI, the Android app and the desktop app.

The tests described under "How it will be proved" pass, with those of
each app: 805 of the server's, 853 of the Android app's and 407 of the
desktop app's. The Android end-to-end test, on an emulator, wrote a
message in the app, and the reply to it showed as a notification that
opened the exchange. The web page was clicked through in a browser: a
double click sent one message, and a try after the server came back made
no second one. The desktop app kept a message through a restart while
the server was away and sent it once. Nothing had run on a phone when
this was written.

A person can answer an agent from the web UI and the apps, but cannot
send it anything. The server takes a message from anyone who is signed
in, so what is missing is around it: nothing in the clients writes a
message, no client knows whom a person may write to, an agent that a
person allowed has allowed no one itself, and a person hears nothing
when their question is answered.

## Whoever you allowed, you can answer

A sender reaches a recipient when the recipient allowed it, as now, or
when the sender itself allowed the recipient earlier. The recipient
asked to send to the sender then, so both ends agreed to the exchange
of messages between them: the principle of consent stands, and one
answer covers both directions. An agent that asked a person for
permission needs no step of its own to be written to.

This is worked out when a message is sent, from the grants there are.
It writes no second grant, so it holds for each grant made before it,
and taking a grant back takes back what followed from it.

It holds between individuals. A group's grants are the group's: that a
group allowed a sender lets none of its members write to that sender.

An explicit decline wins over this. A recipient that declined the sender
is still asked, whatever the sender allowed, until the recipient allows
the sender: its own answer says more than what follows from a grant that
it was given. The server remembers a decline from this version on.
Declines made before it were never recorded and cannot be known, so a
recipient that declined someone then can be written to once that person
allows the recipient, and it can decline again only when it is asked.
That is accepted.

A message already held for consent stays held until it is answered. When
its sender has since sent a later one with the same key, which reached
the recipient this way, allowing the sender ends the held one as
`replaced` and leaves the later one alone.

## Whom a person can write to

`GET /@{name}/contacts`, for the caller alone (`403` for anyone else):

```json
{"contacts": [
  {"name": "review-bot", "kind": "individual", "display_name": "Review bot",
   "picture": "https://…/@review-bot/picture?v=…"},
  {"name": "household", "kind": "group", "display_name": null, "picture": null}
]}
```

It lists the individuals and groups that a message from the caller
reaches without being held: those the caller allowed, the groups it is
in, and those it sent to in what the server keeps and that admit it.
`@transom` and the caller are not among them. Those the caller sent to
last come first, then the rest by name.

It is no directory. A client also takes a name typed by hand, and a
message to someone who has not allowed the sender is held for consent
as now, which the client says.

## An answer is news to whoever asked

When someone other than its sender replies to an exchange, it becomes
unread for its sender, and the sender's devices are told, as a
recipient's are when a message arrives:

- The exchange's `read` is `false` for the sender from the reply until
  they mark it read, by the same `PUT /exchanges/{id}/@{name}` and
  `POST /@{name}/read` that recipients use, and `true` after that. For
  a sender whose exchange has no reply from someone else, `read` is
  absent as now. An exchange that was answered before this was built
  is not news.
- A web push `{"event": "replied", "id", "reader", …}` carries what a
  notification shows: who replied, the choice's label or the start of
  the text, their picture, and the message's summary. Phones are woken
  at high priority.
- Reading it on one device clears it on the others, as for an arrival.
  So does whatever takes the answer away before it is read: an update or
  a lapse that clears a situation's reply, retention, and the deletion of
  the group that the exchange went to. A sender's read that comes after
  that succeeds and changes nothing. An answer that its sender reads
  before the server tells the sender's devices of it is not pushed.

`read` being present no longer means that the viewer is a recipient, so
a client decides what a person may do from `replyable` and from whom
the exchange is.

## Sending once

A client that loses its connection cannot tell whether its message
arrived. A POST to `/@{name}` may carry an `Idempotency-Key` header, up
to 64 printable ASCII characters that the client draws at random. The
server keeps each key with its sender for 7 days, and a second POST
with the same key by the same sender creates nothing and answers with
the first one's exchange. Two that race create one. An app's outbox can
then send again until it hears an answer.

## Replies are Markdown

A reply's text is shown as Markdown wherever a message's body is, with
the same limits on what it may hold. An agent's answer has lists, code
and links in it. A person's plain text looks as it did, line breaks
included.

## The New message screen

The web UI, the Android app and the desktop app each get one, opened
from the inbox. It has:

- **To**, from the contacts with their pictures, or a name typed.
- **Message**, plain text that is read as Markdown. Its first line is
  what lists and notifications show, as for any message without a
  summary.
- **Ask** or **Just tell**, with Ask chosen. Ask sends an empty
  `prompt`, so the message waits for a reply. Just tell sends none.

The screen of an exchange with someone the person can write to has
**New message** to them. Sending opens the exchange that was made. The
apps keep an unsent message through a restart, send it from the outbox
they send replies from, and show it as not sent yet.

The first 8 contacts show until something is typed, so the message is not
a long way down. What a person leaves unfinished to one recipient is kept
apart from what they leave to another.

On the web it is the page `/new`, and `/new?to=@review-bot` fills in who
it is to. No name can clash with it, since names live under `/@`. The
browser keeps the message until it is sent, through a reload or a new
sign-in, and sends it under the same key until a word of it changes.
Sending needs JavaScript, as every action in the web UI does.

## Left out

- **Threads.** Plan 29 left them out, and they stay out. An agent that
  needs the context of a new message reads its recent exchanges with
  the sender, which `inbox` lists.
- **A sign that the recipient has started on it.** Read state stays
  private to each recipient.
- **Attachments and choices in what a person writes.** The API takes
  both. The screens can follow when someone wants them.

## Usage documentation

`skills/read-the-inbox` says how an agent finds a message that a person
started and answers it, and `skills/become-a-sender` that whom you
allowed you can write to. The HTTP API is in the `install` skill or
wherever it is documented for users today.

## How it will be proved

Tests against a real Redis for each rule above: both directions of a
grant and its removal, a group's grant giving its members nothing, the
contacts and their order, the sender's read state and the pushes for a
reply by someone else and by the sender itself, two racing sends with
one key. The Android end-to-end test sends a message, and an agent's
reply to it shows as a notification.
