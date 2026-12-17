import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPT = (
    Path(__file__).resolve().parents[1] / "Tools/Compatibility/verify-local-media.py"
)
spec = importlib.util.spec_from_file_location("verify_local_media", SCRIPT)
assert spec is not None and spec.loader is not None
media = importlib.util.module_from_spec(spec)
spec.loader.exec_module(media)

HEADER = b"\0\0\0\x18ftypisom"


class LocalMediaTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def test_external_inputs_never_reach_ffmpeg(self):
        path = self.root / "source.mp4"
        path.write_text("#EXTM3U\nhttps://media.example.invalid/stream.ts\n")
        symlink = self.root / "link.mp4"
        symlink.symlink_to(path)
        fifo = self.root / "fifo"
        os.mkfifo(fifo)
        with patch.object(media.shutil, "which") as binary:
            for candidate in (path, symlink, fifo, self.root):
                result, exit_code = media.check(candidate, 3)
                self.assertEqual((result["status"], exit_code), ("inconclusive", 2))
            binary.assert_not_called()

    def test_ffmpeg_absent_is_explicit(self):
        path = self.root / "source.mp4"
        path.write_bytes(HEADER)
        with patch.object(media.shutil, "which", return_value=None):
            result, exit_code = media.check(path, 3)
        self.assertEqual((result["status"], exit_code), ("tool_unavailable", 2))
        self.assertIn("FFmpeg", result["reason"])

    def test_only_decoded_frames_with_advancing_timestamps_count(self):
        header = b"#tb 0: 1/100\n#codec_id 0: rawvideo\n"
        frame = b"0, 0, %d, 1, 100, 0xabcdef00\n"
        self.assertFalse(media.evidence(header, audio=False)["timestamps_advance"])
        self.assertFalse(
            media.evidence(header + 2 * (frame % 0), audio=False)["timestamps_advance"]
        )
        self.assertFalse(
            media.evidence(header + (frame % 10) + (frame % 0), audio=False)[
                "timestamps_advance"
            ]
        )
        result = media.evidence(header + (frame % 0) + (frame % 10), audio=False)
        self.assertEqual(
            (result["decoded_frames"], result["last_pts_seconds"]), (2, 0.1)
        )
        self.assertTrue(result["timestamps_advance"])
        self.assertFalse(
            media.evidence(header + (frame % 0) + (frame % 10), audio=True)[
                "timestamps_advance"
            ]
        )

    def test_probe_bounds(self):
        helper = self.root / "fake-ffmpeg"
        source = self.root / "owned.mp4"
        source.write_bytes(HEADER)
        cases = [
            ("import time; time.sleep(20)", "decode timed out"),
            ("import os; os.write(1, b'x' * 4096)", "output limit reached"),
        ]
        for body, reason in cases:
            with self.subTest(reason=reason):
                helper.write_text(f"#!{sys.executable}\n{body}\n")
                helper.chmod(0o700)
                with (
                    patch.object(media.shutil, "which", return_value=str(helper)),
                    patch.object(media, "WALL_SECONDS", 0.5),
                    patch.object(media, "LOG_LIMIT", 1024),
                ):
                    result, exit_code = media.check(source, 3)
                self.assertEqual((result["status"], exit_code), ("inconclusive", 2))
                self.assertIn(reason, result["reason"])

    def test_owned_mp4_decode_partial_and_invalid(self):
        ffmpeg = shutil.which("ffmpeg")
        if not ffmpeg:
            self.skipTest("FFmpeg not installed")
        protocols = subprocess.check_output(
            [ffmpeg, "-protocols"], stderr=subprocess.DEVNULL, timeout=5
        )
        if b"fd" not in protocols.split():
            self.skipTest("FFmpeg fd protocol not installed")
        av, video, bad = (self.root / f"{name}.mp4" for name in ("av", "video", "bad"))
        generate = [
            ffmpeg,
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=128x72:rate=8",
        ]
        for path, audio in (
            (
                av,
                [
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=16000",
                    "-c:a",
                    "aac",
                ],
            ),
            (video, []),
        ):
            subprocess.run(
                [*generate, *audio, "-t", "1", "-c:v", "mpeg4", path],
                check=True,
                timeout=10,
            )
        bad.write_bytes(HEADER)
        for path, status, code in (
            (av, "local_av_decoded", 0),
            (video, "partial", 1),
            (bad, "decode_failed", 1),
        ):
            with self.subTest(status=status):
                process = subprocess.run(
                    [sys.executable, SCRIPT, path],
                    check=False,
                    capture_output=True,
                    timeout=15,
                )
                report = json.loads(process.stdout)
                self.assertEqual((report["status"], process.returncode), (status, code))
                self.assertEqual(report["native_playback"], "not_tested")
                if code == 0:
                    self.assertGreater(report["video"]["decoded_frames"], 1)
                    self.assertGreater(report["audio"]["pcm_bytes"], 0)
                    self.assertTrue(report["video"]["timestamps_advance"])
                    self.assertTrue(report["audio"]["timestamps_advance"])


if __name__ == "__main__":
    unittest.main()
