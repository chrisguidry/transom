# Working on transom

[`README.md`](README.md) says what transom is and how to install it.
This file is for changing it.

## Commands

From the root of the repository:

```sh
cargo build --locked --workspace
cargo test --locked --workspace
prek run --all-files                  # every check that CI runs
cargo run -p test-redis               # a Redis for the tests; Ctrl-D or Ctrl-C removes it
docker buildx bake transom --load     # the server's image
claude plugin validate .              # the plugin manifests
```

`rust-toolchain.toml` pins the Rust toolchain. The Android app builds
with [Gradle](https://gradle.org/) from `android/`, and
[`android/README.md`](android/README.md) has its commands. The desktop
app needs the development files of [GTK](https://www.gtk.org/) 4 and
[libadwaita](https://gnome.pages.gitlab.gnome.org/libadwaita/), and
[`desktop/README.md`](desktop/README.md) lists them.

## Layout

| Directory | Part |
|---|---|
| `server/` | The server: the HTTP API, the web UI, the MCP server, and webhook, push, and wake-up delivery. |
| `gateway/` | The wake-up gateway that sends FCM messages for the official Android app, and its Terraform. [`gateway/README.md`](gateway/README.md) covers how it deploys. |
| `android/` | The Android app, in Kotlin. |
| `desktop/` | The Linux desktop app, in Rust with gtk4-rs and libadwaita. |
| `site/` | The transom.sh site, its DNS, and the apt repository's deploy. [`site/README.md`](site/README.md) covers it. |
| `test-issuer/` | A token issuer that signs in whoever asks, for tests that run a real transom. |
| `test-redis/` | Starts a Redis in Docker for the tests and prints its URL. |
| `test-desktop/` | A notification server, tray host, and keyring on a private message bus, for the desktop app's tests. |
| `skills/` | The usage documentation, as Agent Skills. |
| `plans/` | The design and the plans. |

## Conventions

- **Real dependencies in tests.** The tests run against a real
  [Redis](https://redis.io/) that they start with
  [Docker](https://www.docker.com/), so a machine needs only a Docker
  daemon that the `docker` command reaches. Each test process starts
  one container from the image that `test-redis/src/lib.rs` pins, on a
  port that Docker chooses. Its tests share that Redis, each under its
  own key prefix. The container is removed when the process exits,
  however it exits, so any number of checkouts and worktrees can run
  the tests at once. Set `TRANSOM_TEST_REDIS_URL` to use your own
  Redis.
- **The Android tests use the same Redis.** The Android app's tests
  and `android/end-to-end.sh` get their Redis from the `test-redis`
  binary, which keeps that Redis until its standard input closes.
- **Every line is covered.** The coverage gate fails below 100% line
  coverage, except the desktop app's GTK code. `.pre-commit-config.yaml`
  and `.github/workflows/rust.yaml` name the same excluded files, so
  change both together.
- **No file over 500 lines.** [`loq`](https://github.com/jakekaplan/loq)
  enforces it.
- **The clients keep parity.** A screen that the web UI, the Android
  app, and the desktop app should all have lands in all three in the
  same commit. The Android and desktop palette tests read
  `server/src/web/static/transom.css`, so change the apps' colors in
  the same commit as the stylesheet.
- **Sessions.** The apps follow the contract for a session that has
  ended, which [plan 27](plans/completed/27-sessions.md) records.

## How work lands

Changes reach `main` in two ways. The repository's admins push to
`main` directly. Other changes, Dependabot's included, arrive as pull
requests that merge with a squash once the `All checks passed` job
succeeds. `main` keeps a linear history. The `chrisguidry/.github`
repository sets these rules, and transom is in its `checks` tier.

Every push to `main` that touches the server, the gateway, the Android
app, or the desktop app releases all four together, under one tag. The
tag is the run's UTC time and short commit, such as
`20261204111454-ddc63de`. A push that touches none of them, such as one
to the plans or the site, releases nothing. [Plan 23](plans/completed/23-one-release.md) is the
design, and `.github/workflows/ci.yaml` runs it.

Plans are in `plans/`. Read `plans/README.md` before you add, build, or close one.
