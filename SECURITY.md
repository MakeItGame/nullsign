# Security policy

Nullsign is an authentication service, so security reports are very welcome.

Please **do not open a public issue** for a vulnerability. Instead, report it
privately through GitHub:
[Report a vulnerability](../../security/advisories/new).

Include what you found, how to reproduce it, and what an attacker could do with
it. You will get a reply as soon as possible, and credit in the fix if you want
it.

## Supported versions

Security fixes go into the newest release. Run the newest `1.x` image
(`NULLSIGN_VERSION` in `.env`) to get them.

## Status

Nullsign 1.0 is in production use. Its code has automated tests for the
passkey and OpenID Connect checks, and its dependencies are audited against
the RustSec database every week, but it has **not** had an external
security audit yet. If you can help with one, please get in touch through
the link above.
