"""TLS 1.3 PSK authentication and persistent transport state (mode + keys)."""

import ssl
import threading
from typing import TYPE_CHECKING, Any, Final, Literal

from pydantic import BaseModel, ConfigDict

from streamline_bridge.api_models import TransportKeyId, TransportPsk, TransportSnapshot
from streamline_bridge.private_file import read_private_file, write_private_file
from streamline_bridge.source_identity import TRANSPORT_KEY_ID_PATTERN
from streamline_bridge.tcp import AuthenticatedConnection, CleartextAuthenticator

if TYPE_CHECKING:
    import socket
    from collections.abc import Callable
    from pathlib import Path

    from streamline_bridge.tcp import ConnectionAuthenticator

CONTRACT_VERSION: Final = 1
DEFAULT_PORT: Final = 39000
MAX_KEYS: Final = 64
MAX_STATE_FILE_BYTES: Final = 16 * 1024
TLS_CIPHER: Final = "TLS_AES_128_GCM_SHA256"
TLS_IDENTITY_PREFIX: Final = f"eli1:{CONTRACT_VERSION}:"
TLS_VERSION: Final = "TLSv1.3"


class TransportStateError(ValueError):
    """A state file the bridge must not use, or a change of its keys that it refuses."""


class TransportState(BaseModel):
    """The mode of the listener and the device keys, as one private file holds them."""

    # An error must not show a key.
    model_config = ConfigDict(extra="forbid", strict=True, hide_input_in_errors=True)

    version: Literal[1]
    tls_enabled: bool
    keys: dict[TransportKeyId, TransportPsk]


class TransportStateStore:
    """Thread-safe transport state, whose changes reach the file before they apply."""

    def __init__(self, path: Path, maximum: int = MAX_KEYS) -> None:
        self._path = path
        self._maximum = maximum
        self._lock = threading.Lock()
        self._state = self._load()

    @property
    def tls_enabled(self) -> bool:
        return self._state.tls_enabled

    def set_tls_enabled(self, enabled: bool) -> None:
        with self._lock:
            self._change(tls_enabled=enabled)

    def get(self, key_id: str) -> bytes | None:
        psk = self._state.keys.get(key_id)
        return bytes.fromhex(psk) if psk is not None else None

    def ids(self) -> tuple[str, ...]:
        return tuple(sorted(self._state.keys))

    def put(self, key_id: str, psk: str) -> None:
        with self._lock:
            keys = self._state.keys | {key_id: psk}
            if len(keys) > self._maximum:
                raise TransportStateError(f"transport key limit reached ({self._maximum})")
            self._change(keys=keys)

    def delete(self, key_id: str) -> None:
        with self._lock:
            keys = dict(self._state.keys)
            if keys.pop(key_id, None) is None:
                raise TransportStateError("unknown transport key id")
            self._change(keys=keys)

    def _load(self) -> TransportState:
        try:
            body = read_private_file(self._path, MAX_STATE_FILE_BYTES)
            if body is None:
                return TransportState(version=1, tls_enabled=False, keys={})
            state = TransportState.model_validate_json(body)
        except ValueError as exc:
            raise TransportStateError(f"cannot use the transport state file {self._path}: {exc}") from exc
        if len(state.keys) > self._maximum:
            raise TransportStateError(f"the transport state file {self._path} has more than {self._maximum} keys")
        return state

    def _change(self, **changes: Any) -> None:
        """Replace the state as a whole, so that a reader needs no lock."""
        state = TransportState.model_validate(self._state.model_dump() | changes)
        write_private_file(self._path, state.model_dump_json().encode())
        self._state = state


class TlsPskAuthenticator:
    """Authenticate one producer before the source registry can observe it."""

    def __init__(self, keys: TransportStateStore) -> None:
        self._keys = keys
        self._local = threading.local()
        self._lock = threading.Lock()
        self._successes = 0
        self._failures = 0
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_3
        context.maximum_version = ssl.TLSVersion.TLSv1_3
        context.options |= ssl.OP_NO_TICKET
        # A middlebox-compatibility change_cipher_spec makes the device's dynamic
        # mbedTLS buffers reserve a full 16 KiB record for each handshake.
        context.options &= ~ssl.OP_ENABLE_MIDDLEBOX_COMPAT
        context.num_tickets = 0
        context.set_psk_server_callback(self._lookup_psk)
        self._context = context

    def authenticate(self, conn: socket.socket, _addr: tuple[str, int]) -> AuthenticatedConnection:
        self._local.key_id = None
        try:
            stream = self._context.wrap_socket(conn, server_side=True)
            key_id: str | None = self._local.key_id
            cipher = stream.cipher()
            if key_id is None or stream.version() != TLS_VERSION or cipher is None or cipher[0] != TLS_CIPHER:
                stream.close()
                raise ValueError("producer did not negotiate the required TLS profile")
        except OSError, ssl.SSLError, ValueError:
            self._record(False)
            raise
        self._record(True)
        return AuthenticatedConnection(stream, key_id, "tls-psk")

    def snapshot(self) -> tuple[int, int]:
        with self._lock:
            return self._successes, self._failures

    def _lookup_psk(self, identity: str | None) -> bytes:
        key_id = parse_identity(identity)
        key = self._keys.get(key_id) if key_id is not None else None
        if key is None:
            self._local.key_id = None
            return b""
        self._local.key_id = key_id
        return key

    def _record(self, success: bool) -> None:
        with self._lock:
            if success:
                self._successes += 1
            else:
                self._failures += 1


class TransportControl:
    """Transport policy boundary between the PCM listener and the HTTP adapter.

    The PCM listener asks it for the authenticator matching the current mode;
    the HTTP adapter drives mode and key mutations through it. Every mutation
    persists first, then disconnects the producers it invalidates: a mode
    change drops all of them so exactly one protocol is ever admitted, and a
    key replacement or deletion drops that key's live TLS sessions and every
    connection that still authenticates.
    """

    def __init__(self, store: TransportStateStore, *, port: int) -> None:
        self.store = store
        self.authenticator = TlsPskAuthenticator(store)
        self._cleartext = CleartextAuthenticator()
        self._port = port
        self._disconnect_producers: Callable[[str | None], None] = lambda _source_key: None

    @property
    def tls_enabled(self) -> bool:
        return self.store.tls_enabled

    def producer_authenticator(self) -> ConnectionAuthenticator:
        return self.authenticator if self.tls_enabled else self._cleartext

    def bind_producer_disconnect(self, disconnect: Callable[[str | None], None]) -> None:
        self._disconnect_producers = disconnect

    def set_tls_enabled(self, enabled: bool) -> None:
        if self.store.tls_enabled == enabled:
            return
        self.store.set_tls_enabled(enabled)
        self._disconnect_producers(None)

    def put_key(self, key_id: str, psk: str) -> None:
        """Provision or replace one key; a replacement revokes its sessions."""
        replacing = self.store.get(key_id) is not None
        self.store.put(key_id, psk)
        if replacing:
            self._disconnect_producers(key_id)

    def delete_key(self, key_id: str) -> None:
        """Remove one key, then close every session it authenticated."""
        self.store.delete(key_id)
        self._disconnect_producers(key_id)

    def snapshot(self) -> TransportSnapshot:
        successes, failures = self.authenticator.snapshot()
        return TransportSnapshot(
            contract_version=CONTRACT_VERSION,
            mode="tls-psk" if self.tls_enabled else "cleartext",
            port=self._port,
            key_ids=list(self.store.ids()),
            auth_successes=successes,
            auth_failures=failures,
        )


def parse_identity(identity: str | None) -> str | None:
    if identity is None or not identity.startswith(TLS_IDENTITY_PREFIX):
        return None
    key_id = identity.removeprefix(TLS_IDENTITY_PREFIX)
    return key_id if TRANSPORT_KEY_ID_PATTERN.fullmatch(key_id) else None
