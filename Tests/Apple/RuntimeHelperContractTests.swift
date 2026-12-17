import Foundation
import ExtensionFoundation
import Testing

struct RuntimeHelperContractTests {
	@Test("Cancelling an in-flight launch retains admission until launch completes")
	@MainActor
	func cancellationDuringLaunch() async throws {
		let launcher = SuspendedRuntimeLauncher()
		let client = IsolatedRuntimeClient(
			host: RuntimeHelperTestSupport.configuration,
			launcher: launcher
		)
		let request = RuntimeHelperRequest(kind: .archive, package: Data(), libraries: [], request: Data())
		let first = Task { try await client.perform(request) }
		await launcher.waitUntilLaunched()
		first.cancel()
		let next = Task { try await client.perform(request) }
		try await Task.sleep(for: .milliseconds(100))
		#expect(launcher.attempts == 1)
		launcher.finishLaunch()
		await #expect(throws: CancellationError.self) { try await first.value }
		await #expect(throws: RuntimeHostError.self) { try await next.value }
		// Both callers share the in-flight launch; failure reaches both leases.
		#expect(launcher.attempts == 1)
	}

	@Test(
		"An unknown adapter operation fails explicitly in the isolated helper",
		.enabled(if: RuntimeHelperTestSupport.isEmbedded)
	)
	func unsupportedOperation() async throws {
		let request = RuntimeHelperRequest(
			kind: RuntimeHelperRequest.Kind(rawValue: "fixture.unknown"),
			package: Data(),
			libraries: [],
			request: Data()
		)
		let reply = try await RuntimeHelperTestSupport.client().perform(request)
		#expect(reply.failure == .unavailable)
		#expect(reply.processID != ProcessInfo.processInfo.processIdentifier)
	}
}

@MainActor
private final class SuspendedRuntimeLauncher: RuntimeHelperLaunching {
	private(set) var attempts = 0
	private var pending: CheckedContinuation<AppExtensionProcess, any Error>?
	private var started: CheckedContinuation<Void, Never>?
	func launch(host: RuntimeHostConfiguration, onInterruption: @escaping @Sendable () -> Void) async throws
		-> AppExtensionProcess {
		attempts += 1
		guard attempts == 1 else {
			throw RuntimeHostError.unavailable
		}
		return try await withCheckedThrowingContinuation { continuation in
			pending = continuation
			started?.resume()
			started = nil
		}
	}
	func waitUntilLaunched() async {
		guard attempts == 0 else {
			return
		}
		await withCheckedContinuation { started = $0 }
	}
	func finishLaunch() {
		pending?.resume(throwing: RuntimeHostError.unavailable)
		pending = nil
	}
}
