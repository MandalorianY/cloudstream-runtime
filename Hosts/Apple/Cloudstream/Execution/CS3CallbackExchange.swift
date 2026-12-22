import Foundation
import ExtensionRuntime

/// One exchange per invocation. Brokers copy borrowed inputs before returning.
final class CS3CallbackExchange {
	private let completion: CheckedContinuation<RuntimeExecutionResult, any Error>
	private let isCancelled: @Sendable () -> Bool
	private let network: (any RuntimeHTTPBroker)?
	private let shouldStop: (@Sendable (Int) -> Bool)?
	private let shouldStopExactAllocation: (@Sendable (Int) -> Bool)?
	init(
		network: (any RuntimeHTTPBroker)?,
		shouldStop: (@Sendable (Int) -> Bool)?,
		shouldStopExactAllocation: (@Sendable (Int) -> Bool)?,
		isCancelled: @escaping @Sendable () -> Bool,
		completion: CheckedContinuation<RuntimeExecutionResult, any Error>
	) {
		self.network = network
		self.shouldStop = shouldStop
		self.shouldStopExactAllocation = shouldStopExactAllocation
		self.isCancelled = isCancelled
		self.completion = completion
	}

	/// Transfer one retain to the executor. Submit immediately: even inline
	/// rejection invokes finish exactly once, consuming the retain.
	func makeServices() -> ERHostServices {
		let memoryPressure: ERMemoryPressureCallback = { bytes, user in
			guard let user else {
				return 0
			}
			let callback = Unmanaged<CS3CallbackExchange>.fromOpaque(user).takeUnretainedValue()
			return callback.shouldStop?(bytes) == true ? 1 : 0
		}
		let exactMemoryPressure: ERMemoryPressureCallback = { bytes, user in
			guard let user else {
				return 0
			}
			let callback = Unmanaged<CS3CallbackExchange>.fromOpaque(user).takeUnretainedValue()
			return callback.shouldStopExactAllocation?(bytes) == true ? 1 : 0
		}
		var services = ERHostServices()
		services.user = Unmanaged.passRetained(self).toOpaque()
		services.available = network?.availableServices.rawValue ?? 0
		services.submit = submit
		services.memoryPressure = shouldStop == nil ? nil : memoryPressure
		services.exactMemoryPressure = shouldStopExactAllocation == nil ? nil : exactMemoryPressure
		services.cancelled = { user in
			guard let user else {
				return 1
			}
			return Unmanaged<CS3CallbackExchange>.fromOpaque(user).takeUnretainedValue().isCancelled() ? 1 : 0
		}
		return services
	}

	static let finish: ERFinish = { output, context in
		guard let context else {
			er_runtime_string_free(output.data)
			return
		}
		Unmanaged<CS3CallbackExchange>.fromOpaque(context).takeRetainedValue().finish(output)
	}

	private func finish(_ output: ERResult) {
		do {
			if RuntimeStatus(rawValue: output.code) == .integrityMismatch {
				er_runtime_string_free(output.data)
				throw RuntimeReply.Failure.invalidManifest
			}
			let data = try RuntimeNativeOutput.consume(output.data, length: output.length)
			completion.resume(returning: RuntimeExecutionResult(data: data, stateChanged: output.changed != 0))
		} catch {
			completion.resume(throwing: error)
		}
	}

	private var submit: ERSubmitV1? {
		guard network != nil else {
			return nil
		}
		return { input, command, ticket, user in
			guard let user,
			      let network = Unmanaged<CS3CallbackExchange>.fromOpaque(user).takeUnretainedValue().network else {
				if let ticket {
					er_runtime_complete_v1(ticket, nil, 0, nil, 0, 0)
				}
				return
			}
			guard let ticket else {
				if let command = command?.pointee, let bytes = command.data {
					let data = Data(bytes: bytes, count: command.length)
					network.submit(data.isEmpty ? .cancelOutstanding : .event(data)) { _ in }
				}
				return
			}
			// Only the single-use ticket survives the submit call. Never borrow VM bytes asynchronously.
			let address = UInt(bitPattern: ticket)
			let complete: RuntimeTransportCompletion = { reply in
				reply.header.withUnsafeBytes { header in
					(reply.body ?? Data()).withUnsafeBytes { body in
						er_runtime_complete_v1(
							UnsafeMutableRawPointer(bitPattern: address),
							header.bindMemory(to: UInt8.self).baseAddress,
							header.count,
							body.bindMemory(to: UInt8.self).baseAddress,
							body.count,
							reply.body == nil ? 0 : 1
						)
					}
				}
			}
			if let input, let request = RuntimeNetworkRequest(native: input.pointee) {
				network.submit(.http(request), finish: complete)
			} else if let command = command?.pointee, let bytes = command.data {
				network.submit(.command(Data(bytes: bytes, count: command.length)), finish: complete)
			} else {
				complete(RuntimeTransportReply(header: Data()))
			}
		}
	}

}

private extension RuntimeNetworkRequest {
	init?(native input: ERHTTPRequestV1) {
		func text(_ span: ERRuntimeBuffer) -> String {
			String(bytes: UnsafeBufferPointer(start: span.data, count: span.length), encoding: .utf8) ?? ""
		}
		guard Self.validIdentityCount(input.clientIdentityCount),
		      input.clientIdentityCount == 0 || input.clientIdentity != nil else {
			return nil
		}
		var identity = [Data]()
		var remaining = RuntimeLimits.identityBytes
		for part in UnsafeBufferPointer(start: input.clientIdentity, count: input.clientIdentityCount) {
			guard let bytes = part.data, part.length > 0,
			      part.length <= min(remaining, RuntimeLimits.identityPartBytes) else {
				return nil
			}
			remaining -= part.length
			identity.append(Data(bytes: bytes, count: part.length))
		}
		let fields = UnsafeBufferPointer(start: input.headers, count: 2 * input.headerCount)
		let headers = stride(from: 0, to: fields.count, by: 2).map { [text(fields[$0]), text(fields[$0 + 1])] }
		var proxy: RuntimeProxyRoute?
		if input.proxyKind.length != 0 {
			guard let kind = RuntimeProxyRoute.Kind(rawValue: text(input.proxyKind)) else {
				return nil
			}
			proxy = RuntimeProxyRoute(kind: kind, host: text(input.proxyHost), port: input.proxyPort)
		}
		self.init(
			url: text(input.url),
			method: text(input.method),
			headers: headers,
			body: input.body.data.map { Data(bytes: $0, count: input.body.length) },
			connectTimeoutMillis: UInt32(exactly: input.connectMillis),
			readTimeoutMillis: UInt32(exactly: input.readMillis),
			followRedirects: input.followRedirects != 0,
			useCaches: input.useCaches != 0,
			poolEpoch: input.poolEpoch,
			proxy: proxy,
			clientIdentity: identity
		)
	}
}

enum RuntimeNativeOutput {
	static func consume(_ output: UnsafeMutablePointer<CChar>?, length: Int? = nil) throws -> Data {
		guard let output else {
			throw RuntimeReply.Failure.unavailable
		}
		let count = length ?? strnlen(output, RuntimeLimits.response + 1)
		guard count <= RuntimeLimits.response else {
			er_runtime_string_free(output)
			throw RuntimeReply.Failure.tooLarge
		}
		return Data(bytesNoCopy: UnsafeMutableRawPointer(output), count: count, deallocator: .custom { pointer, _ in
			er_runtime_string_free(pointer.assumingMemoryBound(to: CChar.self))
		})
	}
}
