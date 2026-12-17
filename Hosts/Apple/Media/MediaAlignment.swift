import SubtitleSync

nonisolated protocol TimedCaption {
	var start: Double { get }
	var end: Double { get }
	var text: String { get }
	init(start: Double, end: Double, text: String)
}

nonisolated protocol CaptionTrack {
	associatedtype Cue: TimedCaption
	var cues: [Cue] { get }
	init(cues: [Cue])
}

/// All pointers are borrowed synchronously, including the parse callback.
nonisolated struct MediaAlignment {
	struct Edit {
		let from: Double
		let resume: Double
		let delay: Double
	}
	private let value: SSAlignment
	var rate: Double {
		value.rate
	}
	var delay: Double {
		value.delay
	}

	private init?(_ raw: SSAlignment) {
		guard raw.rate > 0 else {
			return nil
		}
		value = raw
	}

	init(rate: Double, delay: Double, edits: [Edit] = []) {
		var raw = SSAlignment()
		raw.rate = rate
		raw.delay = delay
		for edit in edits {
			let boundary = SSEdit(from: edit.from, resume: edit.resume, delay: edit.delay)
			let added = ss_add_edit(&raw, boundary)
			precondition(added)
		}
		value = raw
	}

	private struct ParsedCue {
		let start: Double
		let end: Double
		let text: String
	}

	static func parse<Document: CaptionTrack & Sendable>(
		_ bytes: UnsafeRawBufferPointer,
		as _: Document.Type
	) -> Document? {
		var parsed: [ParsedCue] = []
		let success = withUnsafeMutablePointer(to: &parsed) { output in
			ss_parse(
				bytes.bindMemory(to: UInt8.self).baseAddress,
				bytes.count,
				output
			) { context, start, end, text, count in
				guard let context, let text else {
					return
				}
				guard let string = String(validating: UnsafeBufferPointer(start: text, count: count), as: UTF8.self)
				else {
					return
				}
				context.assumingMemoryBound(to: [ParsedCue].self).pointee.append(
					ParsedCue(start: start, end: end, text: string)
				)
			}
		}
		guard success else {
			return nil
		}
		return Document(cues: parsed.map { Document.Cue(start: $0.start, end: $0.end, text: $0.text) })
	}

	func videoTime(for time: Double) -> Double {
		withUnsafePointer(to: value) { ss_video_time($0, time) }
	}

	func agrees(with other: Self, duration: Double) -> Bool {
		withUnsafePointer(to: value) { left in
			withUnsafePointer(to: other.value) { ss_agrees(left, $0, duration) }
		}
	}

	@concurrent
	func apply<Document: CaptionTrack & Sendable>(to document: Document) async -> Document {
		var rows = document.cues.map { SSCue(start: $0.start, end: $0.end, offset: 0, length: 0) }
		let count = rows.count
		guard !Task.isCancelled, withUnsafePointer(to: value, { ss_correct($0, &rows, count) }) else {
			return document
		}
		return Document(cues: zip(rows, document.cues).compactMap { row, original in
			guard row.end > row.start else {
				return nil
			}
			return Document.Cue(start: row.start, end: row.end, text: original.text)
		})
	}

	private static func borrow(
		_ document: some CaptionTrack,
		text: Bool,
		body: (SSTrack) -> Bool
	) -> Bool {
		guard document.cues.count <= 100_000 else {
			return false
		}
		var bytes: [UInt8] = []
		var rows: [SSCue] = []
		rows.reserveCapacity(document.cues.count)
		for cue in document.cues {
			let offset = bytes.count
			guard !Task.isCancelled, !text || cue.text.utf8.count <= 8 * 1024 * 1024 - offset else {
				return false
			}
			if text {
				bytes.append(contentsOf: cue.text.utf8)
			}
			rows.append(SSCue(start: cue.start, end: cue.end, offset: offset, length: bytes.count - offset))
		}
		return rows.withUnsafeBufferPointer { cues in
			bytes.withUnsafeBufferPointer { buffer in
				body(SSTrack(cues: cues.baseAddress, count: cues.count, text: buffer.baseAddress, bytes: buffer.count))
			}
		}
	}

	private static func analyze<Document: CaptionTrack & Sendable>(
		_ document: Document,
		_ reference: Document,
		_ duration: Double,
		_ mode: Int
	) -> SSEvidence {
		let text = mode != SS_TIMING && mode != SS_PAUSES
		var result = SSEvidence()
		let success = borrow(document, text: text) { source in
			borrow(reference, text: text) { target in
				ss_analyze(source, target, duration, Int32(mode), { Task.isCancelled }, &result)
			}
		}
		return success ? result : SSEvidence()
	}

	struct Evidence {
		fileprivate let raw: SSEvidence
		var fit: MediaAlignment? {
			MediaAlignment(raw.fit)
		}
		var provisional: MediaAlignment? {
			MediaAlignment(raw.provisional)
		}

		@concurrent
		static func evaluate<Document: CaptionTrack & Sendable>(
			_ document: Document,
			reference: Document,
			duration: Double
		) async -> Self {
			Self(raw: MediaAlignment.analyze(document, reference, duration, SS_AUTOMATIC))
		}
	}

	static func consensus(_ evidence: [Evidence], duration: Double, embedded: Bool) -> Self? {
		guard !Task.isCancelled, !evidence.isEmpty, evidence.count <= 512 else {
			return nil
		}
		var result = SSAlignment()
		let items = evidence.map(\.raw)
		guard ss_consensus(items, items.count, duration, embedded, &result) else {
			return nil
		}
		return Self(result)
	}

	@concurrent
	static func estimate<Document: CaptionTrack & Sendable>(
		_ document: Document,
		reference: Document,
		duration: Double,
		allowTiming: Bool = false
	) async -> Self? {
		Self(analyze(document, reference, duration, allowTiming ? SS_AUTOMATIC : SS_TEXT).fit)
	}

	@concurrent
	static func estimateSpeech<Document: CaptionTrack & Sendable>(
		_ document: Document,
		reference: Document,
		duration: Double
	) async -> Self? {
		Self(analyze(document, reference, duration, SS_SPEECH).fit)
	}

	@concurrent
	static func estimateTiming<Document: CaptionTrack & Sendable>(
		_ document: Document,
		reference: Document,
		duration: Double
	) async -> Self? {
		Self(analyze(document, reference, duration, SS_TIMING).fit)
	}

	@concurrent
	static func estimatePauses<Document: CaptionTrack & Sendable>(
		_ document: Document,
		speech: Document,
		duration: Double
	) async -> Self? {
		Self(analyze(document, speech, duration, SS_PAUSES).fit)
	}
}

extension MediaAlignment {
	enum Batch<Document: Sendable> {
		case file, embedded, providers
		case bridges([Document])
	}

	struct Item<Document: Sendable> {
		fileprivate let evidence: SSEvidence
		fileprivate let retained: Document?
	}

	struct Job<Document: CaptionTrack & Sendable> {
		fileprivate let request: Int32
		fileprivate let source: Document
		fileprivate let duration: Double
		fileprivate let transcript: Document?

		@concurrent
		func process(_ input: Document?) async -> Item<Document>? {
			guard let input, !Task.isCancelled else {
				return nil
			}
			var result = SSEvidence()
			var retain = false
			let text = request != SS_PAUSE_INPUT
			let success = MediaAlignment.borrow(source, text: text) { source in
				MediaAlignment.borrow(input, text: text) { track in
					func submit(_ speech: UnsafePointer<SSTrack>?) -> Bool {
						ss_process(request, source, track, speech, duration, { Task.isCancelled }, &result, &retain)
					}
					guard let transcript, request == SS_BRIDGES else {
						return submit(nil)
					}
					return MediaAlignment.borrow(transcript, text: true) { words in
						withUnsafePointer(to: words, submit)
					}
				}
			}
			return success ? Item(evidence: result, retained: retain ? input : nil) : nil
		}
	}

	/// Drive Rust's requests without holding borrowed buffers across suspension.
	@concurrent
	static func synchronize<Document: CaptionTrack & Hashable & Sendable>(
		_ source: Document,
		duration: Double,
		explicitFile: Bool,
		load: @Sendable (Batch<Document>, Job<Document>) async -> [Item<Document>],
		dialogue: @MainActor () async throws -> Document?
	) async -> Self? {
		guard duration.isFinite, duration > 0 else {
			return nil
		}
		var request = ss_start(explicitFile)
		var transcript: Document?
		var retained = Set<Document>()
		while !Task.isCancelled {
			let job = Job(request: request, source: source, duration: duration, transcript: transcript)
			let items: [Item<Document>]
			switch Int(request) {
			case SS_FILE: items = await load(.file, job)

			case SS_EMBEDDED: items = await load(.embedded, job)

			case SS_PROVIDERS: items = await load(.providers, job)

			case SS_BRIDGES: items = await load(.bridges(Array(retained)), job)

			case SS_SPEECH_INPUT:
				transcript = try? await dialogue()
				items = await [job.process(transcript)].compactMap(\.self)

			case SS_PAUSE_INPUT:
				items = await [job.process(transcript)].compactMap(\.self)

			default: return nil
			}
			guard !Task.isCancelled else {
				return nil
			}
			let evidence = items.map(\.evidence)
			var result = SSAlignment()
			request = ss_next(request, evidence, evidence.count, duration, &result)
			if request == SS_DONE {
				return Self(result)
			}
			retained.formUnion(items.compactMap(\.retained))
		}
		return nil
	}
}
