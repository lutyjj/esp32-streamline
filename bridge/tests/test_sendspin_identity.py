from typing import TYPE_CHECKING

import pytest
from aiosendspin.noise.keys import generate_psk, psk_id_for
from aiosendspin.noise.trust_store import PairingPsk

from streamline_bridge.sendspin.identity import IDENTITY_FILE, PAIRING_FILE, SendspinIdentityStore, SendspinStateError

if TYPE_CHECKING:
    from pathlib import Path


def test_each_source_keeps_its_own_identity_across_store_instances(tmp_path: Path) -> None:
    first = SendspinIdentityStore(tmp_path)
    address = first.identity("192.0.2.10").peer_id
    key = first.identity("eli1-" + "0" * 32).peer_id

    reopened = SendspinIdentityStore(tmp_path)

    assert reopened.identity("192.0.2.10").peer_id == address
    assert reopened.identity("eli1-" + "0" * 32).peer_id == key
    assert address != key
    assert (tmp_path / "192.0.2.10" / IDENTITY_FILE).stat().st_mode & 0o777 == 0o600


def test_rejects_identity_files_it_must_not_trust(tmp_path: Path) -> None:
    store = SendspinIdentityStore(tmp_path)
    path = tmp_path / "192.0.2.10" / IDENTITY_FILE
    store.identity("192.0.2.10")

    path.chmod(0o640)
    with pytest.raises(SendspinStateError, match="permissions must be 0600"):
        store.identity("192.0.2.10")
    path.write_bytes(b"short")
    path.chmod(0o600)
    with pytest.raises(SendspinStateError, match="X25519"):
        store.identity("192.0.2.10")


def test_rejects_a_source_that_is_not_a_canonical_identity(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="source must be"):
        SendspinIdentityStore(tmp_path).identity("../escape")


async def test_pairing_store_persists_the_pairing_secret(tmp_path: Path) -> None:
    psk = generate_psk()
    store = await SendspinIdentityStore(tmp_path).pairing_store("192.0.2.10")
    await store.set_pairing_psk(PairingPsk(psk_id=psk_id_for(psk), psk=psk))

    reopened = await SendspinIdentityStore(tmp_path).pairing_store("192.0.2.10")

    stored = await reopened.pairing_psk()
    assert stored is not None
    assert stored.psk == psk


async def test_rejects_a_corrupt_pairing_store(tmp_path: Path) -> None:
    path = tmp_path / "192.0.2.10" / PAIRING_FILE
    path.parent.mkdir(parents=True)
    path.write_text("[]")

    with pytest.raises(SendspinStateError):
        await SendspinIdentityStore(tmp_path).pairing_store("192.0.2.10")
