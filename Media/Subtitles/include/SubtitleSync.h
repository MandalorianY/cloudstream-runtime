#ifndef SUBTITLE_SYNC_H
#define SUBTITLE_SYNC_H
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif
// All times in seconds. All spans are borrowed only during the call.
// Text offsets count UTF-8 bytes. No result retains a caller pointer.
typedef struct {
    double start, end;
    size_t offset, length;
} SSCue;
typedef struct {
    const SSCue *cues;
    size_t count;
    const uint8_t *text;
    size_t bytes;
} SSTrack;
typedef struct {
    double from, resume, delay;
} SSEdit;
typedef struct {
    double rate, delay;
    size_t count;
    SSEdit edits[15];
} SSAlignment;
typedef struct {
    uint64_t timeline, wording;
    double end;
    uint8_t spans;
    SSAlignment fit, provisional;
} SSEvidence;
enum { SS_TEXT = 0, SS_AUTOMATIC = 1, SS_TIMING = 2, SS_SPEECH = 3, SS_PAUSES = 4 };
// Callbacks run synchronously on the caller thread. Return false on invalid
// input or cancellation. A zero rate indicates no supported fit.
bool ss_analyze(SSTrack source, SSTrack reference, double duration, int32_t mode,
                bool (*cancelled)(void), SSEvidence *out);
bool ss_consensus(const SSEvidence *items, size_t count, double duration, bool embedded,
                  SSAlignment *out);
// Pull one batch at a time. ss_process is independent per input. Keep only
// references marked retain for SS_BRIDGES. transcript is required for that
// request only. Omit failed inputs, not successful zero-fit results.
// ss_next returns SS_DONE with a fit (zero rate = no match), or -1 on error.
enum {
    SS_DONE = 0,
    SS_FILE = 1,
    SS_EMBEDDED = 2,
    SS_PROVIDERS = 3,
    SS_SPEECH_INPUT = 4,
    SS_BRIDGES = 5,
    SS_PAUSE_INPUT = 6
};
int32_t ss_start(bool explicit_file);
bool ss_process(int32_t request, SSTrack source, SSTrack input, const SSTrack *transcript,
                double duration, bool (*cancelled)(void), SSEvidence *out, bool *retain);
int32_t ss_next(int32_t request, const SSEvidence *items, size_t count, double duration,
                SSAlignment *out);
// Rewrites only start and end. A zero-length interval is a dropped cue.
bool ss_correct(const SSAlignment *fit, SSCue *cues, size_t count);
double ss_video_time(const SSAlignment *fit, double time);
bool ss_agrees(const SSAlignment *a, const SSAlignment *b, double duration);
bool ss_add_edit(SSAlignment *fit, SSEdit edit);
// The UTF-8 bytes passed to emit are valid only until emit returns.
bool ss_parse(const uint8_t *input, size_t count, void *context,
              void (*emit)(void *, double, double, const uint8_t *, size_t));
#ifdef __cplusplus
}
#endif
#endif
