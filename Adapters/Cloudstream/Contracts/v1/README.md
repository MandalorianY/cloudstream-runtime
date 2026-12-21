# Cloudstream adapter · v1

Select `cloudstream` through the host interface. The input is the unmodified
CS3 archive and a [JSON request](request.schema.json). The schema describes
new consumers; the decoder still accepts legacy requests without a version.
The [reply schema](response.schema.json) describes the envelope and named results. Validate `value` against
`#/$defs/<operation>` using the submitted operation, not a guessed shape.
Use `#/$defs/event` for preview messages and `#/$defs/archive` for inspection.
See [media and protection](MEDIA.md) before implementing playback. Unknown
provider-specific fields are allowed. Ignore unfamiliar fields; never interpret an error
as an empty successful result.

Use the manifest's plugin class in DEX form: `app.example.Plugin` becomes
`Lapp/example/Plugin;`. Pass the verified SHA-256 as `expectedFingerprint`
when available. Use `useBundledSDK: true` **with no supplied libraries** or
provide ordered library buffers and omit that flag. Never combine both.
The [fixture request](example.json) works with `Tests/Fixtures/custom-settings.cs3`,
an original test package installed by `make fixtures-build`.

| Operation       | Inputs beyond plugin class and version                                             | Returned value                                           |
| --------------- | ---------------------------------------------------------------------------------- | -------------------------------------------------------- |
| `discover`      | Package metadata when available                                                    | Provider discovery information                           |
| `describe`      | None                                                                               | Provider descriptors and capabilities                    |
| `sources`       | Provider index                                                                     | Source settings                                          |
| `home`          | Provider index, page                                                               | Home shelves                                             |
| `search`        | Provider index, page, query text                                                   | Results and pagination                                   |
| `details`       | Provider index, content URL in query                                               | Title metadata and available episodes                    |
| `seasonDetails` | As details, plus page: −2 metadata, −1 unspecified season, otherwise season number | Scoped details                                           |
| `streams`       | Provider index, opaque playback data in query                                      | Links and subtitles; firstLink requests early resolution |
| `preferences`   | Saved preferences, optional serialized interaction in query                        | Settings interface and action result                     |

Provider indices are zero-based, defaulting to zero when omitted. On a
provider operation, a host can also send the opaque `providerIdentity` returned
by discovery. The adapter checks it at that index after registering providers
in the fresh VM and before applying source overrides or invoking the provider.
A missing or changed registration fails with a non-retryable `providerFailure`
and the reason `failure: "providerRegistrationChanged"`. Discover again before
selecting a registration; retrying the stale index/identity cannot fix it.
The adapter never silently selects another registration. Package-wide discovery,
description and preferences do not accept this field. The adapter checks the
types of invocation controls before loading the guest; invalid fields return
`invalidRequest`. Unknown fields remain allowed. Android provider payloads
are not interpreted as invocation controls:
pass playback data as a string without trimming, URL validation or re-encoding
its contents. Do not send `initialStreams` as an operation. Set `firstLink` on
`streams` instead. Without `firstLink`, the runtime collects all links and
subtitles the guest emits, rather than returning after the first viable source.
Partial updates requested with `reportHome`, `reportDetails` or `reportLinks`
never replace the final reply.

Source rows can report a null or empty `primaryURL`. An edit sets
`isEnabled` without changing the address when `primaryURL` is missing, null,
or empty. Omit `backupURLs` to leave backups alone; an empty array clears them
when the source supports backup URLs. The `sources` operation confirms the
requested changes against the guest's observed values.

Use `cs_runtime_archive` to read the manifest, descriptor and fingerprint
without executing code. If supplying `discoveryManifest` on `discover`, include
`expectedFingerprint`. The adapter verifies the manifest and plugin descriptor
against that snapshot before guest initialization.

Search returns `{items, hasNext}`; a plain SDK list is a single page. Optional
provider catalog metadata is matched by the unchanged card locator for both
SDK result shapes. Home previews use the same shelf IDs and card normalization
as the final response; optional metadata can arrive with the final response.
The zero-based preview position is global to the request (0 through 255),
not a position within the runtime's scheduling batch.
A search card can have `videoFormat: "short"` when the catalog explicitly
identified a short-form video. An absent value makes no claim about duration
or format. This annotation leaves the extension's original URL and type intact.
For Home, Search and recommendations, a blank card `name` can be recovered
from a nonblank string `title` in a structured JSON locator (up to 64 KiB).
A provider-supplied name takes precedence. Duplicate title keys and non-JSON
syntax are not used as a fallback. The opaque `url` is not changed.
Root-relative `posterUrl` and `backgroundPosterUrl` use the HTTPS title origin.
Episodes use the enclosing title, not playback data. Details can fall back to
the requested web locator if the title has none. Network-path references,
backslashes in relative paths, control characters and unsafe origins do not
resolve. Hosts must independently enforce public destination and header policy.
Cards and details use `normalizedRating` (0–10 when present). Episodes form
one array, deduplicated by data, season, episode and variant. Read
`airDateSeconds` for the optional Unix time; the raw SDK `date` stays in
milliseconds. Links carry
normalized type and headers (including `Referer` when supplied); subtitles
can carry `resolvedSource`. Link previews carry only newly resolved links, not a subtitle snapshot.
Wait for the final reply before assigning subtitles: a later source may have
a longer matching prefix. SDK flags `isDash`, `isM3u8` and `referer` are input
only; consumers read `type` and `headers`. Installation time, file name and
player presentation choices belong to the consumer.

For guest playback, request `guestMedia: "plan"` first. Send the resulting
token and segment count as `guestPlan: {token, count}` with `guestMedia: "serve"`.
The regenerated timeline must match both before serving segments.

A preferences result includes `restartRequired`. When true, persist the successful
preference changes and reopen with no interaction history. Never replay a browser
action. For other interactions keep the first snapshot and send the count of
already applied actions as `previousActionCount`.

An omitted reply `preferences` field means no change. Keep returned preferences
separate from `value` and send the scoped snapshot on the next call. A preference
entry pairs its `kind` with the corresponding value field, such as
`{"kind":"boolean","boolean":false}`. String sets use `{"kind":"stringSet","strings":["","a\nb"]}`
with unique strings and at most 65,536 combined UTF-8 bytes. Empty strings
and newlines are data, not separators. A scalar string is never inferred
to be a set. Preference file and key names remain
extension-owned. See [the host contract](../../../../Contracts/v1/README.md)
for cancellation, storage, network and callback ownership.
