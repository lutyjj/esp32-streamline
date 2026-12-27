from __future__ import annotations

import os
import re
import unittest
from ipaddress import IPv4Address
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any
from unittest.mock import patch

import yaml
from pydantic import ValidationError

from streamline_bridge.settings import Settings

APP_CONFIG = yaml.safe_load((Path(__file__).parents[2] / "ha-addon/config.yaml").read_text(encoding="utf-8"))
TOKEN = "a" * 16


def from_environment(**settings: str) -> Settings:
    with patch.dict(os.environ, {f"STREAMLINE_{name.upper()}": value for name, value in settings.items()}, clear=True):
        return Settings()


class SettingsTests(unittest.TestCase):
    def assert_refused(self, message: str, **settings: str) -> None:
        with self.subTest(settings=settings), self.assertRaisesRegex(ValidationError, message):
            from_environment(**settings)

    def test_the_environment_wins_over_the_options_of_the_app(self) -> None:
        with patch.dict(Settings.model_config, json_file=self.write_options('{"max_sources": 2, "tcp_port": 39001}')):
            settings = from_environment(max_sources="3")

        self.assertEqual((settings.max_sources, settings.tcp_port, settings.http_port), (3, 39001, 8088))

    def test_an_option_the_app_does_not_know_is_refused(self) -> None:
        with (
            patch.dict(Settings.model_config, json_file=self.write_options('{"max_source": 2}')),
            self.assertRaisesRegex(ValidationError, "max_source"),
        ):
            from_environment()

    def test_an_empty_value_leaves_a_setting_unset(self) -> None:
        empty = from_environment(api_token="", sendspin_server_url="", source_allow="", bridge_name="", max_sources="")

        self.assertEqual(empty, from_environment())

    def test_allowed_sources_are_separated_by_commas(self) -> None:
        settings = from_environment(source_allow="192.0.2.10, 198.51.100.20,")

        self.assertEqual(settings.source_allow, {IPv4Address("192.0.2.10"), IPv4Address("198.51.100.20")})
        self.assert_refused("source_allow", source_allow="bridge.local")
        self.assert_refused("max_sources must be at least", source_allow="192.0.2.10,192.0.2.11", max_sources="1")

    def test_a_bridge_name_fits_one_dns_label(self) -> None:
        self.assertEqual(from_environment(bridge_name="  Wohnzimmer  ").bridge_name, "Wohnzimmer")
        self.assertEqual(from_environment(bridge_name="é" * 30).bridge_name, "é" * 30)
        for name in ("   ", "a" * 61, "é" * 31, "living.room", "a\nb"):
            self.assert_refused("bridge_name", bridge_name=name)

    def test_a_public_address_is_one_that_players_reach(self) -> None:
        settings = from_environment(public_url="https://audio.example/bridge/")

        self.assertEqual(str(settings.public_url), "https://audio.example/bridge/")
        for url in (
            "ftp://192.0.2.20/",
            "http://user:secret@192.0.2.20",
            "http://192.0.2.20/?token=secret",
            "http://192.0.2.20/#fragment",
            "http://192.0.2.20:99999",
            "http://ha.example/api/hassio_ingress/session/",
            "192.0.2.20:8088",
        ):
            self.assert_refused("public_url", public_url=url)

    def test_publishing_to_music_assistant_takes_a_websocket_address_and_the_token(self) -> None:
        for url in ("ws://192.0.2.30:8927/sendspin", "wss://music.example/sendspin"):
            with self.subTest(url=url):
                settings = from_environment(sendspin_server_url=url, api_token=TOKEN)
                self.assertEqual(str(settings.sendspin_server_url), url)
        self.assert_refused("needs api_token", sendspin_server_url="ws://192.0.2.30:8927/sendspin")
        for url in ("http://192.0.2.30:8927/sendspin", "ws://user:secret@192.0.2.30/sendspin", "ws://"):
            self.assert_refused("sendspin_server_url", sendspin_server_url=url, api_token=TOKEN)

    def test_a_short_token_is_refused_without_repeating_it(self) -> None:
        with self.assertRaises(ValidationError) as refused:
            from_environment(api_token="short-secret")

        self.assertIn("api_token", str(refused.exception))
        self.assertNotIn("short-secret", str(refused.exception))
        self.assertNotIn(TOKEN, repr(from_environment(api_token=TOKEN)))

    def test_playout_bounds_are_ordered_and_finite(self) -> None:
        self.assert_refused("at least playout_buffer_seconds", playout_buffer_seconds="4")
        for value in ("nan", "inf", "0", "60.1"):
            self.assert_refused("playout_buffer_seconds", playout_buffer_seconds=value)

    def write_options(self, text: str) -> Path:
        path = Path(self.enterContext(TemporaryDirectory())) / "options.json"
        path.write_text(text, encoding="utf-8")
        return path


class HomeAssistantOptionTests(unittest.TestCase):
    def test_the_app_offers_the_defaults_of_the_bridge(self) -> None:
        self.assertEqual(APP_CONFIG["options"].keys(), APP_CONFIG["schema"].keys())
        with patch.dict(os.environ, clear=True):
            self.assertEqual(Settings.model_validate(APP_CONFIG["options"]), Settings())

    def test_the_app_checks_numbers_against_the_limits_of_the_bridge(self) -> None:
        properties: dict[str, dict[str, Any]] = Settings.model_json_schema()["properties"]
        types = {"int": "integer", "float": "number"}
        for name, schema in APP_CONFIG["schema"].items():
            if limits := re.fullmatch(r"(int|float)\((.+),(.+)\)", schema):
                kind, minimum, maximum = limits.groups()
                with self.subTest(name=name):
                    setting = properties[name]
                    self.assertEqual(setting["type"], types[kind])
                    self.assertEqual((setting["minimum"], setting["maximum"]), (float(minimum), float(maximum)))
            else:
                self.assertIn(schema, ("str", "password"))

    def test_recordings_stay_out_of_backups(self) -> None:
        self.assertEqual(APP_CONFIG["backup_exclude"], ["recordings"])
        self.assertNotIn("map", APP_CONFIG)
