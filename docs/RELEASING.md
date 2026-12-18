# Publishing Cloudstream Runtime

**Release status: hold.** The repository is public. Visibility and a passing
test run do not establish redistribution permission for the history or
compiled artifacts. No workflow pushes a tag, publishes a crate or uploads a
release.

See the [local readiness checklist](READINESS.md) before selecting a candidate.

## Source and notices

Review [distribution requirements](../CONTRIBUTING.md#distribution-review) and
[GPLv3 section 6](https://opensource.org/license/gpl-3.0). The
[artifact register](../distribution.json) pins the binary digests. Ship the
[source records and conversion instructions](../Sources/README.md) with the
checkout. Keep private packages and live reports out of the release.
Check upstream revision availability again before release. Offline validation
does not establish license compliance or a reproducible build.

Review the rest of the SDK inventory, vendored code, bundled notices and
historical versions separately. Record the review in the release request.

## First public repository

1. Confirm ownership and the standalone remote. Do not push the parent app.
   Use the first README paragraph verbatim for About. Suggested topics:
   `cloudstream`, `cs3`, `dex`, `dalvik`, `rust`, `ffi`, `swift`, `plugin-runtime`.
2. Verify CODEOWNERS access. Enable private vulnerability reporting, dependency
   alerts, Dependabot security updates, secret scanning and push protection.
   Confirm the dependency graph includes the root Cargo workspace and check
   the first Cargo and GitHub Actions update logs. Test the private report route.
3. Require reviewed pull requests to main with passing `portable`, `apple`
   and `audit` checks. Restrict tag creation and disable force pushes.
   Run the workflows privately before changing visibility.
4. Review the exact files and history being shared. Check that the archive
   contains no personal paths, local captures, signing material or credentials.

## Candidate checklist

Run **Standalone runtime → Run workflow** with the distribution check
selected for a private candidate. This is a dry run, not a release.
Use a clean standalone clone. Check out the exact candidate commit. Install
Python 3.14, Rust stable, cargo-audit, Gitleaks and actionlint in addition
to the [build prerequisites](../CONTRIBUTING.md#build-and-test).

```sh
make sdk-fetch fixtures-build
make repository-check
make security-check
make verify
make conformance
make distribution-check
```

On macOS run `make verify-ios`. For supported-host claims use
`make platform-report REQUIRE_EVIDENCE=1 EVIDENCE=/path/to/native.json`
with [current measurements](../Tests/Conformance/README.md). Never publish raw
evidence with private data. Repeat verification on a clean export of the exact
commit, not just a working tree with untracked files.

Choose a prerelease tag such as `v0.1.0-rc.1` only after review. Update the
[changelog](../CHANGELOG.md), document breaking changes and link the exact
commit, SDK inventory, corresponding sources, notices and checksums from
the draft release. Verify downloads before publishing. If a release is bad,
mark it withdrawn, explain the affected revisions and recommend the last
verified commit. Do not move an existing tag.
