import Foundation
import Synchronization
import ExtensionFoundation
import XPC

/// Independent sessions share one bounded helper process and retain their own VM and broker.
actor IsolatedRuntimeClient: RuntimeHostClient {
	let admission = RuntimeRequestAdmission(capacity: 2)
	private let lifetime: RuntimeHelperLifetime
	private let timeout: Duration?
	private let onStarted: @Sendable (Int32) -> Void

	init(
		host: RuntimeHostConfiguration,
		launcher: any RuntimeHelperLaunching = SystemRuntimeHelperLauncher(),
		timeout: Duration? = nil,
		onStarted: @escaping @Sendable (Int32) -> Void = { _ in }
	) {
		lifetime = RuntimeHelperLifetime(host: host, launcher: launcher)
		self.timeout = timeout
		self.onStarted = onStarted
	}

	func invoke(
		makeRequest: @Sendable () async throws -> RuntimeRequest,
		network: (any RuntimeHTTPBroker)?
	) async throws -> RuntimeReply {
		try Task.checkCancellation()
		let request = try await makeRequest()
		let invocation = await RuntimeHelperInvocation(
			lifetime: lifetime,
			network: network,
			timeout: timeout ?? .milliseconds((request.executionTimeoutMillis ?? 60000) + 5000),
			onStarted: onStarted
		)
		let reply = try await withTaskCancellationHandler {
			try await invocation.run(request)
		} onCancel: {
			network?.cancel()
			Task { @MainActor in invocation.cancel() }
		}
		try Task.checkCancellation()
		guard reply.processID > 0, reply.processID != ProcessInfo.processInfo.processIdentifier,
		      reply.data.count <= RuntimeLimits.response else {
			throw RuntimeHostError.unavailable
		}
		return reply
	}
}

/// One owner launches and retires the OS identity. A session can only release its own lease.
@MainActor
private final class RuntimeHelperLifetime {
	private let host: RuntimeHostConfiguration
	private let launcher: any RuntimeHelperLaunching
	private var leases: [UUID: RuntimeHelperExit] = [:]
	private var launch: Task<Void, Never>?
	private var process: AppExtensionProcess?
	private var exit = RuntimeHelperExit()
	private var retiring = false

	nonisolated init(host: RuntimeHostConfiguration, launcher: any RuntimeHelperLaunching) {
		self.host = host
		self.launcher = launcher
	}

	func acquire(_ id: UUID) async throws -> AppExtensionProcess {
		if retiring {
			let previous = exit
			try await previous.wait(until: .now.advanced(by: .seconds(5)))
			reset(previous)
		}
		leases[id] = exit
		if launch == nil {
			let launchedExit = exit
			launch = Task {
				do {
					process = try await launcher.launch(host: host) {
						launchedExit.confirm()
					}
				} catch {
					launchedExit.confirm()
				}
			}
		}
		await launch?.value
		guard let process, !exit.isConfirmed else {
			throw RuntimeHostError.unavailable
		}
		return process
	}

	func release(_ id: UUID, session: XPCSession?, interrupted: Bool) async {
		guard let owned = leases.removeValue(forKey: id), owned === exit,
		      !leases.values.contains(where: { $0 === exit }) else {
			return
		}
		retiring = true
		let previous = exit
		if interrupted, !previous.isConfirmed {
			// XPC can report the broken session before ExtensionFoundation reports the process exit.
			try? await previous.wait(until: .now.advanced(by: .milliseconds(250)))
		}
		if !previous.isConfirmed {
			// The last session owns process shutdown. New requests wait for confirmed exit.
			terminate(session: interrupted ? nil : session)
			try? await previous.wait(until: .now.advanced(by: .seconds(2)))
		}
		if previous.isConfirmed {
			reset(previous)
		}
	}

	func terminate(session: XPCSession?) {
		retiring = true
		if let session {
			do {
				try session.send(message: RuntimeHelperPackets.request(.shutdown))
				return
			} catch { /* Reconnect when the invocation's session has already closed. */ }
		}
		if let process, let control = try? process.makeXPCSession() {
			try? control.activate()
			try? control.send(message: RuntimeHelperPackets.request(.shutdown))
			// Retain the control session until the OS acknowledges process exit.
			let previous = exit
			Task {
				try? await previous.wait(until: .now.advanced(by: .seconds(2)))
				control.cancel(reason: "Helper retired")
			}
		}
	}

	private func reset(_ previous: RuntimeHelperExit) {
		guard exit === previous else {
			return
		}
		process?.invalidate()
		process = nil
		launch = nil
		retiring = false
		exit = RuntimeHelperExit()
	}
}

/// Continuations and session lifetime stay on the main actor; HTTP uses independent worker queues.
@MainActor
private final class RuntimeHelperInvocation {
	private let id = UUID()
	private let lifetime: RuntimeHelperLifetime
	private let network: (any RuntimeHTTPBroker)?
	private let timeout: Duration
	private let onStarted: @Sendable (Int32) -> Void
	private var session: XPCSession?
	private var continuation: CheckedContinuation<RuntimeReply, any Error>?
	private var deadline: Task<Void, Never>?
	private var pendingResult: Result<RuntimeReply, any Error>?
	private var completing = false

	init(
		lifetime: RuntimeHelperLifetime,
		network: (any RuntimeHTTPBroker)?,
		timeout: Duration,
		onStarted: @escaping @Sendable (Int32) -> Void
	) {
		self.lifetime = lifetime
		self.network = network
		self.timeout = timeout
		self.onStarted = onStarted
	}

	func run(_ request: RuntimeRequest) async throws -> RuntimeReply {
		try Task.checkCancellation()
		if pendingResult != nil {
			throw CancellationError()
		}
		return try await withCheckedThrowingContinuation { continuation in
			self.continuation = continuation
			startDeadline(after: .seconds(15))
			Task { await start(request) }
		}
	}

	private func startDeadline(after duration: Duration) {
		deadline?.cancel()
		deadline = Task {
			do { try await Task.sleep(for: duration) } catch { return }
			stop(.failure(RuntimeHostError.unavailable))
		}
	}

	private func start(_ request: RuntimeRequest) async {
		do {
			let process = try await lifetime.acquire(id)
			guard pendingResult == nil else {
				finish(.failure(CancellationError()))
				return
			}
			let session = try process.makeXPCSession()
			session.setCancellationHandler { [weak self] _ in
				Task { @MainActor in self?.finish(.failure(RuntimeHostError.unavailable), interrupted: true) }
			}
			configureIncomingMessages(on: session)
			try session.activate()
			self.session = session
			let packet = RuntimeHelperPackets.request(request, availableServices: network?.availableServices ?? [])
			session.send(message: packet) { result in
				let pid: Int32? = try? result.get()["pid"]
				let accepted = (try? result.get()["accepted", as: Bool.self]) == true
				Task { @MainActor in
					guard self.continuation != nil, self.pendingResult == nil else {
						return
					}
					guard accepted, let pid, pid > 0, pid != ProcessInfo.processInfo.processIdentifier else {
						self.finish(.failure(RuntimeHostError.unavailable))
						return
					}
					self.startDeadline(after: self.timeout)
					self.onStarted(pid)
				}
			}
		} catch { finish(.failure(RuntimeHostError.unavailable)) }
	}
	private func configureIncomingMessages(on session: XPCSession) {
		let outstanding = Mutex(0)
		let handle: @Sendable (XPCDictionary) -> XPCDictionary? = { [network, weak self, weak session] packet in
			switch RuntimeHelperPackets.kind(packet) {
			case .http:
				guard let input = RuntimeHelperPackets.submission(packet), let network, let session else {
					return RuntimeHelperPackets.httpResponse(.unavailable)
				}
				if case .event = input {
					network.submit(input) { _ in }
					return RuntimeHelperPackets.httpResponse(.unavailable)
				}
				if case .cancelOutstanding = input {
					network.submit(input) { _ in }
					return RuntimeHelperPackets.httpResponse(.unavailable)
				}
				guard let reply = RuntimeHTTPReply(for: packet) else {
					return RuntimeHelperPackets.httpResponse(.unavailable)
				}
				let admitted = outstanding.withLock { count in
					guard count < 8 else {
						return false
					}
					count += 1
					return true
				}
				guard admitted else {
					return RuntimeHelperPackets.httpResponse(.unavailable)
				}
				network.submit(input) { [weak self] response in
					outstanding.withLock { $0 -= 1 }
					do { try reply.send(response, through: session) }
					catch { Task { @MainActor in self?.finish(.failure(RuntimeHostError.unavailable)) } }
				}
				return nil

			case .completed:
				if let reply = RuntimeHelperPackets.reply(packet) {
					Task { @MainActor in self?.finish(.success(reply)) }
					return nil
				}

			default: break
			}
			Task { @MainActor in self?.finish(.failure(RuntimeHostError.unavailable)) }
			return nil
		}
		session.setIncomingMessageHandler(handle)
	}

	func cancel() {
		stop(.failure(CancellationError()))
	}

	private func stop(_ result: Result<RuntimeReply, any Error>) {
		guard pendingResult == nil, !completing else {
			return
		}
		pendingResult = result
		network?.cancel()
		deadline?.cancel()
		// Cancellation is scoped to this XPC session. Wait for its VM to drain before freeing a slot.
		guard let session else {
			return
		}
		do { try session.send(message: RuntimeHelperPackets.request(.cancel)) }
		catch { finish(result)
			return
		}
		deadline = Task {
			do { try await Task.sleep(for: .seconds(2)) } catch { return }
			// A native call ignoring cancellation is a process failure, not a reusable worker.
			lifetime.terminate(session: session)
			finish(result)
		}
	}

	private func finish(_ result: Result<RuntimeReply, any Error>, interrupted: Bool = false) {
		guard continuation != nil, !completing else {
			return
		}
		completing = true
		let outcome = pendingResult ?? result
		pendingResult = outcome
		network?.cancel()
		deadline?.cancel()
		deadline = nil
		Task {
			await lifetime.release(id, session: session, interrupted: interrupted)
			session?.cancel(reason: "Runtime invocation drained")
			session = nil
			guard let continuation else {
				return
			}
			self.continuation = nil
			switch outcome {
			case let .success(reply): continuation.resume(returning: reply)
			case let .failure(error):
				continuation
					.resume(throwing: error is CancellationError ? CancellationError() : RuntimeHostError.unavailable)
			}
		}
	}
}

// The SDK dictionary lacks Sendable. Only the worker that receives this newly created reply mutates it.
// swiftlint:disable:next no_unchecked_sendable
private struct RuntimeHTTPReply: @unchecked Sendable {
	private let message: XPCDictionary
	init?(for request: XPCDictionary) {
		guard let reply = request.withUnsafeUnderlyingDictionary(xpc_dictionary_create_reply) else {
			return nil
		}
		message = XPCDictionary(reply)
	}
	func send(_ data: RuntimeTransportReply, through session: XPCSession) throws {
		RuntimeHelperPackets.httpResponse(data).copy(into: message)
		try session.send(message: message)
	}
}
