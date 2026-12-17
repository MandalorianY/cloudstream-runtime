#!/usr/bin/env python3
"""Check a short decoded A/V sample from one owned local media file, without network."""

import argparse
import json
import os
import re
import selectors
import shutil
import stat
import subprocess
import time
from pathlib import Path
from typing import BinaryIO

SIZE_LIMIT = 512 * 1024 * 1024
LOG_LIMIT = 1024 * 1024
WALL_SECONDS = 12
CODEC = re.compile(rb"#codec_id (\d+): (rawvideo|pcm_s16le)")
CLOCK = re.compile(rb"#tb (\d+): ([1-9]\d*)/([1-9]\d*)")
FRAME = re.compile(
    rb"(\d+),\s*-?\d+,\s*(-?\d+),\s*\d+,\s*([1-9]\d*),\s*0x[0-9a-f]{8}(?:,.*)?"
)


class MediaCheckError(Exception):
    pass


def demuxer(source: BinaryIO) -> str:
    info = os.fstat(source.fileno())
    if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= SIZE_LIMIT:
        raise MediaCheckError("expected one nonempty regular file of at most 512 MiB")
    head = source.read(12)
    source.seek(0)
    if head[4:8] == b"ftyp":
        return "mov"
    if head.startswith(b"\x1a\x45\xdf\xa3"):
        return "matroska"
    if head[:4] in (b"RIFF", b"RF64") and head[8:12] == b"WAVE":
        return "wav"
    raise MediaCheckError(
        "expected a self-contained MP4/MOV, Matroska/WebM or WAV file"
    )


def decode(
    source: BinaryIO, ffmpeg: str, container: str, seconds: int
) -> tuple[int, bytes, bytes]:
    command = [
        ffmpeg,
        "-hide_banner",
        "-nostdin",
        "-xerror",
        "-v",
        "error",
        "-max_alloc",
        str(64 * 1024 * 1024),
        "-max_pixels",
        str(4096 * 2160),
        "-max_streams",
        "16",
        "-threads",
        "1",
        "-protocol_whitelist",
        "fd",
        "-format_whitelist",
        container,
        "-f",
        container,
    ]
    if container == "mov":
        command += ["-enable_drefs", "0", "-use_absolute_path", "0"]
    # A seekable descriptor reads MP4s with tail metadata without allowing
    # another file. framecrc records decoded raw video/PCM packets, not tags.
    command += [
        "-i",
        "fd:",
        "-map",
        "0:V:0?",
        "-map",
        "0:a:0?",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "-1",
        "-threads:v",
        "1",
        "-c:v",
        "rawvideo",
        "-c:a",
        "pcm_s16le",
        "-t",
        str(seconds),
        "-f",
        "framecrc",
        "pipe:1",
    ]
    env = {k: v for k, v in os.environ.items() if k != "FFREPORT"}
    env.update(AV_LOG_FORCE_NOCOLOR="1", LC_ALL="C")
    deadline = time.monotonic() + WALL_SECONDS
    records, errors = bytearray(), bytearray()
    with (
        subprocess.Popen(
            command,
            stdin=source,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
        ) as process,
        selectors.DefaultSelector() as selector,
    ):
        assert process.stdout is not None and process.stderr is not None
        selector.register(process.stdout, selectors.EVENT_READ, records)
        selector.register(process.stderr, selectors.EVENT_READ, errors)
        try:
            while selector.get_map():
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not (ready := selector.select(remaining)):
                    raise MediaCheckError("FFmpeg decode timed out")
                for key, _ in ready:
                    available = LOG_LIMIT - len(records) - len(errors)
                    chunk = os.read(key.fd, min(65536, available + 1))
                    if not chunk:
                        selector.unregister(key.fileobj)
                    elif len(chunk) > available:
                        raise MediaCheckError("FFmpeg output limit reached")
                    else:
                        key.data.extend(chunk)
            return (
                process.wait(timeout=max(0, deadline - time.monotonic())),
                bytes(records),
                bytes(errors),
            )
        except subprocess.TimeoutExpired as error:
            raise MediaCheckError("FFmpeg decode timed out") from error
        finally:
            if process.poll() is None:
                process.kill()


def evidence(records: bytes, *, audio: bool) -> dict[str, int | float | bool | None]:
    lines = records.splitlines()
    codec = b"pcm_s16le" if audio else b"rawvideo"
    stream = next(
        (
            match[1]
            for line in lines
            if (match := CODEC.fullmatch(line)) and match[2] == codec
        ),
        None,
    )
    timebase = next(
        (
            int(match[2]) / int(match[3])
            for line in lines
            if (match := CLOCK.fullmatch(line)) and match[1] == stream
        ),
        None,
    )
    frames = decoded_bytes = 0
    first = last = None
    monotonic = True
    if timebase:
        for line in lines:
            if not (match := FRAME.fullmatch(line)) or match[1] != stream:
                continue
            timestamp = int(match[2]) * timebase
            if int(match[2]) == -(1 << 63):
                continue
            if first is None:
                first = timestamp
            if last is not None and timestamp < last:
                monotonic = False
            last = timestamp
            frames += 1
            decoded_bytes += int(match[3])
    return {
        "decoded_frames": frames,
        **({"pcm_bytes": decoded_bytes} if audio else {}),
        "first_pts_seconds": first,
        "last_pts_seconds": last,
        "timestamps_advance": monotonic
        and first is not None
        and last is not None
        and last > first,
    }


def check(path: Path, seconds: int) -> tuple[dict, int]:
    result: dict[str, object] = {
        "scope": "local_media_decode",
        "native_playback": "not_tested",
    }
    try:
        # Reject FIFOs/devices before open, and trailing symlinks or swapped
        # files again at open and fstat. No URLs, filenames or logs leave FFmpeg.
        if not stat.S_ISREG(path.lstat().st_mode):
            raise MediaCheckError("expected one regular file, not a symlink or device")
        with os.fdopen(
            os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK),
            "rb",
            buffering=0,
        ) as source:
            container = demuxer(source)
            if (ffmpeg := shutil.which("ffmpeg")) is None:
                return dict(
                    result,
                    status="tool_unavailable",
                    reason="FFmpeg is not installed on PATH",
                ), 2
            code, records, errors = decode(source, ffmpeg, container, seconds)
    except MediaCheckError as error:
        return dict(result, status="inconclusive", reason=str(error)), 2
    except OSError:
        return dict(
            result,
            status="inconclusive",
            reason="could not read local file or run FFmpeg",
        ), 2

    video = evidence(records, audio=False)
    audio = evidence(records, audio=True)
    proved = int(bool(video["timestamps_advance"])) + int(
        bool(audio["timestamps_advance"])
    )
    result.update(
        container=container, requested_seconds=seconds, video=video, audio=audio
    )
    if code and b"Protocol not found" in errors:
        return dict(
            result,
            status="tool_unavailable",
            reason="FFmpeg with the fd protocol is required",
        ), 2
    if code:
        return dict(result, status="decode_failed", ffmpeg_exit_code=code), 1
    if proved == 2:
        return dict(result, status="local_av_decoded"), 0
    return dict(result, status="partial" if proved else "decode_unverified"), 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "file", type=Path, help="Local media you own or are authorized to test"
    )
    parser.add_argument(
        "--seconds", type=int, choices=range(1, 11), default=3, metavar="1..10"
    )
    args = parser.parse_args()
    result, exit_code = check(args.file, args.seconds)
    print(json.dumps(result))
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
