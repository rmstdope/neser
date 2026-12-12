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


class Ipv6Server(WebAppServer):
    address_family = socket.AF_INET6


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

    def test_an_ipv6_bind_answers_ipv4_too(self) -> None:
        # As `python3 -m http.server` does, also where a host makes IPv6 sockets IPv6-only.
        handler = http.server.SimpleHTTPRequestHandler
        with Ipv6Server(("::", 0), handler, bind_and_activate=False) as server:
            server.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
            server.server_bind()
            self.assertEqual(0, server.socket.getsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY))


if __name__ == "__main__":
    unittest.main()
