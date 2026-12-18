# Contributing to the runtime

Clone the runtime repository itself. You do not need Cloudstream iOS, Xcode,
a simulator, a signed helper or a live provider account for portable changes.
Follow the [quick start](README.md#run-without-an-app) and run `make verify`.
For a faster loop run `make check` and `cargo test --locked -p extension-runtime-core --lib`.

## Choose the boundary

Start with the [extension troubleshooting guide](Tools/Compatibility/README.md)
to diagnose a new package and reproduce a failure without modifying it.

- VM behavior belongs in `Vendor/dexvm`; retain upstream notices and provenance.
- Policies and interfaces belong in `Core`. Do not add a UI, provider identity,
  platform switch or global service registry to the core.
- Extension ecosystem semantics belong in `Adapters/<ecosystem>`. Keep schemas,
  fixtures, parser and response tests together when changing a contract.
- New host bindings implement the [port checklist](Contracts/v1/README.md).
  Keep tools, network clients and platform SDKs out of the portable API.
  For Apple changes, also run `make verify-ios` with the Apple toolchain.
- Host-specific defaults should be injected. Preserve concurrent requests;
  do not fix shared state by serializing all providers.

## Pull requests

Explain the consumer-visible change, compatibility impact and tests run.
Include a small original offline regression fixture where possible. Do not
modify published third-party packages, commit private catalogs, tokens or
live responses, or introduce app-relative paths. Keep optional integration
checks separate from portable tests. Record which platforms were actually
tested. Version breaking contract changes rather than silently changing v1.

## Dependency maintenance

[Dependabot](.github/dependabot.yml) checks the Cargo workspace, including
transitive dependencies, and GitHub Actions every Monday. Review Rust minor
updates separately: even a minor bump can change a pre-1.0 API. Keep action
references pinned to full commit hashes. Check the release tag against the
hash and update its adjacent version comment.

Review both manifest and lockfile diffs. Run `make verify`, `make conformance`
and `make security-check`; run `make verify-ios` for changes affecting Apple
bindings. Do not auto-merge. Security fixes are separate from routine groups.
The SDK inventory and checksummed tools in the supply-chain workflow require
manual review; do not treat them as Cargo dependencies.

## Distribution review

Before distributing the checkout, including its history, account for the
compiled artifacts below. Do not treat an upstream project homepage or a
rolling release URL as proof that the matching source is available.

See [source records](Sources/README.md) for the exact SDK and NiceHttp
revisions, input checksums and D8 conversion steps.
Repeat the source review if any registered bytes change.

For these GPL components, provide corresponding source and clear access
instructions alongside downloads; see [GPLv3 §6](https://opensource.org/license/gpl-3-0).
Keep third-party notices and verify that a clean export passes `make verify`.
Do not publish local caches, captures, signing material or private catalogs.

Keep original fixture source in `Tests/Sources/` and list the expected outputs
in `Tests/Fixtures/packages.json`. Build with `make fixtures-build`; never commit
the compiled packages. Tests use the build receipt to detect stale or modified
outputs. Do not put third-party extension packages in this fixture set.

## From an issue to a patch

Follow the [community expectations](CODE_OF_CONDUCT.md). Report potential
security problems [privately](SECURITY.md). For other failures, include the
revision, OS, host mode, smallest original fixture and expected result.
Discuss changes to the ABI, host grants or new dependencies before coding.

Fork the standalone repository, branch from main and open a focused pull
request. Separate generated updates from unrelated formatting. Document
first-party breaking changes in the [changelog](CHANGELOG.md); update both
host modes and all fixtures together. Preserve published extension bytes.
Never post tokens, cookies, private catalogs or raw device captures.

| Check                   | What it covers                                                                                             |
| ----------------------- | ---------------------------------------------------------------------------------------------------------- |
| `make repository-check` | Documentation links, SDK inventory, provenance hashes and metadata                                         |
| `make test`             | Boundaries, Python and workspace library tests                                                             |
| `make verify`           | Standalone checkout, feature isolation, examples and native consumer                                       |
| `make conformance`      | Offline contracts and capability reports                                                                   |
| `make verify-ios`       | Swift tests and both Apple execution paths at compile time                                                 |
| `make security-check`   | Workflow syntax, Rust advisories, source records and Git history with actionlint, cargo-audit and Gitleaks |

Maintainers: label reports by type and affected boundary. Ask for the missing
reproduction before assigning priority. Review changes to permissions,
cancellation and ownership explicitly. Merge only after required checks and
review; use the [release checklist](docs/RELEASING.md) before distribution.
