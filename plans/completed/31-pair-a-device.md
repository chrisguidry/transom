# 31, Pair a device

Proposed and built on 2026-12-29. The server's tests passed, as "Tests"
describes. No device with a camera has scanned a code yet.

## Problem

The Android and desktop apps sign in through a browser on the same
machine ([plan 09](09-android-app.md), [plan 20](../20-desktop-app.md)):
they open `/login` with a PKCE challenge, and transom sends the browser
back to the app with a one-time code. A small device with a camera and
no browser cannot do that. The code under "Pair a phone" does not help
it, because that code holds only the server's address, and the phone
still signs in through a browser.

## Design

The devices page has "Pair a device", under "Pair a phone". The person
signs in again in the browser they already use, and the browser shows a
QR code that signs the device in.

1. The button sends an htmx `POST` to `/@{name}/devices`. Only the
   identity itself may send it, and a request signed in by cookie needs
   `HX-Request`, as for the page's other actions, so another site cannot
   begin a pairing.
2. transom begins a sign-in with the issuer of the current session, and
   answers with `HX-Redirect`. `login:{state}` holds the session's
   issuer and subject, and the server's origin.
3. When the issuer sends the browser back to `/login/callback`, transom
   refuses with `403` unless the issuer and the subject are the ones it
   kept. Otherwise it mints a one-time code and a PKCE verifier, and
   answers with the page that shows them.
4. The device scans the code and sends the code and the verifier to
   `POST /login/app`. It gets a session token as the apps do, and
   registers itself with the same `PUT` to `/@{name}/devices/{id}`.
   Forget ends its session. A session that registers no device is over
   10 minutes after it starts.

The QR code holds exactly this text:

```
transom-pair:1?server=<percent-encoded origin>&code=<code>&verifier=<verifier>
```

`1` is the version of the format. The origin has its scheme and no path,
such as `https%3A%2F%2Ftransom.example.com`. The code and the verifier
are each 43 characters of URL-safe base64.

## Decisions

- **The person signs in again.** An issuer that rotates refresh tokens
  refuses one used twice, so a device that shared the browser session's
  refresh token would end one of the two sessions. A second sign-in
  gives the device a refresh token of its own. The issuer decides
  whether that sign-in asks the person for anything.
- **The page is the body of the callback's response.** A redirect to a
  page would put the code in a URL, or need somewhere to keep it. The
  session cookie is also `SameSite=Strict`, so a browser may leave it
  off a page that it reaches by the issuer's redirect. The response is
  `Cache-Control: no-store`, and the page puts the devices page's
  address in the address bar, so loading it again does not repeat a
  callback that works once.
- **The code lasts 300 seconds.** A person has to find the device and
  point its camera. The apps redeem their codes at once, and theirs
  still last 60 seconds.
- **The verifier is in the code too.** It adds no secrecy there. It
  keeps `/login/app` the one place that redeems a code, with one rule.
- **The page names the identity**, and warns that whoever scans the code
  signs in as it. It does not show the code or the verifier as text.
  Neither is in a URL, a header, a log line, or a metric.
- **A session that registers no device lasts 10 minutes.** The person
  sees who used the code on the devices page, and ends it there with
  Forget. A session that never registers is not on that page, so
  someone else who scanned the code could hold it for a year unseen.
  Such a session has the field `unregistered`, and use does not extend
  it. Registering a device removes the field and gives the session the
  app's lifetime in one Redis script. A request that read the session
  before the script ran sees the field, and so changes no expiry, so
  registering always wins. A live feed that such a session opened is
  checked when its 10 minutes are over, and closes unless it has
  registered. Only a session from a pairing code has the field: the
  apps' own sign-ins last a year from the start, as before.
- **Pairing needs an `https` `public_url`.** The device sends its session
  token to that address for as long as it is paired. The host of one
  request is not enough to choose it by, and `http` would show the token
  to the network. Without one, the devices page says so in place of the
  button, and the `POST` answers `409`.
- **`POST /@{name}/devices`, and not a path under it.** A device chooses
  its own id, so `/@{name}/devices/pair` could be a device.

## Why only the web UI has it

A screen that belongs in the web UI, the Android app, and the desktop app
changes in all three. This one belongs only in the web UI. The page is a
browser's answer from the issuer: the sign-in is bound to the browser by
a cookie, and the browser that finishes it shows the code. The apps hold
a session token and no browser session, so in them the button could only
open the web UI. A paired device needs nothing new from the apps: their
devices screens list it and forget it like any other.

## Set aside

- **Showing a code on the devices page at once**, from the browser's own
  session. The two sessions would share a refresh token, or the device's
  would have none, and the issuer could then never end it.
- **The device authorization grant**
  ([RFC 8628](https://www.rfc-editor.org/rfc/rfc8628)), where the device
  shows a code and the person types it. transom would need a page to type
  it in and an endpoint for the device to poll, and the device already
  has a camera.

## Skills

The [`install`](../../skills/install/SKILL.md) skill has the steps, and
says what `public_url` must be.

## Tests

`server/src/signin/pairing_tests.rs` runs each case through the router,
with the test issuer and a real Redis. It reads the QR code back from the
page's SVG and checks its exact text. A device trades the code for a
token, registers itself, and is signed out by Forget. A code is refused
the second time and after it expires. A different subject, and the same
subject at another issuer, get no code. Another person's devices page and
a request without `HX-Request` begin nothing. The browser's session goes
on, and it and the device's each refresh twice with an issuer that
rotates refresh tokens. `server/src/signin/unregistered_tests.rs` covers
the lifetimes: use does not extend a session that registered no device,
registering one gives it a year, also beside requests made at the same
time, its live feed closes at the end of its time or goes on once it
registers, and the app's own sign-in lasts a year without a device. The code and the verifier are in no header, log
line, or metric. All of them passed.
