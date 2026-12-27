"""What the deployment sets: environment variables, or the options of the Home Assistant app."""

from ipaddress import IPv4Address
from pathlib import Path
from typing import Annotated, Any, Self

from pydantic import (
    AfterValidator,
    BeforeValidator,
    Field,
    HttpUrl,
    SecretStr,
    StringConstraints,
    WebsocketUrl,
    model_validator,
)
from pydantic_settings import (
    BaseSettings,
    JsonConfigSettingsSource,
    NoDecode,
    PydanticBaseSettingsSource,
    SettingsConfigDict,
)

from streamline_bridge.transport import DEFAULT_PORT

# A DNS label holds 63 bytes; a name conflict appends `-NN`.
MAX_BRIDGE_NAME_BYTES = 60


def one_dns_label(name: str) -> str:
    if len(name.encode()) > MAX_BRIDGE_NAME_BYTES:
        raise ValueError(f"must have at most {MAX_BRIDGE_NAME_BYTES} bytes")
    return name


def plain[Url: (HttpUrl, WebsocketUrl)](url: Url) -> Url:
    if url.username or url.password or url.query or url.fragment:
        raise ValueError("must have no credentials, query or fragment")
    return url


def reachable_by_players(url: HttpUrl) -> HttpUrl:
    if "/api/hassio_ingress/" in (url.path or ""):
        raise ValueError("must be the bridge's own address, because only a signed-in browser reaches Home Assistant's")
    return url


def split_commas(value: object) -> object:
    return [part.strip() for part in value.split(",") if part.strip()] if isinstance(value, str) else value


type Port = Annotated[int, Field(ge=1, le=65535)]


class Settings(BaseSettings):
    """An environment variable is a setting's name in capitals after `STREAMLINE_`."""

    model_config = SettingsConfigDict(
        env_prefix="STREAMLINE_",
        # Where the Supervisor writes the app's options.
        json_file="/data/options.json",
        # An error must not log the token.
        hide_input_in_errors=True,
    )

    data_dir: Path = Path("/data")
    bridge_name: Annotated[
        str,
        StringConstraints(strip_whitespace=True, pattern=r"^[^.\x00-\x1f\x7f]+$"),
        AfterValidator(one_dns_label),
    ] = "StreamLine Bridge"
    api_token: Annotated[SecretStr, Field(min_length=16)] | None = None
    public_url: Annotated[HttpUrl, AfterValidator(plain), AfterValidator(reachable_by_players)] | None = None
    sendspin_server_url: Annotated[WebsocketUrl, AfterValidator(plain)] | None = None

    tcp_bind: str = "0.0.0.0"
    tcp_port: Port = DEFAULT_PORT
    http_bind: str = "0.0.0.0"
    http_port: Port = 8088
    max_http_connections: Annotated[int, Field(ge=1, le=128)] = 32
    http_request_timeout_seconds: Annotated[int, Field(ge=1, le=3600)] = 10
    client_buffer_chunks: Annotated[int, Field(ge=1, le=4096)] = 2048

    source_allow: Annotated[frozenset[IPv4Address], NoDecode, BeforeValidator(split_commas)] = frozenset()
    max_sources: Annotated[int, Field(ge=1, le=32)] = 8
    source_idle_timeout_seconds: Annotated[float, Field(ge=0.001, le=3600)] = 5.0
    source_eviction_idle_seconds: Annotated[float, Field(ge=0.001, le=86400)] = 300.0

    playout_buffer_seconds: Annotated[float, Field(ge=0.001, le=60)] = 1.0
    max_playout_buffer_seconds: Annotated[float, Field(ge=0.001, le=60)] = 3.0
    max_repeat_conceal_packets: Annotated[int, Field(ge=0, le=256)] = 3
    max_outage_silence_seconds: Annotated[float, Field(ge=0.001, le=300)] = 5.0

    @classmethod
    def settings_customise_sources(
        cls,
        settings_cls: type[BaseSettings],
        init_settings: PydanticBaseSettingsSource,
        env_settings: PydanticBaseSettingsSource,
        dotenv_settings: PydanticBaseSettingsSource,
        file_secret_settings: PydanticBaseSettingsSource,
    ) -> tuple[PydanticBaseSettingsSource, ...]:
        return init_settings, env_settings, JsonConfigSettingsSource(settings_cls)

    @model_validator(mode="before")
    @classmethod
    def drop_empty(cls, values: dict[str, Any]) -> dict[str, Any]:
        """Home Assistant and Compose pass an option that is left empty as an empty text."""
        return {name: value for name, value in values.items() if value != ""}

    @model_validator(mode="after")
    def fit_together(self) -> Self:
        if self.max_playout_buffer_seconds < self.playout_buffer_seconds:
            raise ValueError("max_playout_buffer_seconds must be at least playout_buffer_seconds")
        if self.max_sources < len(self.source_allow):
            raise ValueError("max_sources must be at least the number of source_allow addresses")
        if self.sendspin_server_url and not self.api_token:
            raise ValueError("sendspin_server_url needs api_token")
        return self
