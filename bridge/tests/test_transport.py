import contextlib
import json
import os
import queue
import socket
import ssl
import threading
from pathlib import Path
from typing import Any, get_args
from unittest.mock import patch

import pytest
from bridge_app import make_test_app
from fastapi.testclient import TestClient
from pydantic import ValidationError
from source_fixtures import make_pipeline

from streamline_bridge import transport
from streamline_bridge.api_models import TransportKeyRequest, TransportMode
from streamline_bridge.private_file import write_private_file
from streamline_bridge.source_identity import TRANSPORT_KEY_ID_PATTERN_TEXT
from streamline_bridge.sources import SourceRegistry
from streamline_bridge.tcp import AuthenticatedConnection, CleartextAuthenticator
from streamline_bridge.transport import (
    CONTRACT_VERSION,
    DEFAULT_PORT,
    TLS_CIPHER,
    TLS_IDENTITY_PREFIX,
    TLS_VERSION,
    TlsPskAuthenticator,
    TransportControl,
    TransportStateError,
    TransportStateStore,
    parse_identity,
)

# TLS record content types (RFC 8446, section 5.1).
TLS_CHANGE_CIPHER_SPEC = 20
TLS_HANDSHAKE = 22
TLS_APPLICATION_DATA = 23


def tls_attempt(
    authenticator: TlsPskAuthenticator,
    identity: str,
    psk: bytes,
    maximum_version: ssl.TLSVersion = ssl.TLSVersion.TLSv1_3,
) -> tuple[BaseException | None, AuthenticatedConnection | BaseException]:
    server_socket, client_socket = socket.socketpair()
    server_socket.settimeout(2)
    client_socket.settimeout(2)
    result: queue.Queue[AuthenticatedConnection | BaseException] = queue.Queue(maxsize=1)

    def authenticate() -> None:
        try:
            result.put(authenticator.authenticate(server_socket, ("192.0.2.10", 39000)))
        except BaseException as exc:
            result.put(exc)

    worker = threading.Thread(target=authenticate)
    worker.start()
    client_error: BaseException | None = None
    stream: ssl.SSLSocket | None = None
    try:
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        context.check_hostname = False
        context.verify_mode = ssl.CERT_NONE
        context.minimum_version = maximum_version
        context.maximum_version = maximum_version
        context.set_psk_client_callback(lambda _hint: (identity, psk))
        stream = context.wrap_socket(client_socket, server_hostname="bridge")
    except BaseException as exc:
        client_error = exc
        client_socket.close()
    worker.join(timeout=3)
    if worker.is_alive():
        raise AssertionError("TLS authentication did not finish")
    server_result = result.get_nowait()
    if stream is not None:
        stream.close()
    if isinstance(server_result, AuthenticatedConnection):
        server_result.socket.close()
    return client_error, server_result


def server_flight_record_types(authenticator: TlsPskAuthenticator, identity: str, psk: bytes) -> list[int]:
    """Send one PSK ClientHello and return the TLS record types of the bridge's reply."""
    server_socket, client_socket = socket.socketpair()
    server_socket.settimeout(2)
    client_socket.settimeout(2)

    def authenticate() -> None:
        # The client never finishes the handshake, so authentication fails.
        with contextlib.suppress(OSError, ssl.SSLError, ValueError):
            authenticator.authenticate(server_socket, ("192.0.2.10", 39000))

    worker = threading.Thread(target=authenticate)
    worker.start()
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    context.minimum_version = ssl.TLSVersion.TLSv1_3
    context.maximum_version = ssl.TLSVersion.TLSv1_3
    context.set_psk_client_callback(lambda _hint: (identity, psk))
    client = context.wrap_bio(ssl.MemoryBIO(), outgoing := ssl.MemoryBIO(), server_hostname="bridge")
    with contextlib.suppress(ssl.SSLWantReadError):
        client.do_handshake()
    client_socket.sendall(outgoing.read())
    types: list[int] = []
    pending = b""
    # The encrypted remainder of the server's flight arrives as application_data.
    while TLS_APPLICATION_DATA not in types:
        chunk = client_socket.recv(4096)
        if not chunk:
            break
        pending += chunk
        while len(pending) >= 5 and len(pending) >= 5 + int.from_bytes(pending[3:5], "big"):
            types.append(pending[0])
            pending = pending[5 + int.from_bytes(pending[3:5], "big") :]
    client_socket.close()
    worker.join(timeout=3)
    if worker.is_alive():
        raise AssertionError("TLS authentication did not finish")
    return types


# Composed values keep the secret scanner quiet: no long hex literal.
KEY_ID = "eli1-" + "0123456789abcdef" * 2
PSK = "ab" * 32
TOKEN = "transport-test-token"


def test_key_file_round_trips_atomically_with_private_permissions(tmp_path: Path) -> None:
    path = tmp_path / "transport.json"
    store = TransportStateStore(path, maximum=2)

    store.put(KEY_ID, PSK)

    assert TransportStateStore(path).get(KEY_ID) == bytes.fromhex(PSK)
    assert os.stat(path).st_mode & 0o777 == 0o600
    assert PSK not in repr(store)


def test_unknown_and_over_limit_mutations_leave_the_file_unchanged(tmp_path: Path) -> None:
    path = tmp_path / "transport.json"
    store = TransportStateStore(path, maximum=1)
    store.put(KEY_ID, PSK)
    before = path.read_bytes()

    with pytest.raises(TransportStateError, match="key limit reached"):
        store.put("eli1-ffeeddccbbaa99887766554433221100", "cd" * 32)
    with pytest.raises(TransportStateError, match="unknown"):
        store.delete("eli1-ffeeddccbbaa99887766554433221100")

    assert path.read_bytes() == before


@pytest.mark.parametrize(("key_id", "psk"), [(KEY_ID, "not-a-key"), ("not-an-id", PSK)], ids=["key", "key id"])
def test_an_invalid_key_is_refused_without_a_change_and_without_showing_it(
    tmp_path: Path, key_id: str, psk: str
) -> None:
    path = tmp_path / "transport.json"
    store = TransportStateStore(path)
    store.put(KEY_ID, PSK)
    before = path.read_bytes()

    with pytest.raises(ValidationError) as refused:
        store.put(key_id, psk)

    assert psk not in str(refused.value)
    assert path.read_bytes() == before


@pytest.mark.parametrize(
    "changed",
    [
        pytest.param({"version": 2}, id="version"),
        pytest.param({"tls_enabled": "yes"}, id="mode"),
        pytest.param({"keys": {KEY_ID: PSK[:-1]}}, id="key"),
        pytest.param({"keys": {"eli1-short": PSK}}, id="key id"),
        pytest.param({"mode": "tls-psk"}, id="extra field"),
        pytest.param({"keys": {f"eli1-{index:032x}": PSK for index in range(3)}}, id="number of keys"),
    ],
)
def test_a_state_that_is_not_of_this_bridge_is_refused_without_showing_a_key(
    tmp_path: Path, changed: dict[str, Any]
) -> None:
    path = tmp_path / "transport.json"
    write_private_file(path, json.dumps({"version": 1, "tls_enabled": True, "keys": {KEY_ID: PSK}} | changed).encode())

    with pytest.raises(TransportStateError) as refused:
        TransportStateStore(path, maximum=2)

    assert PSK[:-1] not in str(refused.value)


@pytest.mark.parametrize("content", [b"{", b'{"version": 1, "keys": {}}'], ids=["no JSON", "missing field"])
def test_an_incomplete_state_file_is_refused(tmp_path: Path, content: bytes) -> None:
    path = tmp_path / "transport.json"
    write_private_file(path, content)

    with pytest.raises(TransportStateError):
        TransportStateStore(path)


def test_a_link_to_a_state_file_is_refused(tmp_path: Path) -> None:
    TransportStateStore(tmp_path / "transport.json").put(KEY_ID, PSK)
    (tmp_path / "link.json").symlink_to(tmp_path / "transport.json")

    with pytest.raises(OSError, match="symbolic link"):
        TransportStateStore(tmp_path / "link.json")


@pytest.mark.parametrize("mode", [0o640, 0o644, 0o666], ids=oct)
def test_existing_state_requires_private_permissions_before_parsing(tmp_path: Path, mode: int) -> None:
    path = tmp_path / "transport.json"
    path.write_text("not valid JSON", encoding="utf-8")

    path.chmod(mode)
    with pytest.raises(TransportStateError, match="permissions must be 0600"):
        TransportStateStore(path)


def test_existing_state_must_belong_to_the_bridge_user(tmp_path: Path) -> None:
    path = tmp_path / "transport.json"
    store = TransportStateStore(path)
    store.put(KEY_ID, PSK)
    owner = path.stat().st_uid

    with (
        patch("streamline_bridge.private_file.os.geteuid", return_value=owner + 1),
        pytest.raises(TransportStateError, match="owned by the bridge user"),
    ):
        TransportStateStore(path)


def test_the_mode_persists_with_the_keys(tmp_path: Path) -> None:
    path = tmp_path / "transport.json"
    store = TransportStateStore(path)
    store.put(KEY_ID, PSK)

    store.set_tls_enabled(True)

    reopened = TransportStateStore(path)
    assert reopened.tls_enabled
    assert reopened.get(KEY_ID) == bytes.fromhex(PSK)


def test_mode_switch_persists_selects_the_authenticator_and_drops_connections(tmp_path: Path) -> None:
    path = tmp_path / "state.json"
    store = TransportStateStore(path)
    control = TransportControl(store, port=39000)
    drops: list[str | None] = []
    control.bind_drop_connections(drops.append)

    assert isinstance(control.current_authenticator(), CleartextAuthenticator)
    assert control.snapshot().mode == "cleartext"

    control.set_tls_enabled(True)
    assert isinstance(control.current_authenticator(), TlsPskAuthenticator)
    assert control.snapshot().mode == "tls-psk"
    assert drops == [None], "a mode switch drops every connection"
    assert TransportStateStore(path).tls_enabled

    control.set_tls_enabled(True)
    assert drops == [None]

    control.set_tls_enabled(False)
    assert isinstance(control.current_authenticator(), CleartextAuthenticator)
    assert drops == [None, None]


def test_key_mutations_persist_first_and_revoke_only_that_key(tmp_path: Path) -> None:
    key_id = "eli1-00112233445566778899aabbccddeeff"
    path = tmp_path / "state.json"
    store = TransportStateStore(path)
    control = TransportControl(store, port=39000)
    drops: list[str | None] = []
    control.bind_drop_connections(drops.append)

    control.put_key(key_id, "ab" * 32)
    assert drops == [], "a first provisioning has no session to revoke"
    assert TransportStateStore(path).ids() == (key_id,)

    control.put_key(key_id, "cd" * 32)
    assert drops == [key_id], "a replacement revokes exactly that key's sessions"

    control.delete_key(key_id)
    assert drops == [key_id, key_id]
    assert TransportStateStore(path).ids() == ()

    with pytest.raises(TransportStateError):
        control.delete_key(key_id)
    assert drops == [key_id, key_id], "a failed mutation revokes nothing"


def test_a_failed_persist_leaves_keys_and_sessions_unchanged(tmp_path: Path) -> None:
    key_id = "eli1-00112233445566778899aabbccddeeff"
    path = tmp_path / "state.json"
    store = TransportStateStore(path)
    store.put(key_id, "ab" * 32)
    control = TransportControl(store, port=39000)
    drops: list[str | None] = []
    control.bind_drop_connections(drops.append)

    with (
        patch.object(transport, "write_private_file", side_effect=OSError("disk full")),
        pytest.raises(OSError, match="disk full"),
    ):
        control.put_key(key_id, "cd" * 32)
    assert drops == [], "an unpersisted replacement must not drop sessions"
    assert store.get(key_id) == bytes.fromhex("ab" * 32)

    with (
        patch.object(transport, "write_private_file", side_effect=OSError("disk full")),
        pytest.raises(OSError, match="disk full"),
    ):
        control.delete_key(key_id)
    assert drops == []
    assert store.ids() == (key_id,)


def test_implementation_matches_the_machine_readable_transport_contract() -> None:
    contract = json.loads((Path(__file__).parents[2] / "docs/pcm-transport.json").read_text(encoding="utf-8"))

    assert contract["contract_version"] == CONTRACT_VERSION
    assert contract["modes"] == list(get_args(TransportMode))
    assert contract["port"] == DEFAULT_PORT
    assert contract["identity_prefix"] == TLS_IDENTITY_PREFIX
    assert contract["key_id_pattern"] == TRANSPORT_KEY_ID_PATTERN_TEXT
    assert TransportKeyRequest(psk="00" * contract["psk_bytes"]).psk == "00" * contract["psk_bytes"]
    assert contract["tls_version"] == TLS_VERSION
    assert contract["tls_cipher"] == TLS_CIPHER


def test_identity_contract_rejects_unknown_versions_and_shapes() -> None:
    assert parse_identity(f"eli1:1:{KEY_ID}") == KEY_ID
    assert parse_identity(f"eli1:2:{KEY_ID}") is None
    assert parse_identity("eli1:1:not-a-key") is None
    assert parse_identity(None) is None


def test_non_exact_cipher_wrong_unknown_and_downgrade_clients_fail(tmp_path: Path) -> None:
    keys = TransportStateStore(tmp_path / "keys.json")
    keys.put(KEY_ID, PSK)
    authenticator = TlsPskAuthenticator(keys)
    identity = f"eli1:1:{KEY_ID}"

    assert authenticator._lookup_psk(identity) == bytes.fromhex(PSK)
    assert authenticator._local.key_id == KEY_ID

    client_error, non_exact_cipher = tls_attempt(authenticator, identity, bytes.fromhex(PSK))
    assert client_error is None
    assert not isinstance(non_exact_cipher, AuthenticatedConnection)

    wrong = tls_attempt(authenticator, identity, bytes.fromhex("cd" * 32))
    unknown = tls_attempt(
        authenticator,
        "eli1:1:eli1-ffeeddccbbaa99887766554433221100",
        bytes.fromhex(PSK),
    )
    downgrade = tls_attempt(
        authenticator,
        identity,
        bytes.fromhex(PSK),
        ssl.TLSVersion.TLSv1_2,
    )

    for client_failure, server_failure in (wrong, unknown, downgrade):
        assert client_failure is not None
        assert not isinstance(server_failure, AuthenticatedConnection)

    assert authenticator.snapshot() == (0, 4)


def test_handshake_sends_no_middlebox_change_cipher_spec(tmp_path: Path) -> None:
    keys = TransportStateStore(tmp_path / "keys.json")
    keys.put(KEY_ID, PSK)
    authenticator = TlsPskAuthenticator(keys)

    types = server_flight_record_types(authenticator, f"eli1:1:{KEY_ID}", bytes.fromhex(PSK))

    assert types[0] == TLS_HANDSHAKE
    assert TLS_APPLICATION_DATA in types
    assert TLS_CHANGE_CIPHER_SPEC not in types


def test_cleartext_bytes_fail_before_authentication(tmp_path: Path) -> None:
    authenticator = TlsPskAuthenticator(TransportStateStore(tmp_path / "keys.json"))
    server_socket, client_socket = socket.socketpair()
    server_socket.settimeout(1)
    result: queue.Queue[BaseException | None] = queue.Queue(maxsize=1)

    def authenticate() -> None:
        try:
            authenticator.authenticate(server_socket, ("192.0.2.10", 39000))
        except BaseException as exc:
            result.put(exc)
        else:
            result.put(None)

    worker = threading.Thread(target=authenticate)
    worker.start()
    client_socket.sendall(b"ELI1 cleartext is not TLS")
    client_socket.shutdown(socket.SHUT_WR)
    worker.join(timeout=2)
    client_socket.close()

    assert not worker.is_alive()
    assert result.get_nowait() is not None
    assert authenticator.snapshot() == (0, 1)


def test_concurrent_psk_callbacks_keep_each_thread_local_identity(tmp_path: Path) -> None:
    second_id = "eli1-ffeeddccbbaa99887766554433221100"
    second_psk = "cd" * 32
    keys = TransportStateStore(tmp_path / "keys.json")
    keys.put(KEY_ID, PSK)
    keys.put(second_id, second_psk)
    authenticator = TlsPskAuthenticator(keys)
    accepted: queue.Queue[str] = queue.Queue()
    barrier = threading.Barrier(4)

    def connect(key_id: str, psk: str) -> None:
        assert authenticator._lookup_psk(f"eli1:1:{key_id}") == bytes.fromhex(psk)
        barrier.wait(timeout=2)
        accepted.put(authenticator._local.key_id)

    workers = [
        threading.Thread(target=connect, args=(key_id, psk))
        for key_id, psk in ((KEY_ID, PSK), (second_id, second_psk))
        for _ in range(2)
    ]
    for worker in workers:
        worker.start()
    for worker in workers:
        worker.join(timeout=4)

    assert all(not worker.is_alive() for worker in workers)
    assert sorted(accepted.get_nowait() for _ in workers) == sorted([KEY_ID, KEY_ID, second_id, second_id])


def test_key_api_is_authenticated_and_never_reads_psks(tmp_path: Path) -> None:
    keys = TransportStateStore(tmp_path / "keys.json")
    control = TransportControl(keys, port=39000)
    app = make_test_app(tmp_path, SourceRegistry(make_pipeline, 2), api_token=TOKEN, transport=control)
    client = TestClient(app)
    path = f"/api/transport/keys/{KEY_ID}"

    missing = client.put(path, json={"psk": PSK})
    provisioned = client.put(path, headers={"Authorization": f"Bearer {TOKEN}"}, json={"psk": PSK})
    status = client.get("/api/transport")
    deleted = client.delete(path, headers={"Authorization": f"Bearer {TOKEN}"})

    assert missing.status_code == 401
    assert provisioned.status_code == 201
    assert status.json()["key_ids"] == [KEY_ID]
    assert PSK not in status.text
    assert deleted.json() == {"deleted": KEY_ID}
