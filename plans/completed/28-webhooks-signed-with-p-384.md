# 28, Webhooks signed with ECDSA P-384

Built on 2026-12-03. Recorded on 2026-12-04 from `plans/00-design.md`
and the commits that built it, 412ad0f, 0566d54, df68345, and 89f245f.
The test results were not recorded.

## Problem

[Plan 06](06-webhooks.md) signed webhooks with an Ed25519 key. After
the NSA's advisory of 2026-12-02 on moving off weaker curves, Ed25519
may be weaker than thought.

## Design

From `plans/00-design.md`: webhooks are signed with HTTP Message
Signatures (RFC 9421), using an ECDSA P-384 key (`ecdsa-p384-sha384`)
that only transom holds.

The move took two releases, so that every receiver and every replica
had the new key before any signature named it:

1. The first release generated the P-384 key and published it beside
   the Ed25519 one, and still signed with Ed25519.
2. The next release signs with `ecdsa-p384-sha384` and never generates
   an Ed25519 key.

Each delivery reads the signing key from Redis, generates one only when
Redis has none, and parses it again only when the stored value
changes. A Redis failover can lose the key, and a replica that
generates a new one publishes it, so a key cached at startup would sign
with a key that the JWKS no longer publishes.

Every server has signed with P-384 since the second release, so the
JWKS publishes only that key. An Ed25519 key left in Redis is ignored
until it is deleted by hand.
