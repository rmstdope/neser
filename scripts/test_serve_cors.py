"""Tests for ``serve_cors.py``, the read-only CORS file server the verify-neser skill uses (nr-yh9y).

The verifier's page runs on one localhost port and fetches ROMs from this server on another, so
every response must carry the CORS header, and the server must never accept a write.
"""

import http.client
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.request
from pathlib import Path

SERVE_CORS = Path(__file__).resolve().parent / "serve_cors.py"


def _free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port: int = sock.getsockname()[1]
        return port


class ServeCorsTest(unittest.TestCase):
    def setUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        served = Path(self.dir.name, "served")
        served.mkdir()
        (served / "game.gb").write_bytes(b"\x01\x02\x03")
        Path(self.dir.name, "secret.txt").write_text("outside the served directory")
        self.port = _free_port()
        self.server = subprocess.Popen(
            [sys.executable, "-I", str(SERVE_CORS), str(self.port), str(served)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        self.addCleanup(self.server.wait)
        self.addCleanup(self.server.kill)
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            try:
                with socket.create_connection(("127.0.0.1", self.port), timeout=0.2):
                    return
            except OSError:
                time.sleep(0.05)
        self.fail("serve_cors.py never started listening")

    def _url(self, path: str) -> str:
        return f"http://127.0.0.1:{self.port}/{path}"

    def test_a_file_is_served_with_the_cors_header(self) -> None:
        with urllib.request.urlopen(self._url("game.gb")) as response:
            self.assertEqual(response.read(), b"\x01\x02\x03")
            self.assertEqual(response.headers["Access-Control-Allow-Origin"], "*")

    def test_a_write_is_refused(self) -> None:
        request = urllib.request.Request(self._url("game.gb"), data=b"x", method="PUT")
        with self.assertRaises(urllib.error.HTTPError) as caught:
            urllib.request.urlopen(request)
        self.assertEqual(caught.exception.code, 405)

    def test_a_sibling_file_is_not_reachable_through_dot_dot(self) -> None:
        # http.client sends the path exactly as written, so the server sees the `..`.
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        self.addCleanup(connection.close)
        connection.request("GET", "/../secret.txt")
        response = connection.getresponse()
        self.assertNotIn(b"outside the served directory", response.read())
        self.assertEqual(response.status, 404)


if __name__ == "__main__":
    unittest.main()
