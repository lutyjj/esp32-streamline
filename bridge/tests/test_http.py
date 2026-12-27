import json
from collections.abc import Callable
from typing import TYPE_CHECKING

import pytest
from bridge_app import make_test_app
from fastapi.testclient import TestClient

from streamline_bridge import api_models
from streamline_bridge.api_models import SendspinPairingToken, SendspinSnapshot, SendspinSourceSnapshot
from streamline_bridge.protocol import DEFAULT_FORMAT
from streamline_bridge.transport import TransportStateStore

if TYPE_CHECKING:
    from pathlib import Path

    from source_fixtures import Connect

    from streamline_bridge.recording import RecordingService
    from streamline_bridge.sources import Source, SourceRegistry

type MakeClient = Callable[..., TestClient]

TOKEN = "bridge-api-test-token"
HEADERS = {"Authorization": f"Bearer {TOKEN}"}


@pytest.fixture
def make_client(tmp_path: Path, sources: SourceRegistry) -> MakeClient:
    """Build an app on an empty data directory. The options are those of `make_test_app`."""
    return lambda **options: TestClient(make_test_app(tmp_path, sources, **options))


@pytest.fixture
def client(make_client: MakeClient) -> TestClient:
    return make_client()


def test_health_status_and_errors_have_stable_contracts(client: TestClient) -> None:
    health = client.get("/api/health")
    status = client.get("/api/status")
    malformed = client.get("/streamline.wav?source=bridge.local")
    missing = client.get("/streamline.wav?source=192.0.2.10")

    assert (health.status_code, health.text) == (200, "ok\n")
    assert status.json()["bridge_version"] == "test"
    assert not status.json()["api_token_configured"]
    assert status.json()["sources"] == {}
    assert status.json()["transport"] == {
        "mode": "cleartext",
        "port": 39000,
        "key_ids": [],
        "auth_successes": 0,
        "auth_failures": 0,
    }
    assert malformed.status_code == 400
    assert "IPv4" in malformed.json()["error"]
    assert missing.status_code == 404
    assert "unknown source" in missing.json()["error"]


def test_health_fails_when_the_required_pcm_listener_is_unavailable(make_client: MakeClient) -> None:
    client = make_client(healthy=lambda: False)

    response = client.get("/api/health")

    assert (response.status_code, response.text) == (503, "unhealthy\n")


def test_status_exposes_validated_per_source_audio_levels(
    connect: Connect, sources: SourceRegistry, client: TestClient
) -> None:
    source = connect(sources, "192.0.2.10").source
    source.pipeline.ingest(1, bytes.fromhex("10270000f0d80080"))

    response = client.get("/api/status")

    assert response.status_code == 200
    assert response.json()["sources"]["192.0.2.10"]["levels"] == {
        "peak_left": 10000,
        "peak_right": 32768,
        "rms_left": 10000,
        "rms_right": 23170,
    }


def test_every_published_example_satisfies_its_model(client: TestClient, subtests: pytest.Subtests) -> None:
    schemas = client.get("/api/openapi.json").json()["components"]["schemas"]
    published = {name: schema["examples"] for name, schema in schemas.items() if "examples" in schema}

    assert set(published) == {"BridgeStatus", "RecordingCapabilities", "RecordingList"}
    for name, examples in published.items():
        with subtests.test(schema=name):
            getattr(api_models, name).model_validate(examples[0])


def test_openapi_is_generated_from_runtime_routes_and_auth(client: TestClient) -> None:
    document = client.get("/api/openapi.json").json()

    assert document["info"]["title"] == "StreamLine bridge API"
    assert document["paths"]["/api/status"]["get"]["operationId"] == "get_status"
    assert document["paths"]["/api/recordings"]["post"]["operationId"] == "start_recording"
    assert document["paths"]["/api/transport/keys/{key_id}"]["put"]["operationId"] == "set_transport_key"
    assert document["paths"]["/api/unlock"]["post"]["operationId"] == "unlock_bridge"
    assert document["paths"]["/api/transport/mode"]["put"]["operationId"] == "set_transport_mode"
    assert document["paths"]["/api/transport/mode"]["put"]["security"] == [{"bearer_auth": []}]
    assert document["paths"]["/api/recordings"]["get"]["security"] == [{"bearer_auth": []}]
    assert document["paths"]["/api/recordings/{recording_id}/file"]["get"]["security"] == [
        {"bearer_auth": []},
        {"recording_ticket": []},
    ]
    assert "security" not in document["paths"]["/api/recordings/capabilities"]["get"]
    validation_responses = document["paths"]["/api/recordings"]["post"]["responses"]
    assert "400" in validation_responses
    assert "422" not in validation_responses
    source_alternatives = [
        {"type": "string", "format": "ipv4"},
        {"type": "string", "pattern": r"^eli1-[0-9a-f]{32}$"},
    ]
    source_identity = {
        "oneOf": source_alternatives,
        "title": "Source",
    }
    assert document["components"]["schemas"]["StartRecordingRequest"]["properties"]["source"] == source_identity
    assert document["components"]["schemas"]["RecordingSnapshot"]["properties"]["source"] == {
        "oneOf": [*source_alternatives, {"type": "string", "const": "unknown"}],
        "title": "Source",
    }
    assert document["paths"]["/streamline.wav"]["get"]["parameters"][0]["schema"] == {
        "anyOf": [{"oneOf": source_alternatives}, {"type": "null"}],
        "title": "Source",
    }
    expected_responses = {
        ("/api/status", "get"): {"200"},
        ("/api/health", "get"): {"200", "503"},
        ("/api/transport", "get"): {"200"},
        ("/api/unlock", "post"): {"200", "401", "503"},
        ("/api/transport/mode", "put"): {"200", "400", "401", "413", "503"},
        ("/api/transport/keys/{key_id}", "put"): {"201", "400", "401", "409", "413", "503"},
        ("/api/transport/keys/{key_id}", "delete"): {"200", "400", "401", "404", "503"},
        ("/api/sendspin", "get"): {"200"},
        ("/api/sendspin/sources/{source}/pairing-token", "post"): {"201", "400", "401", "404", "503"},
        ("/streamline.wav", "get"): {"200", "400", "404", "409"},
        ("/api/recordings/capabilities", "get"): {"200"},
        ("/api/recordings", "get"): {"200", "401", "503"},
        ("/api/recordings", "post"): {"201", "400", "401", "404", "409", "413", "503", "507"},
        ("/api/recordings/{recording_id}/stop", "post"): {"200", "400", "401", "409", "503"},
        ("/api/recordings/{recording_id}/download-ticket", "post"): {
            "201",
            "400",
            "401",
            "404",
            "503",
        },
        ("/api/recordings/{recording_id}/file", "get"): {"200", "400", "401", "404", "503"},
        ("/api/recordings/{recording_id}", "delete"): {"200", "400", "401", "404", "409", "503"},
    }
    actual_responses = {
        (path, method): set(operation["responses"])
        for path, path_item in document["paths"].items()
        for method, operation in path_item.items()
    }
    assert actual_responses == expected_responses


def test_public_player_address_is_available_without_console_credentials(make_client: MakeClient) -> None:
    client = make_client(api_token="a" * 16, public_url="http://192.0.2.20:8099")
    response = client.get("/api/status", headers={"X-Ingress-Path": "/api/hassio_ingress/session"})
    assert response.status_code == 200
    assert response.json()["public_url"] == "http://192.0.2.20:8099"


def test_console_is_served_at_the_root_under_a_nonce_policy(client: TestClient) -> None:
    root = client.get("/", headers={"X-Ingress-Path": "/api/hassio_ingress/abc-1_2"})

    assert "StreamLine bridge" in root.text
    assert client.get("/recordings").status_code == 404
    csp = root.headers["Content-Security-Policy"]
    assert "unsafe-inline" not in csp
    assert "font-src data:;" in csp
    nonce = csp.split("script-src 'nonce-", 1)[1].split("'", 1)[0]
    assert f'<script nonce="{nonce}"' in root.text


def test_unlock_accepts_case_insensitive_bearer_scheme_and_rejects_bad_credentials(make_client: MakeClient) -> None:
    client = make_client(api_token=TOKEN)

    accepted = [
        client.post("/api/unlock", headers={"Authorization": f"{scheme} {TOKEN}"})
        for scheme in ("Bearer", "bearer", "BEARER")
    ]
    wrong = client.post("/api/unlock", headers={"Authorization": "Bearer wrong"})
    wrong_scheme = client.post("/api/unlock", headers={"Authorization": f"Basic {TOKEN}"})
    missing = client.post("/api/unlock")

    assert [(response.status_code, response.json()) for response in accepted] == [(200, {"ok": True})] * 3
    assert wrong.status_code == 401
    assert wrong_scheme.status_code == 401
    assert missing.status_code == 401


def test_an_unset_token_names_the_fix_instead_of_rejecting_the_credential(make_client: MakeClient) -> None:
    client = make_client()

    response = client.post("/api/unlock", headers={"Authorization": "Bearer anything"})

    assert response.status_code == 503
    assert "api_token" in response.json()["error"]


def test_mode_endpoint_switches_and_persists_the_listener_mode(make_client: MakeClient, tmp_path: Path) -> None:
    client = make_client(api_token=TOKEN)
    headers = {"Authorization": f"Bearer {TOKEN}"}

    denied = client.put("/api/transport/mode", json={"mode": "tls-psk"})
    enabled = client.put("/api/transport/mode", headers=headers, json={"mode": "tls-psk"})
    status = client.get("/api/transport")

    assert denied.status_code == 401
    assert enabled.status_code == 200
    assert enabled.json()["mode"] == "tls-psk"
    assert status.json()["mode"] == "tls-psk"
    assert TransportStateStore(tmp_path / "transport.json").tls_enabled


class FakeSendspin:
    def __init__(self) -> None:
        self.tokens: list[str] = []

    def snapshot(self) -> SendspinSnapshot:
        return SendspinSnapshot(
            enabled=True,
            server_url="ws://192.0.2.30:8927/sendspin",
            sources=[
                SendspinSourceSnapshot(
                    source="192.0.2.10",
                    client_id="client-a",
                    name="StreamLine 192.0.2.10",
                    connection="connected",
                    paired=True,
                    input_enabled=True,
                    streaming=False,
                    signal="present",
                )
            ],
        )

    def create_pairing_token(self, source: str) -> SendspinPairingToken:
        if source == "192.0.2.12":
            raise TimeoutError
        if source != "192.0.2.10":
            raise LookupError(f"source {source} is not published to Music Assistant")
        self.tokens.append(source)
        return SendspinPairingToken(source=source, client_id="client-a", token="SP:0TOKEN")


def test_disabled_publishing_reports_itself_and_refuses_pairing(make_client: MakeClient) -> None:
    client = make_client(api_token=TOKEN)

    snapshot = client.get("/api/sendspin")
    status = client.get("/api/status")
    pairing = client.post(
        "/api/sendspin/sources/192.0.2.10/pairing-token", headers={"Authorization": f"Bearer {TOKEN}"}
    )

    assert snapshot.json() == {"enabled": False, "server_url": "", "sources": []}
    assert status.json()["sendspin"] == snapshot.json()
    assert pairing.status_code == 503
    assert "sendspin_server_url" in pairing.json()["error"]


@pytest.mark.parametrize(
    ("method", "path", "content", "status", "field"),
    [
        ("GET", "/streamline.wav?source=bridge.local", None, 400, "source"),
        ("GET", "/streamline.wav?source=192.0.2.11", None, 404, "source"),
        ("DELETE", "/api/transport/keys/eli1-short", None, 400, "key_id"),
        ("DELETE", f"/api/transport/keys/eli1-{'12' * 16}", None, 404, "key_id"),
        ("POST", "/api/sendspin/sources/bridge.local/pairing-token", None, 400, "source"),
        ("POST", "/api/sendspin/sources/192.0.2.11/pairing-token", None, 404, "source"),
        ("DELETE", "/api/recordings/side%20a", None, 400, "recording_id"),
        ("DELETE", "/api/recordings/side-a", None, 404, "recording_id"),
        ("PUT", "/api/transport/mode", '{"mode": "tls"}', 400, "mode"),
        ("PUT", "/api/transport/mode", '{"mode": ', 400, None),
    ],
)
def test_a_refusal_names_the_field_at_fault(
    method: str, path: str, content: str | None, status: int, field: str | None, make_client: MakeClient
) -> None:
    client = make_client(api_token=TOKEN, sendspin=FakeSendspin())

    refused = client.request(
        method, path, headers={"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"}, content=content
    )

    assert refused.status_code == status
    assert refused.json()["field"] == field


def test_pairing_token_is_an_authenticated_mutation_for_a_published_source(make_client: MakeClient) -> None:
    sendspin = FakeSendspin()
    client = make_client(api_token=TOKEN, sendspin=sendspin)
    headers = {"Authorization": f"Bearer {TOKEN}"}

    denied = client.post("/api/sendspin/sources/192.0.2.10/pairing-token")
    created = client.post("/api/sendspin/sources/192.0.2.10/pairing-token", headers=headers)
    unknown = client.post("/api/sendspin/sources/192.0.2.11/pairing-token", headers=headers)
    invalid = client.post("/api/sendspin/sources/not-a-source/pairing-token", headers=headers)

    assert denied.status_code == 401
    assert created.status_code == 201
    assert created.json() == {"source": "192.0.2.10", "client_id": "client-a", "token": "SP:0TOKEN"}
    assert unknown.status_code == 404
    assert invalid.status_code == 400
    assert sendspin.tokens == ["192.0.2.10"]
    assert "token" not in str(client.get("/api/sendspin").json())


def test_a_pairing_token_timeout_asks_for_a_new_token(make_client: MakeClient) -> None:
    client = make_client(api_token=TOKEN, sendspin=FakeSendspin())

    response = client.post(
        "/api/sendspin/sources/192.0.2.12/pairing-token", headers={"Authorization": f"Bearer {TOKEN}"}
    )

    assert response.status_code == 503
    assert "Create a new pairing token" in response.json()["error"]


@pytest.fixture
def recorder(make_client: MakeClient, recordings: RecordingService) -> TestClient:
    return make_client(recordings=recordings, api_token=TOKEN)


def test_recording_api_requires_bearer_authentication(recorder: TestClient) -> None:
    missing = recorder.get("/api/recordings")
    wrong = recorder.get("/api/recordings", headers={"Authorization": "Bearer wrong"})

    assert missing.status_code == 401
    assert wrong.status_code == 401
    assert missing.json() == {"error": "Enter the bridge API token configured on this bridge.", "field": None}
    assert "Bearer" in missing.headers["WWW-Authenticate"]


def test_api_records_downloads_and_deletes_end_to_end(recorder: TestClient, source: Source) -> None:
    started = recorder.post(
        "/api/recordings",
        headers=HEADERS,
        json={"source": "192.0.2.10", "title": "Rare album"},
    )
    recording_id = started.json()["recording"]["id"]
    source.pipeline.ingest(4, bytes(DEFAULT_FORMAT.payload_bytes))
    stopped = recorder.post(f"/api/recordings/{recording_id}/stop", headers=HEADERS)
    listed = recorder.get("/api/recordings", headers=HEADERS)
    ticket = recorder.post(f"/api/recordings/{recording_id}/download-ticket", headers=HEADERS)
    download = recorder.get(ticket.json()["url"])
    reused = recorder.get(ticket.json()["url"])
    deleted = recorder.delete(f"/api/recordings/{recording_id}", headers=HEADERS)

    assert started.status_code == 201
    assert stopped.json()["recording"]["state"] == "complete"
    assert len(listed.json()["saved"]) == 1
    assert ticket.status_code == 201
    assert download.content[:4] == b"RIFF"
    assert reused.status_code == 401
    assert deleted.json() == {"deleted": recording_id}


def test_recording_download_accepts_bearer_or_ticket_and_rejects_neither(recorder: TestClient, source: Source) -> None:
    started = recorder.post(
        "/api/recordings",
        headers=HEADERS,
        json={"source": "192.0.2.10", "title": "Download alternatives"},
    )
    recording_id = started.json()["recording"]["id"]
    source.pipeline.ingest(4, bytes(DEFAULT_FORMAT.payload_bytes))
    recorder.post(f"/api/recordings/{recording_id}/stop", headers=HEADERS)
    ticket = recorder.post(f"/api/recordings/{recording_id}/download-ticket", headers=HEADERS).json()["url"]

    bearer_only = recorder.get(f"/api/recordings/{recording_id}/file", headers=HEADERS)
    ticket_only = recorder.get(ticket)
    ticket_with_bad_bearer = recorder.post(f"/api/recordings/{recording_id}/download-ticket", headers=HEADERS).json()[
        "url"
    ]
    ticket_alternative = recorder.get(
        ticket_with_bad_bearer,
        headers={"Authorization": "Bearer wrong"},
    )
    missing = recorder.get(f"/api/recordings/{recording_id}/file")
    invalid = recorder.get(
        f"/api/recordings/{recording_id}/file?ticket=invalid",
        headers={"Authorization": "Bearer wrong"},
    )

    assert bearer_only.content[:4] == b"RIFF"
    assert ticket_only.content[:4] == b"RIFF"
    assert ticket_alternative.content[:4] == b"RIFF"
    assert missing.status_code == 401
    assert invalid.status_code == 401
    assert "Bearer" in missing.headers["WWW-Authenticate"]


def test_tls_source_recording_lists_downloads_and_deletes_by_key_identity(
    connect: Connect, sources: SourceRegistry, recorder: TestClient
) -> None:
    key_id = "eli1-00112233445566778899aabbccddeeff"
    source = connect(sources, key_id, peer_ip="192.0.2.20", transport="tls-psk").source
    started = recorder.post(
        "/api/recordings",
        headers=HEADERS,
        json={"source": key_id, "title": "Encrypted source"},
    )
    recording_id = started.json()["recording"]["id"]
    source.pipeline.ingest(1, bytes(DEFAULT_FORMAT.payload_bytes))
    recorder.post(f"/api/recordings/{recording_id}/stop", headers=HEADERS)

    listed = recorder.get("/api/recordings", headers=HEADERS)
    downloaded = recorder.get(f"/api/recordings/{recording_id}/file", headers=HEADERS)
    deleted = recorder.delete(f"/api/recordings/{recording_id}", headers=HEADERS)

    assert started.status_code == 201
    assert listed.json()["saved"][0]["source"] == key_id
    assert downloaded.content[:4] == b"RIFF"
    assert deleted.json() == {"deleted": recording_id}


def test_invalid_and_oversized_requests_name_the_problem(recorder: TestClient) -> None:
    missing = recorder.post("/api/recordings", headers=HEADERS, json={"title": "Album"})
    unknown = recorder.post(
        "/api/recordings",
        headers=HEADERS,
        json={"source": "192.0.2.11", "title": "Album"},
    )
    oversized = recorder.post(
        "/api/recordings",
        headers={**HEADERS, "Content-Type": "application/json"},
        content=json.dumps({"source": "192.0.2.10", "title": "x" * 5000}),
    )

    blank = recorder.post(
        "/api/recordings",
        headers=HEADERS,
        json={"source": "192.0.2.10", "title": "   "},
    )

    assert missing.status_code == 400
    assert missing.json()["field"] == "source"
    assert unknown.status_code == 404
    assert "unknown source" in unknown.json()["error"]
    assert unknown.json()["field"] == "source"
    assert blank.status_code == 400
    assert blank.json()["field"] == "title"
    assert oversized.status_code == 413
