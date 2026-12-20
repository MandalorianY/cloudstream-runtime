import Foundation
import ExtensionFoundation

/// Platform process creation is injected so admission also covers an in-flight launch.
protocol RuntimeHelperLaunching: Sendable {
	@MainActor
	func launch(host: RuntimeHostConfiguration, onInterruption: @escaping @Sendable () -> Void) async throws
		-> AppExtensionProcess
}

struct SystemRuntimeHelperLauncher: RuntimeHelperLaunching {
	enum Stage: String {
		case discovery, identity, processStarted
	}
	var onStage: @Sendable (Stage) -> Void = { _ in }

	@MainActor
	func launch(host: RuntimeHostConfiguration, onInterruption: @escaping @Sendable () -> Void) async throws
		-> AppExtensionProcess {
		onStage(.discovery)
		let monitor = try await AppExtensionPoint.Monitor(appExtensionPoint: host.extensionPoint)
		let identity = try await RuntimeHelperDiscovery.first {
			monitor.identities.first { $0.bundleIdentifier == host.helperBundleIdentifier }
		}
		onStage(.identity)
		let process = try await AppExtensionProcess(configuration: Self.configuration(
			identity: identity,
			onInterruption: onInterruption
		))
		onStage(.processStarted)
		return process
	}

	private nonisolated static func configuration(
		identity: AppExtensionIdentity,
		onInterruption: @escaping @Sendable () -> Void
	) -> sending AppExtensionProcess.Configuration {
		AppExtensionProcess.Configuration(appExtensionIdentity: identity, onInterruption: onInterruption)
	}
}
