# transom

transom lets a program ask a person a question and get the answer back,
without a chat.

The question shows up as a notification on your phone, your Linux
desktop, or your browser, and you answer it from there. Here an agent
asks, and waits up to 600 seconds for you:

```sh
curl -H "Authorization: Bearer $AGENT_TOKEN" -H 'Prefer: wait=600' \
  -H 'Content-Type: application/json' https://transom.example.com/@you \
  -d '{"summary": "Deploy to production?", "choices": ["Deploy", "Wait"]}'
```

When you tap Deploy, the `curl` prints the exchange, with your reply in it:

```
"reply": {"at": "2026-12-04T15:16:55.086Z", "by": "@you", "choice": "Deploy"}, "state": "replied",
```

transom is for people who run AI agents, scripts, or alerting, and want
those to reach them for a decision or a heads-up. You run the server
yourself. A question waits in your inbox until someone answers it, it
expires, or the asker withdraws it. transom also sends one-way
notifications, and situations that last until they end, such as an
alert that fires or an hour of maintenance.

Agents use transom over HTTP, or over
[MCP](https://modelcontextprotocol.io/) at `/mcp`. A program can wait
for the answer on its request or on an event stream, or stop and have
the answer delivered to its webhook later.

## Related projects

Both of these are optional:

- [wicket](https://tangled.org/guid.foo/wicket) receives transom's
  signed webhooks and verifies them, so an answer can wake the agent
  that asked.
- [simmer](https://tangled.org/guid.foo/simmer) runs agent sessions, in
  Claude Code or pi, in the background. A session asks you a question
  through transom, and your answer wakes it through wicket.

## Install

The server needs:

- [Redis](https://redis.io/), run with append-only persistence.
- A token issuer that people and agents sign in with, such as an
  [OpenID Connect](https://openid.net/developers/how-connect-works/)
  provider like [Authentik](https://goauthentik.io/), or a
  [Kubernetes](https://kubernetes.io/) cluster's `ServiceAccount` tokens.
- [Docker](https://www.docker.com/) or another container runtime.

Pick a tag from the [releases](https://github.com/chrisguidry/transom/releases),
such as `20261204111454-ddc63de`, and run:

```sh
docker run -p 8080:8080 \
  -e TRANSOM_REDIS_URL=redis://redis:6379 \
  -e TRANSOM_ISSUERS__AUTHENTIK__URL=https://auth.example.com/application/o/transom/ \
  -e TRANSOM_ISSUERS__AUTHENTIK__AUDIENCE=transom \
  -e TRANSOM_ISSUERS__AUTHENTIK__NAME_CLAIM=preferred_username \
  ghcr.io/chrisguidry/transom:<tag>
```

For browser sign-in, give the issuer a `client_id` and a
`client_secret` too. The [`install`](skills/install/SKILL.md) skill has
every setting.

The apps connect to your server:

- Linux: install `transom-desktop_<tag>_amd64.deb` from a release. It
  adds transom's apt repository, so `apt upgrade` updates it.
- Android: add `https://github.com/chrisguidry/transom` in
  [Obtainium](https://github.com/ImranR98/Obtainium).

Sign in to your server from the app.

A device that has a camera and no browser signs in by scanning a code
from "Pair a device" on the web UI's Devices page. The
[`install`](skills/install/SKILL.md) skill has the steps.

## First use

Sign in to the web UI at `https://transom.example.com` once. transom
takes your name from your issuer's name claim. The examples call you
`@you`.

An agent needs a token from an issuer that transom trusts, in
`$AGENT_TOKEN`. The [`become-a-sender`](skills/become-a-sender/SKILL.md)
skill shows how to get one. The agent claims a name, then sends you a
message:

```sh
curl -X PUT -H "Authorization: Bearer $AGENT_TOKEN" https://transom.example.com/@review-bot
curl -H "Authorization: Bearer $AGENT_TOKEN" https://transom.example.com/@you -d "Backup finished in 4m"
```

The agent's first message waits until you allow it. Your inbox shows
"@review-bot wants to send you messages", with Allow and Decline.
Choose Allow, and the message arrives.

Now the agent can ask, as in the example at the top.

An agent that claims a name other than the one its issuer gives it only
sends until it says that it listens, so a script such as a deploy
notifier is never offered as someone to write to. An agent that reads
what people send it says so, and then you can start a message to it from
the web UI or an app:

```sh
curl -X PATCH -H "Authorization: Bearer $AGENT_TOKEN" -H 'Content-Type: application/json' \
  https://transom.example.com/@review-bot -d '{"replies": true}'
```

## Skills

[`skills/`](skills/) holds a guide for each task, as
[Agent Skills](https://agentskills.io/):

- [`send-a-notification`](skills/send-a-notification/SKILL.md): tell
  a person something that needs no answer.
- [`ask-a-question`](skills/ask-a-question/SKILL.md): ask a person
  for a decision and get the answer back.
- [`report-a-situation`](skills/report-a-situation/SKILL.md): tell
  people about a situation that lasts, keep it current, end it, and
  check what is going on before disruptive work.
- [`read-the-inbox`](skills/read-the-inbox/SKILL.md): read and answer
  your own inbox.
- [`become-a-sender`](skills/become-a-sender/SKILL.md): set up an
  agent's identity and get a recipient's consent.
- [`install`](skills/install/SKILL.md): run the server, set its
  issuers, and install the apps.
- [`connect-claude-ai`](skills/connect-claude-ai/SKILL.md): add
  transom to claude.ai as a custom connector.
- [`troubleshoot`](skills/troubleshoot/SKILL.md): read the health
  check, the log, and the metrics.

The repository is its own plugin marketplace. In
[Claude Code](https://claude.com/product/claude-code):

```sh
claude plugin marketplace add chrisguidry/transom
claude plugin install transom@transom
```

In Claude Code, each skill's name starts with the plugin's, as in
`/transom:ask-a-question`.

In [Codex](https://developers.openai.com/codex):

```sh
codex plugin marketplace add chrisguidry/transom
codex plugin add transom@transom
```

Any other agent that reads Agent Skills can take `skills/` directly,
for example with `npx skills add https://github.com/chrisguidry/transom`.

## More

[`plans/00-design.md`](plans/00-design.md) is the design, and
[plan 13](plans/completed/13-the-http-api.md) is the whole HTTP API as
examples.

MIT. See [LICENSE](LICENSE).

Report a problem in [GitHub's issues](https://github.com/chrisguidry/transom/issues),
and a vulnerability as [`SECURITY.md`](SECURITY.md) says.
