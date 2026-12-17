import Foundation

enum RuntimeHostError: Error, Equatable { case tooLarge, unavailable }

nonisolated enum RuntimeTransportInput {
	case http(RuntimeNetworkRequest)
	case command(Data)
	case event(Data)
	case cancelOutstanding
}
typealias RuntimeCompletion = @Sendable (Data) -> Void
typealias RuntimeTransportCompletion = @Sendable (RuntimeTransportReply) -> Void

/// Each submission completes exactly once, including cancellation and denial.
protocol RuntimeHTTPBroker: Sendable {
	var availableServices: RuntimeServices { get }
	func submit(_ input: RuntimeTransportInput, finish: @escaping RuntimeTransportCompletion)
	func cancel()
}
