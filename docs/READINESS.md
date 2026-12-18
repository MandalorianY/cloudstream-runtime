# Open-source readiness: standalone runtime

Scope: the runtime source tree, not the parent application, hosted services or
a signed binary. A checked box records a local check, not release approval.

## Local checks

- [x] [Setup and offline examples](../README.md#run-without-an-app), architecture,
      contribution guide, conduct policy, security reporting and changelog present.
- [x] GPL license, upstream dexvm license, SDK inventory and notices
      present. All 20 pinned library inputs checked against SHA-256.
      All seven dependency DEX files reproduced byte-for-byte with `make sdk-check`.
      Jackson notices are retained alongside the [SDK licenses](../Adapters/Cloudstream/SDK/Licenses).
- [x] [Artifact register](../distribution.json) and [source records](../Sources/README.md)
      cover the Cloudstream and NiceHttp conversions.
- [x] Dependabot covers Cargo and GitHub Actions. Action references use full
      commit hashes. The security workflow checks downloaded tool hashes.
- [x] Local source and history scans, advisory audit and workflow lint.
- [x] Standalone Rust, Python, C and offline conformance checks.
- [x] Swift contract tests and type checking of both Apple execution modes.
      This does not certify playback, browser challenges or on-device isolation.

## Repeat before sharing a revision

Use a clean standalone checkout and the [listed tools](RELEASING.md#candidate-checklist).
Build the SDK and test fixtures with `make sdk-build fixtures-build`, then run
`make readiness` for security, portable verification, conformance and the
clean-tree distribution gate. When changing the SDK, also run [the SDK checks](../README.md#bundled-library-bytecode). On macOS also run `make verify-ios`. Rerun after
any change to the candidate. Keep the conformance output under `build/` local.

- [ ] Select the exact revision and verify that it includes all files under
      `Sources/`, `.github/`, and the SDK license directory. Run the above gates
      on that revision, not just a local snapshot.
- [ ] Review rights to redistribute the actual artifacts and any history
      being shared. A clean scanner result does not establish permission.
- [ ] Before claiming device support, attach measurements from the named host.
      Use the [strict evidence gate](../Tests/Conformance/README.md#platform-capability-reports).

Publishing, hosted settings and binary release steps are outside this checklist.
