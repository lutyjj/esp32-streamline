"""Pydantic models for the bridge HTTP contract."""

from typing import Annotated, Literal

from pydantic import AfterValidator, AwareDatetime, BaseModel, ConfigDict, Field, StringConstraints, WithJsonSchema

from streamline_bridge.source_identity import RECOVERY_SOURCE_ID, TRANSPORT_KEY_ID_PATTERN_TEXT, parse_source_identity


def _source_identity_schema(*, allow_recovery: bool = False) -> dict[str, object]:
    alternatives: list[dict[str, object]] = [
        {"type": "string", "format": "ipv4"},
        {"type": "string", "pattern": TRANSPORT_KEY_ID_PATTERN_TEXT},
    ]
    if allow_recovery:
        alternatives.append({"type": "string", "const": RECOVERY_SOURCE_ID})
    return {"oneOf": alternatives}


def _parse_recoverable_source_identity(value: str) -> str:
    return parse_source_identity(value, allow_recovery=True)


SourceIdentity = Annotated[
    str,
    AfterValidator(parse_source_identity),
    WithJsonSchema(_source_identity_schema()),
]
RecoverableSourceIdentity = Annotated[
    str,
    AfterValidator(_parse_recoverable_source_identity),
    WithJsonSchema(_source_identity_schema(allow_recovery=True)),
]


MAX_TITLE_CHARS = 80
RECORDING_ID_PATTERN = r"^[a-zA-Z0-9-]{1,128}$"

TransportKeyId = Annotated[str, Field(pattern=TRANSPORT_KEY_ID_PATTERN_TEXT)]
TransportPsk = Annotated[str, Field(pattern=r"^[0-9a-f]{64}$")]
RecordingId = Annotated[str, Field(pattern=RECORDING_ID_PATTERN)]
RecordingTitle = Annotated[str, StringConstraints(strip_whitespace=True, min_length=1, max_length=MAX_TITLE_CHARS)]
RecordingState = Literal["waiting-for-audio", "recording", "finalizing", "complete", "interrupted", "empty"]
Signal = Literal["present", "absent"]
TransportMode = Literal["cleartext", "tls-psk"]
Admission = Literal["open", "allowlisted"]
SourceState = Literal["pending", "connected", "http-selected", "allowlisted", "disconnected"]


class ContractModel(BaseModel):
    # A response carries every field, also one that kept its default.
    model_config = ConfigDict(extra="forbid", json_schema_serialization_defaults_required=True)


class ErrorDetail(ContractModel):
    code: str
    message: str
    field: str | None = Field(default=None, description="The request field the bridge refused, when it names one.")


class ErrorResponse(ContractModel):
    error: ErrorDetail


class LevelSnapshot(ContractModel):
    peak_left: int = Field(ge=0, le=32768)
    peak_right: int = Field(ge=0, le=32768)
    rms_left: int = Field(ge=0, le=32768)
    rms_right: int = Field(ge=0, le=32768)


class SourceLifecycle(ContractModel):
    state: SourceState
    dynamic: bool
    admission: Admission
    http_clients: int = Field(ge=0)
    recording_sessions: int = Field(ge=0)
    sendspin_streams: int = Field(ge=0)
    idle_seconds: float = Field(ge=0)
    eviction_idle_seconds: float | None = Field(ge=0)
    peer_ip: str
    transport: TransportMode


class ClientStats(ContractModel):
    """What the fan-out counts for one client."""

    id: int = Field(ge=1)
    remote_addr: str
    path: str
    connected_at: float
    bytes_sent: int = Field(default=0, ge=0)
    chunks_sent: int = Field(default=0, ge=0)
    batches_sent: int = Field(default=0, ge=0)
    last_write_at: float | None = None


class ClientSnapshot(ClientStats):
    queue_depth: int = Field(ge=0)


class FanoutSnapshot(ContractModel):
    clients: int = Field(ge=0)
    client_buffer_chunks: int = Field(ge=1)
    slow_clients: int = Field(ge=0)
    client_streams: list[ClientSnapshot]


class QualitySnapshot(ContractModel):
    window_seconds: Literal[60]
    observed_seconds: float = Field(ge=0, le=60)
    audio_packets: int = Field(ge=0)
    silence_packets: int = Field(ge=0)
    missing_packets: int = Field(ge=0)
    late_packets: int = Field(ge=0)
    underruns: int = Field(ge=0)
    disconnects: int = Field(ge=0)


class ReceiverStats(ContractModel):
    """What playout counts for one source."""

    packets: int = Field(default=0, ge=0)
    missing_packets: int = Field(default=0, ge=0)
    silence_packets: int = Field(default=0, ge=0)
    late: int = Field(default=0, ge=0)
    reordered: int = Field(default=0, ge=0)
    duplicate: int = Field(default=0, ge=0)
    underruns: int = Field(default=0, ge=0)
    overflows: int = Field(default=0, ge=0)
    buffered_packets: int = Field(default=0, ge=0)
    playout_buffer_packets: int = Field(ge=1)
    applied_buffer_packets: int = Field(ge=1)
    min_playout_buffer_packets: int = Field(ge=1)
    max_playout_buffer_packets: int = Field(ge=1)
    buffer_expansion_packets: int = Field(default=0, ge=0)
    buffer_reduction_packets: int = Field(default=0, ge=0)
    max_buffered_packets: int = Field(ge=1)
    max_outage_silence_packets: int = Field(ge=1)
    bytes: int = Field(default=0, ge=0)
    frames: int = Field(default=0, ge=0)
    played_frames: int = Field(default=0, ge=0)
    rate: int = Field(gt=0)
    packet_frames: int | None = Field(default=None, ge=1)
    playout_seq: int | None = Field(default=None, ge=0)
    last_seq: int | None = Field(default=None, ge=0)
    highest_seq: int | None = Field(default=None, ge=0)
    last_packet_at: float | None = None
    last_playout_at: float | None = None
    buffer_ready_at: float | None = None
    started_at: float
    tcp_connections: int = Field(default=0, ge=0)
    tcp_disconnects: int = Field(default=0, ge=0)
    tcp_errors: int = Field(default=0, ge=0)


class PlayoutSnapshot(ReceiverStats):
    quality: QualitySnapshot
    uptime_seconds: float = Field(ge=0)


class PipelineSnapshot(PlayoutSnapshot, FanoutSnapshot):
    levels: LevelSnapshot
    signal: Signal | None = Field(
        description="Whether the latest packet in this source session carried audio or was a silence record."
    )


class SourceSnapshot(PipelineSnapshot):
    lifecycle: SourceLifecycle


class TransportSnapshot(ContractModel):
    contract_version: Literal[1]
    mode: TransportMode
    port: int = Field(ge=1, le=65535)
    key_ids: list[str]
    auth_successes: int = Field(ge=0)
    auth_failures: int = Field(ge=0)


class SendspinSourceSnapshot(ContractModel):
    source: SourceIdentity
    client_id: str = Field(description="Sendspin client id that Music Assistant shows for this source.")
    name: str
    connection: Literal["connecting", "connected"]
    paired: bool = Field(description="Whether the connection authenticated with a long-term pairing.")
    input_enabled: bool = Field(description="Whether Music Assistant accepted this source's audio input.")
    streaming: bool = Field(description="Whether Music Assistant is receiving this source's audio.")
    signal: Signal | None = Field(
        description="Line-in signal state last reported to Music Assistant on this connection."
    )


class SendspinSnapshot(ContractModel):
    enabled: bool
    server_url: str = Field(description="Music Assistant Sendspin server URL. Empty when publishing is disabled.")
    sources: list[SendspinSourceSnapshot]


class SendspinPairingToken(ContractModel):
    source: SourceIdentity
    client_id: str
    token: str = Field(
        description="Sendspin pairing token to paste into Music Assistant's device setup. Only this response "
        "returns it; it stays valid until the next token request replaces it."
    )


class BridgeStatus(ContractModel):
    bridge_version: str
    public_url: str = Field(
        default="", description="Player-accessible HTTP base URL. Empty means no advertised address is configured."
    )
    api_token_configured: bool
    sources: dict[str, SourceSnapshot]
    transport: TransportSnapshot
    sendspin: SendspinSnapshot


class UnlockResult(ContractModel):
    ok: Literal[True]


class TransportModeRequest(ContractModel):
    mode: TransportMode


class TransportKeyRequest(ContractModel):
    psk: TransportPsk


class TransportKeyResult(ContractModel):
    key_id: str


class TransportKeyDeleteResult(ContractModel):
    deleted: str


class RecordingFormat(ContractModel):
    container: Literal["wav"]
    codec: Literal["pcm_s16le"]
    sample_rate: int = Field(gt=0)
    channels: int = Field(gt=0)
    bits_per_sample: int = Field(gt=0)
    bytes_per_second: int = Field(gt=0)


class RecordingLimits(ContractModel):
    model_config = ConfigDict(frozen=True)

    max_duration_seconds: int = Field(gt=0)
    max_gap_seconds: int = Field(gt=0)
    min_free_bytes: int = Field(ge=0)
    queue_chunks: int = Field(gt=0)
    max_title_chars: int = Field(gt=0)


class RecordingCapabilities(ContractModel):
    format: RecordingFormat
    limits: RecordingLimits


class RecordingSnapshot(ContractModel):
    id: RecordingId
    title: RecordingTitle
    source: RecoverableSourceIdentity
    state: RecordingState
    created_at: AwareDatetime
    audio_started_at: AwareDatetime | None = None
    finished_at: AwareDatetime | None = None
    frames: int = Field(default=0, ge=0)
    bytes: int = Field(default=0, ge=0)
    duration_seconds: float = Field(default=0, ge=0)
    gap_packets: int = Field(default=0, ge=0)
    duplicate_packets: int = Field(default=0, ge=0)
    error: str | None = None
    file_name: str | None = Field(default=None, description="Set once the WAV file can be downloaded.")


class RecordingStorage(ContractModel):
    free_bytes: int = Field(ge=0)


class RecordingList(ContractModel):
    active: list[RecordingSnapshot]
    saved: list[RecordingSnapshot]
    storage: RecordingStorage


class StartRecordingRequest(ContractModel):
    source: SourceIdentity
    title: RecordingTitle


class RecordingResult(ContractModel):
    recording: RecordingSnapshot


class DownloadTicket(ContractModel):
    url: str
    expires_in_seconds: int = Field(gt=0)


class DeleteRecordingResult(ContractModel):
    deleted: str
