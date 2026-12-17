# Security policy

During pre-release, fixes target the latest main branch. There is no maintained
stable branch. Do not treat in-process execution as process isolation.

## Report privately

Use **Security → Report a vulnerability** in the repository. If unavailable,
ask a maintainer for a private channel without posting the details. Do not
open a public issue or pull request with a sensitive reproduction.

Include the revision, operating system, architecture, host mode, granted
capabilities, expected boundary and observed impact. Prefer an original,
offline reproduction. Never send live credentials, cookies, signing material,
private extension packages or raw captures containing personal data.

Report unexpected network or file access, cross-provider data exposure,
resource-limit failures and unsafe native callback lifetimes privately.
Maintainers should reproduce privately, identify affected revisions, test
both host modes and coordinate disclosure and recovery instructions.

## Host responsibility

Grant only the services an operation needs. Scope storage and sessions per
provider and user. Verify package fingerprints before loading. Keep application
secrets out of the guest environment. A passing fixture is not a security
certification. See the [host contract](Contracts/v1/README.md).
