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
For sensitive changes complete a [Local Security Review](docs/development/SECURITY.md#local-security-review).
Report it separately from Codex Code Review and Codex Security Review for
each head. Follow the [availability policy](docs/development/HARNESS.md#review-availability)
when remote evidence is missing. Keep sensitive details out of public PRs.
