"""The HTTP side of the bridge: the API, the live stream and the console.

`app` builds the application from one router per feature, and `server` runs it. This module
is the public surface, and consumers import from here.
"""

from streamline_bridge.http.app import make_app
from streamline_bridge.http.server import make_server, serve
from streamline_bridge.http.services import Services

__all__ = ["Services", "make_app", "make_server", "serve"]
