# Media handoff, v1

The adapter resolves sources. A consumer chooses and decodes them. No player,
license engine, UI or Apple framework is required to resolve links.

## Decode

Validate successful streams against [response.schema.json](response.schema.json)
at `#/$defs/streams`. A preview contains new links only. The final result is
authoritative, including subtitles. If one callback is malformed, reject that
candidate independently. Distinguish an all-invalid batch from zero results.

| Field                      | Consumer rule                                                                                                                                                                                                                                              |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| url, type                  | Preserve signed URL bytes. DASH or .mpd selects DASH; M3U8 or .m3u8 selects HLS. Otherwise probe supported direct media; never assume a decoder exists. Reject unsupported delivery types such as TORRENT/MAGNET rather than treating them as progressive. |
| name, source, quality      | Display metadata, not media identity. Missing quality means unknown.                                                                                                                                                                                       |
| headers                    | Resource-scoped media headers, including Referer. Preserve signed values. Validate destinations on redirects and segment loads. Do not copy cookies or credentials to unrelated origins.                                                                   |
| extractorData              | Opaque context bound to the extractor and delivery; do not infer a URL.                                                                                                                                                                                    |
| audioTracks                | External audio resources with independent headers. Preserve each alternative. Only offer combinations the host can synchronize.                                                                                                                            |
| subtitles                  | lang is a display label; langTag is optional. Match resolvedSource against lowercased source; absent owner means shared on the complete result. Honor each track's headers.                                                                                |
| guestPlaylists, guestMedia | In-memory manifests and an optional token/count plan. Implement the [guest media exchange](../../../../Contracts/v1/README.md) before advertising support. Do not navigate to guest-local routes.                                                          |

Do not deduplicate on URL alone. Distinguish format, headers, extractor,
external audio and protection identity. Keep the original callback order for
equivalent options. Resolve expired links again rather than caching credentials.

## Protection is metadata, not permission

The protection fields are **flat on each link**, not under a nested drm object.
Treat any non-null protection field as a protected candidate. Normalize a
UUID string or urn:uuid: prefix for comparison. Common identifiers:

| System    | UUID                                 | Named aliases                                 |
| --------- | ------------------------------------ | --------------------------------------------- |
| ClearKey  | e2719d58-a985-b3c9-781a-b030af78d30e | org.w3.clearkey                               |
| Widevine  | edef8ba9-79d6-4ace-a3c8-27dcd51d21ed | com.widevine.alpha, com.widevine              |
| PlayReady | 9a04f079-9840-4286-ab92-e65be0885f95 | com.microsoft.playready                       |
| FairPlay  | 94ce86fb-07ff-4f43-adb8-93d2fa968ca2 | com.apple.streamingkeydelivery, com.apple.fps |

Keep uuid, kid, key, kty, licenseUrl and keyRequestParameters ephemeral.
Never merge license parameters into media headers or log raw descriptors.
Initialization data comes from the supported media presentation; it is not
guaranteed in a link. An alternative presentation is a consumer observation
bound to the exact manifest and license URL, never an inferred substitute.
Unsupported or incomplete protection is **not** clear media.

## Consumer interfaces (semantic, not new VM callbacks)

- **MediaTransport** opens one attempt from a descriptor; resolves manifests,
  segments, captions and external audio, then cancels and releases resources.
- **DRMProvider** checks system + format + device support, prepares a licensed
  session, renews if required, and releases on replacement, error or stop.
- **PlaybackEngine** accepts a prepared source, loads, plays, pauses, seeks,
  selects tracks and reports position, advancement, end and failure.
- **GuestMediaHost** scopes token, ordinal, cancellation and pending segment
  deliveries to one playback attempt. Never expose a general network proxy.

A player profile may declare formats, systems, externalAudio, subtitles and
guestMedia separately from VM services. Intersect these with actual per-link
support. A missing player means resolution-only, not an extension failure.

The [playback profile schema](playback.schema.json) is published under
`adapters[].playback` in contract discovery. Its `$defs.decision` describes
the result of a consumer compatibility check. Use exact format identifiers,
codec names, subtitle formats and protection system IDs. An unknown codec or
missing manifest requires inspection, not an optimistic supported decision.
The generated Swift profile and decision enum represent these wire fields;
decoding alone is not schema validation.
