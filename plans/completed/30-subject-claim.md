# 30, The subject claim

Built on 2026-12-09.

## Problem

A Kubernetes cluster's `ServiceAccount` tokens name a workload in
`sub`, such as `system:serviceaccount:example:fixer`. An agent that runs
under several `ServiceAccount`s in its own namespace needs an alias
([plan 25](25-issuer-aliases.md)) for each account, or each pattern of
accounts, and the server's settings must change whenever an agent adds
one. The token already says which namespace the account is in, under
the nested claim `kubernetes.io.namespace`. `name_claim` reads only a
top-level claim, so nothing in the settings could use it.

## Design

An issuer's optional `subject_claim` is a
[JSON pointer](https://www.rfc-editor.org/rfc/rfc6901) to a claim whose
string value is the subject in place of `sub`, such as
`TRANSOM_ISSUERS__CLUSTER__SUBJECT_CLAIM=/kubernetes.io/namespace`.
`Claims::subject` in `server/src/signin/issuer.rs` reads it, for a
bearer token and for a browser's ID token alike.

- **A pointer starts with `/`, escapes only `~0` and `~1`, and does
  not name `sub`.** The settings refuse any other, so a pointer that
  would refuse every sign-in at run time stops the server at start.
  `sub` is the subject without a subject claim, and transom reads it
  apart from the other claims, so a pointer to it or into it would find
  no string.
- **A token without a string there is refused** with `401`, counted as
  `invalid`. Falling back to `sub` would sign the token in as a
  different individual than the issuer's other tokens name, and could
  create one.
- **The aliases match the claim's value.** The claim replaces `sub` as
  the subject before anything else reads it, so the bindings, the
  aliases, the log, and the sessions all see one subject.
- **`name_claim` does not change.** It names a new individual from a
  top-level claim, and an issuer without one, such as a Kubernetes
  cluster, leaves the individual to claim its name.

Setting `subject_claim` on an issuer in use gives its tokens subjects
that no individual is bound to. The install skill shows how to bind an
individual's new subject in Redis before the change.

## Tests

`server/src/settings/tests.rs` reads the pointer from the environment,
and refuses one without a leading `/`, one with an escape other than
`~0` or `~1`, and one that names `sub`. `server/src/signin/tests.rs`
signs in by a nested claim, by escaped `/` and `~` in claims' names, through
an alias, and with a name claim, and refuses a token whose pointer
finds nothing, a number, or an object. `server/src/signin/browser_tests.rs`
signs two browsers with different subjects in as one person, and
refuses an ID token without the claim. All of them passed.
