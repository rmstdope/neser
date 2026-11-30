"""Serve one directory read-only on 127.0.0.1 with CORS, so a NESER page on another port can fetch from it.

Used by the verify-neser skill (.claude/skills/verify-neser) to hand the web frontend the ROMs,
firmware, mockups and headless captures that the bundled library does not serve (nr-yh9y). Stop it
with Ctrl-C or by killing its pid.

    python3 -I scripts/serve_cors.py <port> <directory>
"""

import functools
import http.server
import sys


class CorsHandler(http.server.SimpleHTTPRequestHandler):
    def end_headers(self) -> None:
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    # Read-only: refuse the write verbs outright.
    def do_PUT(self) -> None:
        self.send_error(405)

    do_POST = do_PUT
    do_DELETE = do_PUT


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit("usage: serve_cors.py <port> <directory>")
    port, directory = int(sys.argv[1]), sys.argv[2]
    handler = functools.partial(CorsHandler, directory=directory)
    with http.server.ThreadingHTTPServer(("127.0.0.1", port), handler) as server:
        print(f"serving {directory} at http://127.0.0.1:{port}/", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
