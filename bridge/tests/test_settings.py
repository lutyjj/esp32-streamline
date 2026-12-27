import os
import re
from ipaddress import IPv4Address
from pathlib import Path
from typing import Any
from unittest.mock import patch

import pytest
import yaml
from pydantic import ValidationError

from streamline_bridge.settings import Settings

APP_CONFIG = yaml.safe_load((Path(__file__).parents[2] / "ha-app/config.yaml").read_text(encoding="utf-8"))
TOKEN = "a" * 16


def from_environment(**settings: str) -> Settings:
    with patch.dict(os.environ, {f"STREAMLINE_{name.upper()}": value for name, value in settings.items()}, clear=True):
        return Settings()


def write_options(directory: Path, text: str) -> Path:
    path = directory / "options.json"
    path.write_text(text, encoding="utf-8")
    return path


def assert_refused(message: str, **settings: str) -> None:
    with pytest.raises(ValidationError, match=message):
        from_environment(**settings)


def test_the_environment_wins_over_the_options_of_the_app(tmp_path: Path) -> None:
    with patch.dict(Settings.model_config, json_file=write_options(tmp_path, '{"max_sources": 2, "tcp_port": 39001}')):
        settings = from_environment(max_sources="3")

    assert (settings.max_sources, settings.tcp_port, settings.http_port) == (3, 39001, 8088)


def test_an_option_the_app_does_not_know_is_refused(tmp_path: Path) -> None:
    with (
        patch.dict(Settings.model_config, json_file=write_options(tmp_path, '{"max_source": 2}')),
        pytest.raises(ValidationError, match="max_source"),
    ):
        from_environment()


def test_an_empty_value_leaves_a_setting_unset() -> None:
    empty = from_environment(api_token="", sendspin_server_url="", source_allow="", bridge_name="", max_sources="")

    assert empty == from_environment()


def test_allowed_sources_are_separated_by_commas() -> None:
    settings = from_environment(source_allow="192.0.2.10, 198.51.100.20,")

    assert settings.source_allow == {IPv4Address("192.0.2.10"), IPv4Address("198.51.100.20")}
    assert_refused("source_allow", source_allow="bridge.local")
    assert_refused("max_sources must be at least", source_allow="192.0.2.10,192.0.2.11", max_sources="1")


def test_a_bridge_name_fits_one_dns_label() -> None:
    assert from_environment(bridge_name="  Wohnzimmer  ").bridge_name == "Wohnzimmer"
    assert from_environment(bridge_name="é" * 30).bridge_name == "é" * 30
    for name in ("   ", "a" * 61, "é" * 31, "living.room", "a\nb"):
        assert_refused("bridge_name", bridge_name=name)


def test_a_public_address_is_one_that_players_reach() -> None:
    settings = from_environment(public_url="https://audio.example/bridge/")

    assert str(settings.public_url) == "https://audio.example/bridge/"
    for url in (
        "ftp://192.0.2.20/",
        "http://user:secret@192.0.2.20",
        "http://192.0.2.20/?token=secret",
        "http://192.0.2.20/#fragment",
        "http://192.0.2.20:99999",
        "http://ha.example/api/hassio_ingress/session/",
        "192.0.2.20:8088",
    ):
        assert_refused("public_url", public_url=url)


def test_publishing_to_music_assistant_takes_a_websocket_address_and_the_token() -> None:
    for url in ("ws://192.0.2.30:8927/sendspin", "wss://music.example/sendspin"):
        settings = from_environment(sendspin_server_url=url, api_token=TOKEN)
        assert str(settings.sendspin_server_url) == url
    assert_refused("needs api_token", sendspin_server_url="ws://192.0.2.30:8927/sendspin")
    for url in ("http://192.0.2.30:8927/sendspin", "ws://user:secret@192.0.2.30/sendspin", "ws://"):
        assert_refused("sendspin_server_url", sendspin_server_url=url, api_token=TOKEN)


def test_a_short_token_is_refused_without_repeating_it() -> None:
    with pytest.raises(ValidationError) as refused:
        from_environment(api_token="short-secret")

    assert "api_token" in str(refused.value)
    assert "short-secret" not in str(refused.value)
    assert TOKEN not in repr(from_environment(api_token=TOKEN))


def test_playout_bounds_are_ordered_and_finite() -> None:
    assert_refused("at least playout_buffer_seconds", playout_buffer_seconds="4")
    for value in ("nan", "inf", "0", "60.1"):
        assert_refused("playout_buffer_seconds", playout_buffer_seconds=value)


def test_the_app_offers_the_defaults_of_the_bridge() -> None:
    assert APP_CONFIG["options"].keys() == APP_CONFIG["schema"].keys()
    with patch.dict(os.environ, clear=True):
        assert Settings.model_validate(APP_CONFIG["options"]) == Settings()


def test_the_app_checks_numbers_against_the_limits_of_the_bridge(subtests: pytest.Subtests) -> None:
    properties: dict[str, dict[str, Any]] = Settings.model_json_schema()["properties"]
    types = {"int": "integer", "float": "number"}
    for name, schema in APP_CONFIG["schema"].items():
        if limits := re.fullmatch(r"(int|float)\((.+),(.+)\)", schema):
            kind, minimum, maximum = limits.groups()
            with subtests.test(name=name):
                setting = properties[name]
                assert setting["type"] == types[kind]
                assert (setting["minimum"], setting["maximum"]) == (float(minimum), float(maximum))
        else:
            assert schema in ("str", "password")


def test_recordings_stay_out_of_backups() -> None:
    assert APP_CONFIG["backup_exclude"] == ["recordings"]
    assert "map" not in APP_CONFIG
