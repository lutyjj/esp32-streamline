{
  lib,
  testers,
  apparmor-parser,
  python3,
  bridge-container,
  ha-app-container,
}:

let
  token = "container-test-token";
in
# Runs both images as their users do, with a device that streams to each: the bridge
# from its Compose file, and the Home Assistant app on the host's network, confined by
# its AppArmor profile.
testers.runNixOSTest {
  name = "streamline-containers";
  meta.platforms = lib.platforms.linux;

  defaults = {
    virtualisation = {
      cores = 4;
      # In memory, where an image of many layers loads faster.
      diskImage = null;
      memorySize = 3072;
    };
    systemd.services.device = {
      serviceConfig = {
        ExecStart = "${lib.getExe python3} ${../../tools/src/streamline_tools/pcm_source.py} ${../../docs/pcm-frame-vectors.json} 127.0.0.1";
        Restart = "on-failure";
      };
      wantedBy = [ "multi-user.target" ];
    };
  };

  nodes = {
    server = {
      virtualisation.docker.enable = true;
      environment = {
        etc = {
          "streamline/compose.yaml".source = ../../bridge/compose.yaml;
          "streamline/.env".text = lib.generators.toKeyValue { } {
            STREAMLINE_API_TOKEN = token;
            STREAMLINE_VERSION = bridge-container.imageTag;
          };
        };
        variables.COMPOSE_FILE = "/etc/streamline/compose.yaml";
      };
    };

    homeassistant = {
      security.apparmor = {
        enable = true;
        policies.streamline_bridge.path = ../../ha-app/apparmor.txt;
      };
      # What the Supervisor writes for the app.
      systemd.tmpfiles.settings.app."/var/lib/app/options.json".f = {
        mode = "0600";
        argument = builtins.toJSON {
          api_token = token;
          # Nothing listens here. The bridge still gives the source its identity.
          sendspin_server_url = "ws://127.0.0.1:9/sendspin";
        };
      };
      # Podman, because Docker looks for the parser in /sbin only, and without it runs
      # the container unconfined.
      virtualisation.podman.extraPackages = [ apparmor-parser ];
      virtualisation.oci-containers = {
        backend = "podman";
        containers.app = {
          image = "${ha-app-container.imageName}:${ha-app-container.imageTag}";
          imageStream = ha-app-container;
          networks = [ "host" ];
          volumes = [ "/var/lib/app:/data" ];
          environment.TZ = "Europe/Warsaw";
          extraOptions = [ "--security-opt=apparmor=streamline_bridge" ];
        };
      };
      services.avahi.enable = true;
    };
  };

  testScript = ''
    import json

    KEY_ID = "eli1-" + "12" * 16
    BRIDGE = "http://127.0.0.1:8088"
    CURL = "curl -sf -H 'Authorization: Bearer ${token}'"

    def api(machine, method, path, body=None):
        data = "" if body is None else f"--json '{json.dumps(body)}'"
        return json.loads(machine.succeed(f"{CURL} -X {method} {data} {BRIDGE}{path}"))

    def streams(machine):
        machine.wait_until_succeeds(f"{CURL} {BRIDGE}/api/status | grep -q '\"127.0.0.1\"'")

    def record(machine):
        recording = api(machine, "POST", "/api/recordings", {"source": "127.0.0.1", "title": "Test"})["recording"]["id"]
        machine.wait_until_succeeds(f"{CURL} {BRIDGE}/api/recordings | grep -Eq '\"bytes\": ?[1-9]'")
        stopped = api(machine, "POST", f"/api/recordings/{recording}/stop")["recording"]
        assert stopped["state"] == "complete", stopped
        return recording

    def checksum(machine, recording):
        machine.succeed(f"{CURL} -o /tmp/recording.wav {BRIDGE}/api/recordings/{recording}/file")
        assert machine.succeed("head -c 4 /tmp/recording.wav") == "RIFF"
        return machine.succeed("sha256sum /tmp/recording.wav")

    start_all()

    with subtest("Home Assistant asks for the image by the name and version it is built with"):
        for line in ['image: "${ha-app-container.imageName}"', 'version: "${ha-app-container.imageTag}"']:
            homeassistant.succeed(f"grep -F '{line}' ${../../ha-app/config.yaml}")

    with subtest("Compose runs the bridge, and its volume keeps keys and recordings"):
        server.wait_for_unit("docker.service")
        server.succeed("${bridge-container} | docker load")
        server.succeed("docker compose up --detach --wait")
        streams(server)
        # The live stream has no end.
        server.execute(f"{CURL} --max-time 3 -o /tmp/live.wav {BRIDGE}/streamline.wav")
        live = int(server.succeed("stat -c %s /tmp/live.wav"))
        assert live > 192000, f"{live} bytes are less than a second of audio"
        api(server, "PUT", f"/api/transport/keys/{KEY_ID}", {"psk": "34" * 32})
        recording = record(server)
        recorded = checksum(server, recording)
        server.succeed("docker compose down && docker compose up --detach --wait")
        assert KEY_ID in api(server, "GET", "/api/transport")["key_ids"]
        assert checksum(server, recording) == recorded

    with subtest("The app runs confined, and announces itself on the network"):
        homeassistant.wait_for_unit("podman-app.service")
        streams(homeassistant)
        pid = homeassistant.succeed("podman inspect --format '{{.State.Pid}}' app").strip()
        profile = homeassistant.succeed(f"cat /proc/{pid}/attr/current").strip("\0\n")
        assert profile == "streamline_bridge (enforce)", profile
        homeassistant.wait_until_succeeds("avahi-browse --terminate _streamline._tcp | grep 'StreamLine Bridge'")

    python = "podman exec app ${lib.getExe python3} -Ic"

    with subtest("The app finds certificates and time zones"):
        homeassistant.succeed(f"{python} 'import ssl; assert ssl.create_default_context().get_ca_certs()'")
        homeassistant.succeed(f"{python} 'import time; assert time.tzname == (\"CET\", \"CEST\"), time.tzname'")

    def identity():
        # The bridge publishes a source shortly after the source connects.
        homeassistant.wait_until_succeeds(f"{CURL} {BRIDGE}/api/sendspin | grep -q '\"client_id\"'")
        [source] = api(homeassistant, "GET", "/api/sendspin")["sources"]
        return source["client_id"]

    with subtest("The app keeps keys, recordings and its Sendspin identity"):
        api(homeassistant, "PUT", f"/api/transport/keys/{KEY_ID}", {"psk": "34" * 32})
        recording = record(homeassistant)
        recorded = checksum(homeassistant, recording)
        client = identity()
        homeassistant.systemctl("restart podman-app.service")
        streams(homeassistant)
        assert KEY_ID in api(homeassistant, "GET", "/api/transport")["key_ids"]
        assert checksum(homeassistant, recording) == recorded
        assert identity() == client

    denials = "journalctl --dmesg --grep 'apparmor=\"DENIED\"' --output cat"

    with subtest("The profile allows all that the app did"):
        homeassistant.fail(f"{denials} >&2")

    with subtest("The profile denies the app a shell, and writes outside its data"):
        for code in ['open("/etc/probe", "w")', 'import subprocess; subprocess.run("true", shell=True)']:
            denied = homeassistant.fail(f"{python} '{code}' 2>&1")
            assert "Permission denied" in denied, denied
        homeassistant.succeed(f"{denials} | grep /etc/probe")
  '';
}
