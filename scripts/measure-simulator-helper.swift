// Run from macOS with swift measure-simulator-helper.swift SIMULATOR-UDID MiB command [arguments ...].
// The kernel lifetime peak retains spikes between samples, as long as the process is still alive.
import Darwin
import Foundation

private struct Usage {
	var peak: UInt64 = 0
	mutating func sample(pid: Int32) {
		var usage = rusage_info_v4()
		let status = withUnsafeMutablePointer(to: &usage) { pointer in
			pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
				proc_pid_rusage(pid, RUSAGE_INFO_V4, $0)
			}
		}
		if status == 0 {
			peak = max(peak, usage.ri_lifetime_max_phys_footprint)
		}
	}
}

private func helperProcesses(on device: String) -> [Int32] {
	let count = proc_listallpids(nil, 0)
	guard count > 0 else {
		return []
	}
	var pids = [Int32](repeating: 0, count: Int(count) + 128)
	let size = Int32(pids.count * MemoryLayout<Int32>.size)
	let filled = proc_listallpids(&pids, size)
	guard filled > 0 else {
		return []
	}
	var name = [CChar](repeating: 0, count: 64)
	var path = [CChar](repeating: 0, count: Int(MAXPATHLEN) * 4)
	let pathSize = UInt32(path.count)
	return pids.prefix(Int(filled)).filter { pid in
		guard proc_name(pid, &name, 64) > 0, String(cString: name) == "RuntimeHelper",
		      proc_pidpath(pid, &path, pathSize) > 0 else {
			return false
		}
		return String(cString: path).contains("/CoreSimulator/Devices/\(device)/")
	}
}

private func run() throws -> Int32 {
	let arguments = Array(CommandLine.arguments.dropFirst())
	guard arguments.count >= 3, let device = UUID(uuidString: arguments[0]), let mib = UInt64(arguments[1]),
	      mib > 0, mib <= 4096 else {
		FileHandle.standardError
			.write(Data("Usage: swift measure-simulator-helper.swift SIMULATOR-UDID MiB command [arguments ...]\n"
					.utf8))
		return 2
	}
	let child = Process()
	child.executableURL = URL(fileURLWithPath: "/usr/bin/env")
	child.arguments = Array(arguments.dropFirst(2))
	try child.run()
	var usages: [Int32: Usage] = [:]
	repeat {
		for pid in helperProcesses(on: device.uuidString) {
			usages[pid, default: Usage()].sample(pid: pid)
		}
		Thread.sleep(forTimeInterval: 0.015)
	} while child.isRunning
	child.waitUntilExit()
	for (pid, usage) in usages.sorted(by: { $0.key < $1.key }) {
		FileHandle.standardError.write(Data("RuntimeHelper pid=\(pid) peakBytes=\(usage.peak)\n".utf8))
	}
	guard let peak = usages.values.map(\.peak).max(), peak > 0 else {
		FileHandle.standardError.write(Data("Missing simulator helper memory sample\n".utf8))
		return 1
	}
	let budget = mib * 1024 * 1024
	if peak > budget {
		FileHandle.standardError.write(Data("Peak footprint exceeded budget: \(peak) bytes > \(budget) bytes\n".utf8))
		return 1
	}
	return child.terminationStatus
}

try exit(run())
