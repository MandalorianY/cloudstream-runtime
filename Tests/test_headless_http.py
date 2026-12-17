import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

path = Path(__file__).resolve().parents[1] / "Tools/Compatibility/headless_http.py"
spec = importlib.util.spec_from_file_location(path.stem, path)
http = importlib.util.module_from_spec(spec)
spec.loader.exec_module(http)


class HTTPTests(unittest.TestCase):
    def test_https_transport_denies_untrusted_destinations_and_mixed_dns(self):
        for url in ["file:///tmp/file", "http://example.org", "https://x.example:8443/path",
                    "https://username@x.example/", "https://example.org/\n"]:
            with self.subTest(url=url), self.assertRaises(ValueError):
                http.destination(url)
        for ip in ["127.0.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "224.1.1.1"]:
            with patch.object(http.socket, "getaddrinfo", return_value=[
                    (0, 0, 0, "", ("8.8.8.8", 443)), (0, 0, 0, "", (ip, 443))]):
                with self.assertRaises(ValueError):
                    http.public_address("content.example")

    def test_unsupported_method_never_opens_connection(self):
        with patch.object(http, "PublicHTTPS") as conn:
            with self.assertRaises(ValueError):
                http.exchange(dict(url="https://content.example", method="POST", headers=[]))
            conn.assert_not_called()

    def test_cross_origin_redirect_strips_sensitive_headers_and_bounds_sample(self):
        request = dict(url="https://example.org/movie", method="GET", follow=True, sample=True,
                       headers=[["Cookie", "sample"], ["Authorization", "example"], ["X-Guest", "secret"]])
        with patch.object(http, "PublicHTTPS") as connection:
            response = connection.return_value.getresponse.return_value
            response.getheader.side_effect = ["https://cdn.example/movie", None, "identity"]
            response.status = 302
            response.read.return_value = b""
            response.getheaders.return_value = []
            http.exchange(request)
            first, second = connection.return_value.request.call_args_list
            self.assertEqual(first.kwargs["headers"]["cookie"], "sample")
            self.assertFalse({"cookie", "authorization", "x-guest"} & second.kwargs["headers"].keys())
            self.assertEqual(second.kwargs["headers"]["range"], "bytes=0-4095")
            response.read.assert_called_once_with(4096)

    def test_hls_checks_one_segment_without_following_keys_or_disclosing_headers(self):
        request = dict(url="https://video.example/test/master", method="GET", follow=True, sample=True,
                       headers=[["Cookie", "sample"], ["Authorization", "secret"]])
        with patch.object(http, "PublicHTTPS") as connection:
            response = connection.return_value.getresponse.return_value
            response.status = 206
            response.getheader.side_effect = lambda name, default=None: default
            response.getheaders.return_value = []
            response.read.side_effect = [
                b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=32\nchild.m3u8\n",
                b'#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI="ignored"\n#EXTINF:4,\nhttps://cdn.example/part.ts\n',
                (b"G" + bytes(187)) * 3,
            ]
            result = http.exchange(request)
            self.assertEqual(result["segment"], "MPEG-TS segment")
            calls = connection.return_value.request.call_args_list
            self.assertEqual([call.args[1] for call in calls], ["/test/master", "/test/child.m3u8", "/part.ts"])
            self.assertEqual(calls[-1].kwargs["headers"], {"range": "bytes=0-4095",
                                                          "user-agent": "Cloudstream-Compatibility/1.0"})

    def test_truncated_or_byte_range_segments_are_not_guessed(self):
        prefix = b"#EXTM3U\n#EXT-X-VERSION:4\n#EXTINF:4,\n"
        self.assertIsNone(http.playlist_target(prefix.ljust(4096, b"x")))
        self.assertIsNone(http.playlist_target(prefix + b"#EXT-X-BYTERANGE:64@32\nmovie.ts\n"))
        self.assertEqual(http.segment_status(b" <html>"), "segment returned markup")
