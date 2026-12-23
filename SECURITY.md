# BeeCache security review guidance

Use [ADR-010](docs/adr/010-security.md) and the
[local security policy](docs/development/SECURITY.md). Review changes against
the PR base and identify the exact head, affected lines, trigger, impact
and a safe regression check. Keep credentials and raw scanner output private.
Avoid public disclosure of sensitive reproduction details.

- Verify that untrusted network input stays bounded and that listener defaults,
  shutdown and logging preserve isolation.
- Check download origins, integrity checks, scanner failures and privileges.
  A rejected build must leave the working image tag unchanged. Confirm that
  the ID inspected by Grype is the only ID promoted after policy success.
- Review residual risks separately from fixable findings. Check that
  CI and local tooling never mount host credentials or engine sockets.

Follow the [review workflow](docs/development/HARNESS.md#branch-and-review-workflow).
Report code and security review coverage independently for each head.
