---
name: install
description: "Run a transom server and install its apps: Redis with append-only persistence, the image and its tags, the settings file and the TRANSOM_ environment variables, trusted token issuers, their aliases, and their subject claims, retention, a watchdog URL, replicas behind one load balancer, the desktop app from its apt repository, and the Android app with Obtainium. Use when setting up transom for the first time, adding an issuer, changing a setting, running more than one server, or installing the Linux or Android app."
---

# Install transom

A transom server is one process, `transom serve`, that keeps its data
in one Redis. People and agents sign in through token issuers that the
settings name. The apps connect to a server that is already running.

## What the server needs

- [Redis](https://redis.io/), run with append-only persistence
  (`appendonly yes`). Without it, Redis can lose an answer after
  someone gave it, which is the worst failure transom can have.
- At least one token issuer: an
  [OpenID Connect](https://openid.net/developers/how-connect-works/)
  provider such as [Authentik](https://goauthentik.io/) for people, or a
  [Kubernetes](https://kubernetes.io/) cluster's `ServiceAccount` tokens
  for agents. transom verifies each token against its issuer's
  published keys, and it has no passwords or API keys.
- A container runtime, such as [Docker](https://www.docker.com/).

## The image

The image is `ghcr.io/chrisguidry/transom`. Each tag is the release's
UTC time and short commit, such as `20261204111454-ddc63de`, so the
last tag in sorted order is the newest. There is no `latest` tag. List
the releases:

```sh
gh release list --repo chrisguidry/transom --limit 5
```

The image contains only the `transom` binary and the public CA
certificates. It listens on port 8080 as user `65532`.

## Settings

transom reads its settings from a YAML file and from `TRANSOM_`
environment variables. `--config` or `TRANSOM_CONFIG` names the file.
The environment overrides the file, and it can replace the file
entirely. A double underscore separates nested keys, so
`TRANSOM_ISSUERS__AUTHENTIK__URL` is the `url` of the issuer named
`authentik`.

```yaml
redis_url: redis://redis:6379
public_url: https://transom.example.com
issuers:
  authentik:
    url: https://auth.example.com/application/o/transom/
    audience: transom
    name_claim: preferred_username
    client_id: transom
    client_secret: "…"
```

```sh
docker run -p 8080:8080 -v "$PWD/transom.yaml:/transom.yaml:ro" \
  ghcr.io/chrisguidry/transom:<tag> serve --config /transom.yaml
```

| Setting | Default | What it does |
|---|---|---|
| `listen` | `0.0.0.0:8080` | The address people and agents reach. |
| `redis_url` | `redis://127.0.0.1:6379` | The Redis that holds everything. |
| `redis_prefix` | `transom` | The start of every key transom writes, so transom can share a Redis. |
| `public_url` | the request's host | The URL people reach transom at. Browser sign-in sends the issuer back to it. Pairing a device that has no browser needs an `https` one. |
| `issuers` | none | The trusted issuers, by name. See below. |
| `retention` | `2d` | How long transom keeps an exchange after it ends, or a notification after it arrives, before it deletes it: seconds, or a duration such as `36h`. An open question and an open ongoing exchange are kept until they end. |
| `ongoing_ttl` | `7d` | The lease of an ongoing exchange whose send gives neither `ttl` nor `until`: how long it stays open after its latest send before it ends with no end reported. Seconds, or a duration such as `3d`. |
| `watchdog_url` | none | A URL that transom sends a `GET` to every `watchdog_interval` while it can reach Redis, for a dead man's switch such as a [healthchecks.io](https://healthchecks.io/) check. |
| `watchdog_interval` | `10m` | How often transom sends that `GET`. |
| `metrics_listen` | none | Where transom serves [Prometheus](https://prometheus.io/) metrics. The [`troubleshoot`](../troubleshoot/SKILL.md) skill covers them. |
| `app_callbacks` | the official apps' callbacks | Where the apps may ask transom to send their sign-in code. When you build the apps with your own key, name your own callbacks here. |
| `wake_gateway` | `https://wake.transom.sh/` | The gateway that wakes phones running the official Android app. When you build the app with your own [Firebase](https://firebase.google.com/) project, run the gateway yourself and name it here. |

## Issuers

Each issuer takes these fields:

| Field | What it does |
|---|---|
| `url` | The issuer's URL. It must equal the `iss` claim of its tokens. |
| `audience` | The audience that its tokens must be issued for. |
| `name_claim` | The claim that names an individual the first time it signs in without choosing a name. |
| `client_id`, `client_secret` | The client that transom uses to sign people in to a browser. The sign-in page offers each issuer that has a `client_id`. |
| `label` | The issuer's name on the sign-in page. |
| `ca_file` | A CA certificate to trust when transom fetches the issuer's keys, for an issuer that signs its own certificates. |
| `token_file` | A token to send when transom fetches the issuer's keys, for an issuer that serves them only to callers it knows. transom reads it on every fetch. |
| `subject_claim` | A JSON pointer to the claim that names the individual in place of `sub`. See below. |
| `aliases` | Subjects that sign in as another subject's individual. See below. |

For browser sign-in, allow transom's client to redirect to
`<public_url>/login/callback` at the issuer.

### Aliases

An agent that runs under several workload identities, such as several
`ServiceAccount`s, can sign in as one individual. Each alias is
`pattern=subject`, in a YAML list or separated by spaces in the
environment. A pattern that ends in `*` matches every subject that
starts with the rest of it. The first alias that matches decides:

```sh
TRANSOM_ISSUERS__CLUSTER__ALIASES='system:serviceaccount:example:fixer--*=system:serviceaccount:example:fixer'
```

Only the settings can add an alias. No request can.

### The subject claim

A token's issuer and subject name one individual, and the subject is
the token's `sub` claim. An issuer whose subjects name workloads can
name the individual from another claim instead: `subject_claim` is a
[JSON pointer](https://www.rfc-editor.org/rfc/rfc6901) to a claim whose
value is a string. For a Kubernetes cluster where each agent runs in a
namespace of its own, the namespace in a `ServiceAccount` token makes
every account in it one individual:

```sh
TRANSOM_ISSUERS__CLUSTER__SUBJECT_CLAIM=/kubernetes.io/namespace
```

A pointer starts with `/` and separates nested claims with `/`. Write a
`/` inside a claim's name as `~1`, and a `~` as `~0`. transom refuses
to start with a pointer that does not start with `/`, that has a `~`
that is not `~0` or `~1`, or that names `sub`, which is the subject
without a subject claim.

transom refuses a token, with `401`, when the pointer names no claim in
it or a claim whose value is not a string. It never falls back to `sub`.

The claim's value is the subject that the rest of the settings see.
`aliases` match it, not `sub`. `name_claim` still names a new individual
from a top-level claim.

transom binds an individual to an issuer and a subject, so after
`subject_claim` is set or changed on an issuer in use, a token's new
subject is bound to no individual. Its first request becomes a new
individual, or answers `409` when the token carries no name. A session
that a browser or the app already started keeps the subject it started
with. To keep an individual across the change, bind its new subject to
it before the change. The hash `<redis_prefix>:bindings`, which is
`transom:bindings` by default, maps each issuer and subject, written as
a JSON array with no spaces, to an individual's id:

```sh
id=$(redis-cli HGET transom:bindings '["https://kubernetes.default.svc.cluster.local","system:serviceaccount:example:fixer"]')
redis-cli HSET transom:bindings '["https://kubernetes.default.svc.cluster.local","example"]' "$id"
```

## More than one server

Several transom processes can share one Redis and one `redis_prefix`
behind one load balancer. Any of them can stop at any time.
[Plan 17](../../plans/completed/17-replicas.md) describes how.

## The desktop app

The Linux app is built on Ubuntu 26.04 and needs
[GTK](https://www.gtk.org/) 4.16 and
[libadwaita](https://gnome.pages.gitlab.gnome.org/libadwaita/) 1.6 or
later. Each GitHub release has `transom-desktop_<tag>_amd64.deb`, the
APK, and `SHA256SUMS`. Download the package and `SHA256SUMS` from the
latest release, check them, and install:

```sh
gh attestation verify transom-desktop_<tag>_amd64.deb --repo chrisguidry/transom
sha256sum --check --ignore-missing SHA256SUMS
sudo apt install ./transom-desktop_<tag>_amd64.deb
```

The package adds the apt source at `https://transom.sh/apt`, so
`apt upgrade` updates the app from then on. To install the app through
apt from the start:

```sh
sudo curl --fail --location --output /usr/share/keyrings/transom-archive-keyring.asc \
    https://transom.sh/apt/transom-archive-keyring.asc
sudo tee /etc/apt/sources.list.d/transom.sources <<'EOF'
Types: deb
URIs: https://transom.sh/apt
Suites: stable
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/transom-archive-keyring.asc
EOF
sudo apt update
sudo apt install transom-desktop
```

The key's fingerprint is
`0C94 8EC6 46FE 9B44 ABFB 73C7 B8DF 7C6F 796A A1AB`. Start transom from
the app grid, sign in to your server, and turn on "Start transom when
you log in" in its settings. `desktop/README.md` has the rest, such as
how to stop the updates.

## The Android app

In [Obtainium](https://github.com/ImranR98/Obtainium), add an app with
the source URL `https://github.com/chrisguidry/transom`. Obtainium
offers the newest release's APK, and it installs each later release as
an update. Before you install the first APK, verify it:

```sh
gh attestation verify transom-<tag>.apk --repo chrisguidry/transom
sha256sum --check --ignore-missing SHA256SUMS
apksigner verify --print-certs transom-<tag>.apk
```

`apksigner` is in the Android SDK's build tools. It prints the signing
certificate's SHA-256 digest, which must equal the release
certificate's fingerprint in lower case and without its colons:

```
43:9B:0D:00:20:3D:3C:E2:04:F3:A0:11:D0:52:52:9A:F0:ED:B2:7E:6B:5A:38:F4:8A:2C:50:4F:50:41:DB:37
```

Once the first APK is installed, Android refuses an update signed with
any other key.

A release builds its server and its apps from one commit, so an app
is never newer than the server of the same tag.

## A device with no browser

A device that has a camera and no browser, and that speaks transom's
HTTP API, signs in by scanning a code:

1. Set `public_url` to an `https` address that the device can reach.
2. In the web UI, open Devices and choose "Pair a device". transom sends
   your browser to your issuer again, so that the device gets a session
   of its own.
3. Your browser comes back to a page with a code. Scan it with the
   device. Show the code to no one else: whoever scans it signs in as
   you. It works once, within five minutes. If it was already used or
   has expired, begin again.
4. A device that used the code shows up on your Devices page, where
   Forget ends its access. The device adds itself there with a `PUT`
   to `/@you/devices/<id>`. One that does not is signed out after 10
   minutes, however much it uses its session.

Only the web UI shows this code. The code under "Pair a phone" holds
nothing but the server's address, for the Android app to scan.
