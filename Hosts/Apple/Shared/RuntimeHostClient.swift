import Foundation

protocol RuntimeHostClient: Actor {
	nonisolated var packageCache: RuntimePackageCache? { get }
	var admission: RuntimeRequestAdmission { get }
	func invoke(
		makeRequest: @Sendable () async throws -> RuntimeHelperRequest,
		network: (any RuntimeHTTPBroker)?
	) async throws -> RuntimeHelperReply
}

extension RuntimeHostClient {
	nonisolated var packageCache: RuntimePackageCache? {
		nil
	}

	func perform(
		kind: RuntimeHelperRequest.Kind,
		packagePath: String,
		fingerprint: String? = nil,
		storageIdentity: String? = nil,
		libraryPaths: [String] = [],
		request: Data = Data(),
		executionTimeoutMillis: Int? = nil,
		priority: RuntimeRequestPriority = .background,
		network: (any RuntimeHTTPBroker)? = nil
	) async throws -> RuntimeHelperReply {
		guard request.count <= RuntimeHelperLimits.request,
		      libraryPaths.count <= RuntimeHelperLimits.libraryCount else {
			throw RuntimeHostError.tooLarge
		}
		return try await perform(makeRequest: {
			try await RuntimePackageSnapshot.request(
				kind: kind,
				packagePath: packagePath,
				cache: self.packageCache,
				fingerprint: fingerprint,
				storageIdentity: storageIdentity,
				libraryPaths: libraryPaths,
				request: request,
				executionTimeoutMillis: executionTimeoutMillis
			)
		}, priority: priority, network: network)
	}

	func perform(
		_ request: RuntimeHelperRequest,
		priority: RuntimeRequestPriority = .background,
		network: (any RuntimeHTTPBroker)? = nil
	) async throws -> RuntimeHelperReply {
		try await perform(
			makeRequest: { request },
			priority: priority,
			network: network
		)
	}

	private func perform(
		makeRequest: @Sendable () async throws -> RuntimeHelperRequest,
		priority: RuntimeRequestPriority,
		network: (any RuntimeHTTPBroker)?
	) async throws -> RuntimeHelperReply {
		try await admission.withPermit(priority: priority) {
			// The host chooses when to load the snapshot while holding the permit.
			try await self.invoke(makeRequest: {
				let request = try await makeRequest()
				guard request.version == 1 else {
					throw RuntimeHostError.unavailable
				}
				guard request.isBounded else {
					throw RuntimeHostError.tooLarge
				}
				return request
			}, network: network)
		}
	}
}
