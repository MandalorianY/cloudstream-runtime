import ExtensionRuntime

// OpaquePointer lacks Sendable. The immutable handle owns a Rust Arc; Rust locks each
// preparation slot independently. The client retains the handle until all calls return.
// swiftlint:disable:next no_unchecked_sendable
final class CS3ProgramCache: @unchecked Sendable {
	let handle = er_program_cache_new()
	deinit { er_program_cache_free(handle) }
}
