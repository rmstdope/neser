"""Serve the built web app from the current directory: what ``pnpm run serve`` runs in ``dist/``.

``python3 -m http.server`` with a longer queue for connections not yet accepted (nr-rcmo).

    python3 ../scripts/serve_web.py [port]
"""

import http.server
import sys


class WebAppServer(http.server.ThreadingHTTPServer):
    # The default of 5 resets connections when several browsers load the app at once.
    request_queue_size = 128


def main() -> None:
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8000
    http.server.test(http.server.SimpleHTTPRequestHandler, WebAppServer, port=port)


if __name__ == "__main__":
    main()
