"""The web app's server holds the burst of connections several browsers make at once (nr-rcmo).

With the standard library's queue of 5, browser tests running side by side had requests reset: the
app's script then never ran, and a game handed to the page was ignored.
"""

import http.server
import socket
import unittest

from scripts.serve_web import WebAppServer

# A browser opens up to six connections; several test workers start theirs together.
BURST = 32


class ServeWebTest(unittest.TestCase):
    def test_a_burst_of_connections_waits_its_turn(self) -> None:
        with WebAppServer(("127.0.0.1", 0), http.server.SimpleHTTPRequestHandler) as server:
            # Nothing accepts, as when the server is too busy to: the queue alone holds them.
            clients = []
            try:
                for index in range(BURST):
                    try:
                        clients.append(socket.create_connection(server.server_address[:2], timeout=2))
                    except OSError as error:
                        self.fail(f"connection {index + 1} of {BURST} was not taken: {error}")
            finally:
                for client in clients:
                    client.close()


if __name__ == "__main__":
    unittest.main()
