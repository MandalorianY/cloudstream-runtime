# Reviewing a runtime boundary

## Evidence

Run `make architecture-check` for the [Rust policies](../../Bridge/tests/architecture.rs).
The [control workspace](../../Bridge/tests/architecture/controls.rs) uses local
Cargo packages, including an aliased adapter, to distinguish a forbidden import
from a discovery or parsing failure. Keep the allowed composition case too.
`make check` also covers manifests, Swift exports and repository isolation.

Each adapter crate directly under `Adapters/` gets a separate layer. The recursive
cycle rule checks first-party implementation files, not the vendored VM.
It excludes crate facades and plain module declarations. A cycle through the
parent implementing its own subtree is local; cycles between siblings still fail.
The original stricter crate-root and subtitle rules remain. ArchUnitRust sees
inline tests and inactive configuration branches, but not macro expansion.
Check the cited reference before moving code. A test of two modules belongs in
a test module, not in the lower-level production file.

## Measurements

Run `make architecture-report` with stable Rust and the Clippy component.
Outputs in `build/architecture/` are local and replaceable:

- `dependencies.json`: internal file graph. `layers.mmd`: Mermaid graph by
  folder, with counts of file connections, not calls.
- `metrics.json`: distinct incoming and outgoing dependencies, instability,
  statement counts, and LCOM4 for types with at least two methods. A high
  LCOM4 suggests disconnected method groups. Inspect fields and callers;
  a facade or test module can score high without needing a split.
- `complexity.json`: above-threshold Clippy cognitive complexity scores for
  workspace libraries, grouped by file and sorted descending. Linux CI reports
  new or higher scores against the [reviewed baseline](complexity.json).
  Warnings are advisory. A failed analysis is not a clean result.

For a before/after comparison, save the first complexity file outside the
output directory, then run `make architecture-report ARCH_BASELINE=/path/to/before.json`.
Use the same toolchain, target and features. File moves appear as new files;
equal scores do not prove the same functions were measured. Review changes
before lowering a baseline. Never raise it simply to clear a warning.

## Design and review workflow

1. **Designer:** name the observable behavior, state owner, caller and failure
   boundary. For a disputed design, compare two small alternatives against the
   same fixture. Prefer removing a dependency to introducing an interface.
2. **Implementer:** reproduce the failure, change one owner, and run a second
   caller. If the same assumption fails twice, isolate it in a smaller experiment.
3. **Reviewer:** start from the diff and the contract, not the implementation
   rationale. Try a forbidden edge and an allowed one. Check that the behavioral
   test catches a wrong result and survives a private rename. Report remaining
   uncertainty, not just the pass count.

These are review roles, not a requirement to launch agents. If work is explicitly
delegated, give reviewers read-only scope and give each writer distinct files.
The integrating agent reruns the combined checks.

## Ownership audit

- [Runtime and Guest](../../Adapters/Cloudstream/src/lib.rs): Runtime owns
  registrations. Guest borrows the context and provider slice. Preserve that
  split; a high Runtime method count alone is not evidence for another owner.
- [Session](../../Adapters/Cloudstream/src/operations/invocation/session.rs):
  activation and preferences share one invocation lifetime. Provider indices
  and VM object IDs are different identities. Resolve the index at the guest
  boundary; never cache the object ID across invocations.
- [Execution](../../Core/src/resumable.rs): the coroutine owns suspension and
  the ticket has a weak registry reference. Test late completion, cancellation
  and a surviving sibling before changing either lifetime.
- [Capability negotiation](../../Bridge/src/profile.rs): available, granted
  and required services are all raw masks. Their roles are not type-checked.
  Keep validation at negotiation; use distinct internal types if this logic
  gains another caller with a different wire representation.
