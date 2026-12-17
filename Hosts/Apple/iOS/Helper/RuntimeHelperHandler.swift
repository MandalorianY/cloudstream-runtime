import Foundation
import Darwin
import XPC
import Synchronization

/// Acknowledge work immediately; VM execution never retains an outstanding XPC reply.
/// The control queue cancels this session's VM without interrupting sibling sessions.
final class RuntimeHelperHandler: XPCPeerHandler {
	let session: XPCSession
	private let started = Mutex(false)
	private let cancellation = RuntimeExecutionCancellation()
	private let slots: RuntimeHelperSlots
	private let makeExecution: @Sendable (XPCSession) -> any RuntimeHelperExecuting
	init(
		session: XPCSession,
		slots: RuntimeHelperSlots,
		makeExecution: @escaping @Sendable (XPCSession) -> any RuntimeHelperExecuting
	) {
		self.makeExecution = makeExecution
		self.session = session
		self.slots = slots
	}
	func handleCancellation(error: XPCRichError) {
		cancellation.cancel()
	}
	func handleIncomingRequest(_ packet: XPCDictionary) -> XPCDictionary? {
		let pid = ProcessInfo.processInfo.processIdentifier
		guard let request = RuntimeHelperPackets.request(packet) else {
			return RuntimeHelperPackets.accepted(false, processID: pid)
		}
		if request.kind == RuntimeHelperRequest.shutdown.kind {
			_exit(0)
		}
		if request.kind == RuntimeHelperRequest.cancel.kind {
			cancellation.cancel()
			return nil
		}
		let admitted = started.withLock { started in
			guard !started, slots.acquire() else {
				return false
			}
			started = true
			return true
		}
		guard admitted else {
			return RuntimeHelperPackets.accepted(false, processID: pid)
		}
		Task.detached(priority: .userInitiated) { [session, makeExecution, cancellation, slots] in
			defer { slots.release() }
			let watchdog = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .userInteractive))
			// Let the host's deadline and cancellation drain run before emergency process termination.
			watchdog.schedule(deadline: .now() + .milliseconds((request.executionTimeoutMillis ?? 60000) + 10000))
			watchdog.setEventHandler { _exit(70) }
			watchdog.resume()
			defer { watchdog.cancel() }
			var reply: RuntimeHelperReply
			do {
				let result = try await makeExecution(session).perform(
					request,
					isCancelled: { cancellation.isCancelled }
				)
				guard result.data.count <= RuntimeHelperLimits.response else {
					throw RuntimeHelperReply.Failure.tooLarge
				}
				reply = RuntimeHelperReply(
					data: result.data,
					failure: nil,
					processID: ProcessInfo.processInfo.processIdentifier,
					stateChanged: result.stateChanged
				)
			} catch {
				let failure = error as? RuntimeHelperReply.Failure ?? .unavailable
				reply = RuntimeHelperReply(
					data: Data(),
					failure: failure,
					processID: ProcessInfo.processInfo.processIdentifier
				)
			}
			reply.peakPhysicalFootprint = RuntimeProcessFootprint.sample()?.peak
			do { try session.send(message: RuntimeHelperPackets.completed(reply)) }
			catch { cancellation.cancel() }
		}
		return RuntimeHelperPackets.accepted(true, processID: pid)
	}
}

/// Bound the process too, including requests from separately constructed host clients.
final class RuntimeHelperSlots: Sendable {
	private let active = Mutex(0)
	func acquire() -> Bool {
		active.withLock { count in
			guard count < 2 else {
				return false
			}
			count += 1
			return true
		}
	}
	func release() {
		active.withLock { $0 -= 1 }
	}
}

/// The kernel ledger tracks peaks even when an allocation lives between samples.
struct RuntimeProcessFootprint {
	let current: UInt64
	let peak: UInt64

	static func sample() -> RuntimeProcessFootprint? {
		var info = task_vm_info_data_t()
		let capacity = MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size
		var count = mach_msg_type_number_t(capacity)
		let result = withUnsafeMutablePointer(to: &info) { buffer in
			buffer.withMemoryRebound(to: integer_t.self, capacity: capacity) { pointer in
				task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), pointer, &count)
			}
		}
		guard result == KERN_SUCCESS else {
			return nil
		}
		return RuntimeProcessFootprint(
			current: UInt64(info.phys_footprint),
			peak: max(UInt64(info.phys_footprint), UInt64(clamping: info.ledger_phys_footprint_peak))
		)
	}
}
