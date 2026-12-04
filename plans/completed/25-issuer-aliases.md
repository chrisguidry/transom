# 25, Issuer aliases

Built on 2026-11-18. Recorded on 2026-12-04 from `README.md` and the
commit that built it, e966530. The test results were not recorded.

## Problem

An agent on a Kubernetes cluster can run under several
`ServiceAccount`s, one for each set of permissions its work needs. Each
is a different subject, so each became its own individual, with its own
name, webhook, and consent to ask for.

## Design

From `README.md`, "Running it": an issuer's `aliases` make some of its
subjects sign in as another subject's individual, for an agent that
runs under several workload identities. Each is `pattern=subject`, in
a YAML list or separated by spaces in the environment, and a pattern
that ends in `*` matches every subject that starts with the rest of it:
`TRANSOM_ISSUERS__CLUSTER__ALIASES='system:serviceaccount:example:fixer--*=system:serviceaccount:example:fixer'`.
The first alias that matches decides.

Only the server's settings can add an alias, so a workload cannot
attach itself to an individual or claim a subject that has not signed
in yet.
