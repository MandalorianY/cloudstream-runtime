# Changelog

## Unreleased

### Added

- SDK license and notice inventory, including the upstream Jackson notices.
- Original catalog fixture for offline benchmarks and bridge tests.
- Weekly dependency checks for Cargo and GitHub Actions. Rust patch
  updates are grouped separately from potentially breaking changes.
- Offline host conformance reports with platform-specific capability evidence.
- Standalone contributor checks for distribution inputs, Apple host exports,
  workflow syntax, dependency advisories and Git history.

### Changed

- Reproduce Kotlin support with Android Build Tools 36.0.0 and the other
  libraries with 37.0.0. `make sdk-check` compares outputs without rewriting them.
- The development toolchain uses Python 3.14. The workspace lockfile updates
  ZIP parsing, P-256, JSON and compression dependencies. Invalid ZIP entry
  names now propagate an error instead of being treated as an ordinary name.

No stable ABI or binary release is announced by this entry.
