# 24, The stages

Stages 1 to 4 were built by 2026-11-05, the date their plans closed.
Recorded on 2026-12-04 from `plans/00-design.md`, where the stages were
the order of the first work. Stage 5 is not built:
[plan 12](../12-integrations.md) covers it. The test results were not
recorded.

## Stages

1. **The server, end to end from a browser.** Notifications, questions,
   answers, webhooks, the web UI, and the MCP server. Done when an
   agent asks a question, a person answers it in a browser, and the
   agent gets the answer. This stage also adds RFC 9421 verification to
   [wicket](https://tangled.org/guid.foo/wicket), so a webhook can wake
   an agent through it.
2. **The Android app.** The inbox and answerable notifications, over a
   connection held open to the server. Done when the end-to-end test
   answers a question from a notification on an emulator.
3. **The wake-up gateway.** Done when a phone that has sat idle gets a
   question within seconds.
4. **Releases.** Published images and signed APKs from every push to
   `main`, and the transom.sh site.
5. **Integrations.** Sources like Alertmanager publish to transom
   directly, without a relay in front of them.
