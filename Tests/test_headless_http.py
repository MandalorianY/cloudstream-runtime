import importlib.util
import json
import os
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

path = Path(__file__).resolve().parents[1] / "Tools/Compatibility/headless_http.py"
spec = importlib.util.spec_from_file_location(path.stem, path)
if spec is None or spec.loader is None:
    raise ImportError("Cannot load test module")
http = importlib.util.module_from_spec(spec)
spec.loader.exec_module(http)


class HTTPTests(unittest.TestCase):
    def test_public_relative_metadata_redirect_reaches_catalog(self):
        request = dict(
            url="https://catalog.example/find?name=Aston%20Villa",
            method="GET",
            headers=[],
            sample=False,
            follow=True,
        )
        with (
            patch.dict(
                os.environ,
                {
                    http.ALLOW_HOSTS_ENV: json.dumps(["catalog.example"]),
                },
            ),
            patch.object(http, "PublicHTTPS") as connection,
            patch.object(http.ssl, "create_default_context") as tls,
        ):
            moved, catalog = Mock(status=302), Mock(status=200)
            moved.getheader.return_value = "/en/find?name=Aston%20Villa"
            catalog.getheader.side_effect = lambda name, default=None: default
            catalog.getheaders.return_value = [("Content-Type", "application/json")]
            catalog.read.return_value = b"[]"
            connection.return_value.getresponse.side_effect = [moved, catalog]

            reply = http.exchange(request)
            self.assertEqual(reply["code"], 200)
            self.assertEqual(
                reply["redirect"],
                {
                    "url": "https://catalog.example/en/find?name=Aston%20Villa",
                    "method": "GET",
                    "header_names": [],
                },
            )
            self.assertEqual(
                [call.args for call in connection.return_value.request.call_args_list],
                [
                    ("GET", "/find?name=Aston%20Villa"),
                    ("GET", "/en/find?name=Aston%20Villa"),
                ],
            )
            moved.read.assert_not_called()
            tls.assert_called_once()
            self.assertTrue(
                all(
                    call.kwargs["context"] is tls.return_value
                    for call in connection.call_args_list
                )
            )

    def test_redirect_to_login_outside_allowed_host_is_not_contacted(self):
        request = dict(
            url="https://catalog.example/find",
            method="GET",
            headers=[],
            sample=False,
            follow=True,
        )
        with (
            patch.dict(
                os.environ,
                {
                    http.ALLOW_HOSTS_ENV: json.dumps(["catalog.example"]),
                },
            ),
            patch.object(http, "PublicHTTPS") as connection,
        ):
            response = connection.return_value.getresponse.return_value
            response.status = 302
            response.getheader.return_value = "https://accounts.example/login"
            with self.assertRaises(ValueError):
                http.exchange(request)
            connection.assert_called_once()
            self.assertEqual(connection.call_args.args[0], "catalog.example")
            response.read.assert_not_called()

    def test_exact_host_policy_denies_nonmatches_before_opening_connection(self):
        self.assertEqual(http.exact_host("Catalog.Example"), "catalog.example")
        for invalid in (
            "*.example.com",
            ".example.com",
            "example.com.",
            "https://example.com",
            "example.com:443",
        ):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                http.exact_host(invalid)
        with (
            patch.dict(
                os.environ, {http.ALLOW_HOSTS_ENV: json.dumps(["catalog.example"])}
            ),
            patch.object(http, "PublicHTTPS") as connection,
        ):
            allow = http.allowed_hosts()
            self.assertEqual(
                http.destination("https://CATALOG.example/feed", allow),
                ("catalog.example", "/feed"),
            )
            for host in (
                "other.example",
                "cdn.catalog.example",
                "catalog.example.other",
                "catalog.example.",
            ):
                with self.subTest(host=host), self.assertRaises(ValueError):
                    http.exchange(
                        dict(
                            url="https://" + host + "/feed",
                            method="GET",
                            headers=[],
                            sample=False,
                        )
                    )
            connection.assert_not_called()
        with (
            patch.dict(os.environ, {http.ALLOW_HOSTS_ENV: "[]"}),
            self.assertRaises(ValueError),
        ):
            http.allowed_hosts()

    def test_allowlist_checks_redirect_before_contacting_target(self):
        request = dict(
            url="https://catalog.example/feed",
            method="GET",
            headers=[],
            sample=False,
            follow=True,
        )
        for allowed in (["catalog.example"], ["catalog.example", "cdn.example"]):
            with (
                self.subTest(allowed=allowed),
                patch.dict(os.environ, {http.ALLOW_HOSTS_ENV: json.dumps(allowed)}),
                patch.object(http, "PublicHTTPS") as connection,
            ):
                first, second = Mock(status=302), Mock(status=200)
                connection.return_value.getresponse.side_effect = [first, second]
                first.getheader.return_value = "https://cdn.example/feed"
                second.getheader.side_effect = lambda name, default=None: default
                second.getheaders.return_value = []
                second.read.return_value = b"catalog"
                if len(allowed) == 1:
                    with self.assertRaises(ValueError):
                        http.exchange(request)
                else:
                    self.assertEqual(http.exchange(request)["code"], 200)
                self.assertEqual(
                    [x.args[0] for x in connection.call_args_list], allowed
                )

    def test_allowlist_covers_variant_and_segment_targets(self):
        request = dict(
            url="https://catalog.example/master.m3u8",
            method="GET",
            headers=[],
            sample=True,
            follow=True,
        )
        variant = "https://cdn.example/variant.m3u8"
        for allowed, reached in [
            (["catalog.example"], ["catalog.example"]),
            (["catalog.example", "cdn.example"], ["catalog.example", "cdn.example"]),
        ]:
            with (
                self.subTest(allowed=allowed),
                patch.dict(os.environ, {http.ALLOW_HOSTS_ENV: json.dumps(allowed)}),
                patch.object(http, "PublicHTTPS") as connection,
            ):
                response = connection.return_value.getresponse.return_value
                response.status = 206
                response.getheader.side_effect = lambda name, default=None: default
                response.getheaders.return_value = []
                response.read.side_effect = [
                    (
                        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=32\n" + variant + "\n"
                    ).encode(),
                    b"#EXTM3U\n#EXT-X-VERSION:4\n#EXTINF:4,\nhttps://blocked.example/seg.ts\n",
                ]
                self.assertEqual(
                    http.exchange(request)["segment"], "child request blocked"
                )
                self.assertEqual(
                    [x.args[0] for x in connection.call_args_list], reached
                )

    def test_https_transport_denies_untrusted_destinations_and_mixed_dns(self):
        for url in [
            "file:///tmp/file",
            "http://example.org",
            "https://x.example:8443/path",
            "https://username@x.example/",
            "https://example.org/\n",
        ]:
            with self.subTest(url=url), self.assertRaises(ValueError):
                http.destination(url)
        for ip in [
            "127.0.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.1.1.1",
        ]:
            with patch.object(
                http.socket,
                "getaddrinfo",
                return_value=[
                    (0, 0, 0, "", ("8.8.8.8", 443)),
                    (0, 0, 0, "", (ip, 443)),
                ],
            ):
                with self.assertRaises(ValueError):
                    http.public_address("content.example")

    def test_unsupported_method_never_opens_connection(self):
        with patch.object(http, "PublicHTTPS") as conn:
            with self.assertRaises(ValueError):
                http.exchange(
                    dict(url="https://content.example", method="POST", headers=[])
                )
            conn.assert_not_called()

    def test_cross_origin_redirect_strips_sensitive_headers_and_bounds_sample(self):
        request = dict(
            url="https://example.org/movie",
            method="GET",
            follow=True,
            sample=True,
            headers=[
                ["Cookie", "sample"],
                ["Authorization", "example"],
                ["X-Guest", "secret"],
            ],
        )
        with patch.object(http, "PublicHTTPS") as connection:
            response = connection.return_value.getresponse.return_value
            response.getheader.side_effect = [
                "https://cdn.example/movie",
                None,
                "identity",
            ]
            response.status = 302
            response.read.return_value = b""
            response.getheaders.return_value = []
            result = http.exchange(request)
            self.assertNotIn(
                "redirect", result
            )  # Prefix evidence is public, not a guest response.
            first, second = connection.return_value.request.call_args_list
            self.assertEqual(first.kwargs["headers"]["cookie"], "sample")
            self.assertFalse(
                {"cookie", "authorization", "x-guest"} & second.kwargs["headers"].keys()
            )
            self.assertEqual(second.kwargs["headers"]["range"], "bytes=0-4095")
            response.read.assert_called_once_with(4096)

    def test_redirect_metadata_names_only_headers_retained_for_the_final_request(self):
        request = dict(
            url="https://catalog.example/start",
            method="HEAD",
            follow=True,
            sample=False,
            headers=[
                ["Accept", "text/plain"],
                ["Accept-Encoding", "gzip"],
                ["Authorization", "fixture"],
                ["Cookie", "fixture"],
            ],
        )
        with patch.object(http, "PublicHTTPS") as connection:
            moved, final = Mock(status=307), Mock(status=200)
            moved.getheader.return_value = "https://other.example/final"
            final.getheader.side_effect = lambda name, default=None: default
            final.getheaders.return_value = []
            final.read.return_value = b""
            connection.return_value.getresponse.side_effect = [moved, final]
            self.assertEqual(
                http.exchange(request)["redirect"],
                {
                    "url": "https://other.example/final",
                    "method": "HEAD",
                    "header_names": ["accept"],
                },
            )
            connection.return_value.getresponse.side_effect = [final]
            self.assertNotIn("redirect", http.exchange(request))

    def test_hls_checks_one_segment_without_following_keys_or_disclosing_headers(self):
        request = dict(
            url="https://video.example/test/master",
            method="GET",
            follow=True,
            sample=True,
            headers=[["Cookie", "sample"], ["Authorization", "secret"]],
        )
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
            self.assertEqual(
                [call.args[1] for call in calls],
                ["/test/master", "/test/child.m3u8", "/part.ts"],
            )
            self.assertEqual(
                calls[-1].kwargs["headers"],
                {
                    "range": "bytes=0-4095",
                    "user-agent": "Cloudstream-Compatibility/1.0",
                },
            )

    def test_truncated_or_byte_range_segments_are_not_guessed(self):
        prefix = b"#EXTM3U\n#EXT-X-VERSION:4\n#EXTINF:4,\n"
        self.assertIsNone(http.playlist_target(prefix.ljust(4096, b"x")))
        self.assertIsNone(
            http.playlist_target(prefix + b"#EXT-X-BYTERANGE:64@32\nmovie.ts\n")
        )
        self.assertEqual(http.segment_status(b" <html>"), "segment returned markup")
