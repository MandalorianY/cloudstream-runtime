"""One bounded public HTTPS exchange for the opt-in desktop runtime probe."""
import base64
import http.client
import ipaddress
import json
import re
import signal
import socket
import ssl
import sys
from urllib.parse import urljoin, urlsplit

LIMIT = 4 * 1024 * 1024
HOP_HEADERS = {"host", "content-length", "transfer-encoding", "connection", "proxy-authorization",
               "proxy-connection", "upgrade", "accept-encoding", "te", "trailer", "expect"}
PUBLIC_HEADERS = {"user-agent", "accept", "accept-language", "range"}


def require(ok):
    if not ok:
        raise ValueError("outside headless transport policy")


def destination(url):
    require(isinstance(url, str) and len(url) <= 16384 and not re.search(r"[\\\x00-\x20\x7f]", url))
    parts = urlsplit(url)
    host = parts.hostname or ""
    require(parts.scheme == "https" and parts.port in (None, 443) and parts.username is None
            and re.fullmatch(r"[a-z0-9.-]+", host) and "." in host and not host.endswith(".local"))
    path = (parts.path or "/") + ("?" + parts.query if parts.query else "")
    return host, path


def public_address(host):
    addresses = socket.getaddrinfo(host, 443, socket.AF_INET, socket.SOCK_STREAM)
    require(addresses)
    for _, _, _, _, (ip, port) in addresses:
        address = ipaddress.IPv4Address(ip)
        require(port == 443 and address.is_global and not address.is_multicast and not address.is_reserved)
    return addresses[0][4][0]


class PublicHTTPS(http.client.HTTPSConnection):
    def connect(self):
        # Resolve once, connect to the checked numeric address, verify TLS against the original host.
        address = public_address(self.host)
        raw = socket.create_connection((address, 443), self.timeout)
        try:
            self.sock = self._context.wrap_socket(raw, server_hostname=self.host)
        except Exception:
            raw.close()
            raise


def playlist_target(body):
    """Only follow complete URI lines for ordinary variants or segments, never keys."""
    data = body.removeprefix(b"\xef\xbb\xbf").lstrip()
    if not data.startswith(b"#EXTM3U") or b"#EXT-X-" not in data:
        return None
    if len(body) == 4096 and not data.endswith(b"\n"):
        data = data.rpartition(b"\n")[0]
    target = None
    for line in data.decode("utf-8").splitlines():
        line = line.strip()
        if line.startswith("#EXT-X-STREAM-INF:"):
            target = "variant"
        elif line.startswith("#EXTINF:"):
            target = "segment"
        elif line.startswith(("#EXT-X-BYTERANGE:", "#EXT-X-GAP")):
            return None
        elif line and not line.startswith("#") and target:
            return target, line
    return None


def segment_status(body):
    if len(body) >= 377 and body[0] == body[188] == body[376] == 0x47:
        return "MPEG-TS segment"
    if body[4:8] in (b"styp", b"ftyp", b"moof", b"sidx"):
        return "ISO BMFF segment"
    if body.lstrip().startswith(b"<"):
        return "segment returned markup"
    return "unverified segment" if body else "empty segment"


def follow_headers(headers, host, url):
    if destination(url)[0] == host:
        return headers
    return {k: v for k, v in headers.items() if k in PUBLIC_HEADERS}


def exchange(request):
    method, url = request["method"], request["url"]
    require(method in ("GET", "HEAD"))
    headers = {}
    for key, value in request["headers"]:
        require(re.fullmatch(r"[A-Za-z0-9_-]+", key) and not re.search(r"[\x00-\x1f\x7f]", value))
        key = key.lower()
        if key not in HOP_HEADERS:
            headers[key] = value
    require(sum(len(k) + len(v) for k, v in headers.items()) <= 32768)
    headers.setdefault("user-agent", "Cloudstream-Compatibility/1.0")
    headers["accept-encoding"] = "identity"
    if request["sample"]:
        headers["range"] = "bytes=0-4095"
    primary = None
    target = None
    for _ in range(5):
        host, path = destination(url)
        conn = PublicHTTPS(host, timeout=6, context=ssl.create_default_context())
        try:
            conn.request(method, path, headers=headers)
            response = conn.getresponse()
            location = response.getheader("Location")
            if request["follow"] and location and response.status in (301, 302, 303, 307, 308):
                url = urljoin(url, location)
                headers = follow_headers(headers, host, url)
                continue
            require(response.getheader("Content-Encoding", "identity").lower() == "identity")
            body = response.read(4096 if request["sample"] else LIMIT + 1)
            require(len(body) <= LIMIT)
            if primary is None:
                primary = {"code": response.status, "headers": response.getheaders(),
                           "body": base64.b64encode(body).decode("ascii")}
            if not request["sample"]:
                return primary
            if response.status not in (200, 206):
                if target:
                    primary["segment"] = f"{target} HTTP {response.status}"
                return primary
            if target == "segment":
                primary["segment"] = segment_status(body)
                return primary
            next_item = playlist_target(body)
            if not next_item or (target and next_item[0] != "segment"):
                return primary
            target, relative = next_item
            url = urljoin(url, relative)
            headers = follow_headers(headers, host, url)
        except (ValueError, OSError, http.client.HTTPException):
            if primary is None:
                raise
            primary["segment"] = "child request blocked"
            return primary
        finally:
            conn.close()
    if primary is not None:
        primary["segment"] = "request limit"
        return primary
    raise ValueError("redirect limit")


if __name__ == "__main__":
    signal.alarm(9)
    try:
        req = json.loads(sys.stdin.buffer.read(65537))
        signal.setitimer(signal.ITIMER_REAL, max(0.1, min(8.0, req["timeout_ms"] / 1000)))
        result = exchange(req)
    except (ValueError, KeyError, TypeError):
        result = {"blocked": "policy"}
    except (OSError, http.client.HTTPException):
        result = {"blocked": "network"}
    json.dump(result, sys.stdout)
