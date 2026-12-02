"""Read-only, public HTTPS downloads for operator-configured catalog sources."""
from dataclasses import dataclass
import http.client
import ipaddress
import socket
import ssl
import time
from urllib.parse import urlsplit

from . import __version__
from .contracts import https

_NONPUBLIC_TRANSITION = (
    ipaddress.ip_network("64:ff9b::/96"),
    ipaddress.ip_network("64:ff9b:1::/48"),
    ipaddress.ip_network("2002::/16"),
    ipaddress.ip_network("2001::/32"),
)


def _public(address):
    ip = ipaddress.ip_address(address)
    return (ip.is_global and not ip.is_multicast and not ip.is_reserved
            and not getattr(ip, "ipv4_mapped", None)
            and not any(ip in network for network in _NONPUBLIC_TRANSITION))


def _resolve(host, port):
    records = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM, proto=socket.IPPROTO_TCP)
    addresses = tuple(dict.fromkeys(record[4][0] for record in records))
    if not addresses or any(not _public(address) for address in addresses):
        raise ValueError("source must resolve exclusively to public addresses")
    return addresses


class _PinnedHTTPS(http.client.HTTPSConnection):
    def __init__(self, host, port, address, context, timeout):
        super().__init__(host, port, context=context, timeout=timeout)
        self.address = address
        self.tls_context = context

    def connect(self):
        # Keep the original hostname for TLS/SNI and HTTP Host; do not resolve it again.
        with_socket = socket.create_connection((self.address, self.port), self.timeout)
        try:
            self.sock = self.tls_context.wrap_socket(with_socket, server_hostname=self.host)
        except BaseException:
            with_socket.close()
            raise


@dataclass(frozen=True)
class Response:
    data: bytes
    etag: str
    unchanged: bool = False


def get_json(url: str, max_bytes: int, marker: str = "") -> Response:
    parsed = urlsplit(https(url))
    port = parsed.port or 443
    host = parsed.hostname.encode("idna").decode("ascii")
    target = parsed.path or "/"
    if parsed.query:
        target += "?" + parsed.query
    headers = {"Accept": "application/json", "Accept-Encoding": "identity",
               "User-Agent": f"Engawa-Catalog/{__version__}", "Connection": "close"}
    if marker:
        headers["If-None-Match"] = marker
    addresses = _resolve(host, port)
    deadline = time.monotonic() + 15
    context = ssl.create_default_context()
    # Retry only connection failures, not HTTP/application errors.
    for address in addresses[:4]:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            break
        conn = _PinnedHTTPS(host, port, address, context, min(5, remaining))
        try:
            conn.connect()
        except ssl.SSLError:
            raise OSError("source TLS could not be verified") from None
        except OSError:
            conn.close()
            continue
        try:
            conn.request("GET", target, headers=headers)
            with conn.getresponse() as response:
                if response.status == 304 and marker:
                    return Response(b"", marker, True)
                if response.status != 200:
                    raise OSError("unexpected source HTTP status")
                if response.getheader("Content-Encoding", "identity").lower() != "identity":
                    raise ValueError("unexpected source encoding")
                data = bytearray()
                expected = response.length
                if expected is not None and expected > max_bytes:
                    raise ValueError("source body is too large")
                while True:
                    if time.monotonic() >= deadline:
                        raise TimeoutError("source read deadline expired")
                    chunk = response.read1(min(65536, max_bytes + 1 - len(data)))
                    if not chunk:
                        break
                    data.extend(chunk)
                    if len(data) > max_bytes:
                        raise ValueError("source body is too large")
                if expected is not None and len(data) != expected:
                    raise OSError("source response was truncated")
                etag = response.getheader("ETag", "")
                if len(etag) > 512 or not all(32 <= ord(c) <= 126 for c in etag):
                    etag = ""
                return Response(bytes(data), etag)
        except http.client.HTTPException:
            raise OSError("invalid HTTP response from source") from None
        finally:
            conn.close()
    raise OSError("could not connect to source")
