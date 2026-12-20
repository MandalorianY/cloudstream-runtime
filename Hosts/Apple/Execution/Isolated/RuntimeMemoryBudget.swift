import Darwin

/// Projected allocations leave room for callback decoding and VM unwinding.
enum RuntimeHelperMemoryBudget {
	static let maximumFootprint: UInt64 = 30_000_000
	static let reliefThreshold = maximumFootprint - 5_000_000
	private static let largeAllocation = 16 * 1024
	private static let unwindHeadroom: UInt64 = 1_500_000
	private static let pageSize = UInt64(max(4096, sysconf(_SC_PAGESIZE)))

	static func exceedsExactAllocation(footprint: UInt64, reserving bytes: Int) -> Bool {
		// Small allocator samples bound ordinary growth between hard-limit checks.
		let headroom = bytes < largeAllocation ? 500_000 : unwindHeadroom
		let ceiling = maximumFootprint - headroom
		return footprint >= ceiling || chargedBytes(for: bytes) >= ceiling - footprint
	}

	static func exceedsAllocation(footprint: UInt64, reserving bytes: Int) -> Bool {
		guard footprint < maximumFootprint else {
			return true
		}
		let available = maximumFootprint - footprint
		let requested = chargedBytes(for: bytes)
		guard requested < available else {
			return true
		}
		// Keep room for decoding copies and unwind. A small archive entry needs less
		// transient memory than a multi-megabyte response.
		guard bytes >= largeAllocation else {
			return false
		}
		let headroom = unwindHeadroom + 2 * min(requested, 1_750_000)
		return headroom >= available - requested
	}

	private static func chargedBytes(for bytes: Int) -> UInt64 {
		let amount = UInt64(clamping: bytes)
		guard bytes >= largeAllocation else {
			return amount
		}
		// Include page rounding and room for the allocator's allocation boundary.
		return ((amount + pageSize - 1) / pageSize + 1) * pageSize
	}
}
