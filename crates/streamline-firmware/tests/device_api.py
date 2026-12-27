"""The HTTP API of a device, emulated or real."""

import time
from collections.abc import Callable
from dataclasses import dataclass, field

import requests
from requests.auth import HTTPDigestAuth

# The one account that a device has.
_USERNAME = "admin"
_REQUEST_TIMEOUT = 10.0
_POLL_INTERVAL = 0.5


@dataclass(frozen=True)
class DeviceApi:
    base_url: str
    admin_key: str | None = field(default=None, repr=False)

    def get(self, path: str, status: int = 200) -> requests.Response:
        """Read `path`, which must answer with `status`."""
        return self._expect(status, self.request("GET", path))

    def post(self, path: str, body: object = None, status: int = 200) -> requests.Response:
        """Start the action at `path`, which must answer with `status`."""
        return self._expect(status, self.request("POST", path, body))

    def put(self, path: str, body: object, status: int = 200) -> requests.Response:
        """Replace what `path` names with `body`. It must answer with `status`."""
        return self._expect(status, self.request("PUT", path, body))

    def delete(self, path: str, status: int = 200) -> requests.Response:
        """Erase what `path` names. It must answer with `status`."""
        return self._expect(status, self.request("DELETE", path))

    def request(self, method: str, path: str, body: object = None) -> requests.Response:
        return requests.request(
            method,
            self.base_url + path,
            json=body,
            auth=HTTPDigestAuth(_USERNAME, self.admin_key) if self.admin_key else None,
            timeout=_REQUEST_TIMEOUT,
            # The setup console's own address is for clients of the setup network.
            allow_redirects=False,
        )

    def wait_until_ready(self, timeout: float, check_running: Callable[[], None] = lambda: None) -> None:
        """Return once the device answers. `check_running` raises when it cannot answer anymore."""
        deadline = time.monotonic() + timeout
        while True:
            check_running()
            try:
                self.get("/api/status")
                return
            except AssertionError, requests.RequestException:
                if time.monotonic() >= deadline:
                    raise
            time.sleep(_POLL_INTERVAL)

    @staticmethod
    def _expect(status: int, response: requests.Response) -> requests.Response:
        request = f"{response.request.method} {response.request.path_url}"
        assert response.status_code == status, f"{request} answered {response.status_code}: {response.text[:200]!r}"
        return response
