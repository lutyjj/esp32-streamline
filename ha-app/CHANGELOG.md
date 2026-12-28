# Changelog

Notable changes per release, grouped by type.
## [0.23.1](https://github.com/lutyjj/esp32-streamline/compare/v0.23.0...v0.23.1) (2026-12-28)


### Bug Fixes

* **api:** declare the success responses each device write can return ([7e86bdc](https://github.com/lutyjj/esp32-streamline/commit/7e86bdcbf56d8256e24673c35b1e2f946e6126b4))
* **bridge:** keep a late 401 from locking a newer session ([f0535bf](https://github.com/lutyjj/esp32-streamline/commit/f0535bfb0ae8a887b29f7984b25f62f89a86c5e5))
* **bridge:** keep late pairing replies off the locked console ([4ec2537](https://github.com/lutyjj/esp32-streamline/commit/4ec25372c608bb6e3dec80d861afa7f931a12c94))
* **bridge:** keep Stop available when the recording list fails to refresh ([42dd6c6](https://github.com/lutyjj/esp32-streamline/commit/42dd6c645ccb9be36a7e7a1a8075a155744f9e12))
* **bridge:** preserve recording errors while Stop drains the queue ([91fe6ad](https://github.com/lutyjj/esp32-streamline/commit/91fe6ad5829f7e8035cc46e5a453d94c01c8d514))
* **bridge:** report interrupted recordings instead of confirming a save ([89bc118](https://github.com/lutyjj/esp32-streamline/commit/89bc118e61535d676394bae4e6ff8c4be5581116))

## [0.23.0](https://github.com/lutyjj/esp32-streamline/compare/v0.22.0...v0.23.0) (2026-12-27)


### ⚠ BREAKING CHANGES

* **bridge:** "error" in a refusal of the bridge is the reason itself, "field" stands beside it, and the code is gone. A recording of an unknown source answers 404 instead of 400.
* **api:** /api/status answers board instead of capabilities, with id and name. /api/boards answers only the built-in boards. /api/settings answers the levels under audio. A board file needs leds, buttons, active_low, default_role and default_action.
* **firmware:** device writes take JSON. Settings and /api/stream take PUT, the profiles are written at /api/audio-profiles and activated at /api/audio-profiles/active, the transport mode is at /api/transport/mode, and DELETE /api/coredump erases the crash dump. POST /api/ota/update needs a body, and {} installs the latest release.
* **bridge:** the bridge answers GET /api/status and GET /api/health instead of /status and /health.
* **ha-app:** call the Home Assistant app an app
* **bridge:** leave slow HTTP clients to the kernel
* **firmware:** POST /api/ota/update takes only url, and a release has no SHA256SUMS. A device on 0.22.0 or older looks for the old file names, so it needs one custom install or a serial flash to get to this version.
* **bridge:** the bridge has no command line flags. Set STREAMLINE_* variables instead, and mount one volume at /data. The app option recordings_enabled is gone, http_request_timeout_seconds is a whole number, and the bridge API no longer has transport.configurable and the enabled field of the recording capabilities.
* **bridge:** drop the duplicate client drop counters
* drop the kept previous transport key

### Features

* **bridge:** publish the image for ARM and build it with the flake ([ba440e9](https://github.com/lutyjj/esp32-streamline/commit/ba440e99f85378e064f35398d09916b0f3b71e83))
* **web:** update linen to 0.11.0 ([b7abad5](https://github.com/lutyjj/esp32-streamline/commit/b7abad5569aa0ac7a8948b25ab9be684147b3993))


### Bug Fixes

* **bridge:** count the uptime of a source on the monotonic clock ([c8a90a3](https://github.com/lutyjj/esp32-streamline/commit/c8a90a3489d660b5a90d3a7f403cb686fef7a82e))
* **bridge:** name the field of every refusal ([ac1aca1](https://github.com/lutyjj/esp32-streamline/commit/ac1aca1120339583a03dabd13e7a6f3e45231eb9))
* **bridge:** release WAV clients that leave early ([86efeba](https://github.com/lutyjj/esp32-streamline/commit/86efebab1da024e31859fbfb9478d970997c17e4))
* **bridge:** save the running recordings on SIGTERM outside a container ([49c4ee2](https://github.com/lutyjj/esp32-streamline/commit/49c4ee203656f536aabf14fa34f9870f4dfa3ede))
* **bridge:** start with a damaged WAV file in the recordings ([5428a23](https://github.com/lutyjj/esp32-streamline/commit/5428a2317ef5c1c7c3ee91a0f244094a7f40ba73))
* **bridge:** stop the playout of a source that expires during a refused request ([9a70faf](https://github.com/lutyjj/esp32-streamline/commit/9a70faf22a8cdf5261419847ff1b88d502e29089))
* **console:** keep the focus through keys, tokens and handoff ([a6804ce](https://github.com/lutyjj/esp32-streamline/commit/a6804cebee62e81bee74b59f8e9c9d7c6decf650)), refs [#622](https://github.com/lutyjj/esp32-streamline/issues/622)
* **firmware:** answer a new connection when all four are taken ([94769a1](https://github.com/lutyjj/esp32-streamline/commit/94769a1b706a9ae0847628852cc88ddfe0a3e60b))
* **firmware:** drop the active profile a setup restart loses ([a5c1457](https://github.com/lutyjj/esp32-streamline/commit/a5c1457f352d86e6c439d0c550bcae619a84f8bb)), refs [#565](https://github.com/lutyjj/esp32-streamline/issues/565)
* **firmware:** fit every TLS failure in one log line ([c7409a8](https://github.com/lutyjj/esp32-streamline/commit/c7409a8bed4581990e10b0ecd059c9f5e16a670c)), refs [#590](https://github.com/lutyjj/esp32-streamline/issues/590)
* **firmware:** keep capture running while the network is busy ([bf5a874](https://github.com/lutyjj/esp32-streamline/commit/bf5a8746f8223f98200d3fb6fe6dc6febdf9f84e)), refs [#600](https://github.com/lutyjj/esp32-streamline/issues/600)
* **firmware:** keep one size limit for the stored state ([97ab3d7](https://github.com/lutyjj/esp32-streamline/commit/97ab3d7d79283927a707433024e46433b440fe2f))
* **firmware:** keep play detection from muting music ([8e14649](https://github.com/lutyjj/esp32-streamline/commit/8e14649252896a672a55a94dd60be9165eee3010)), refs [#637](https://github.com/lutyjj/esp32-streamline/issues/637)
* **firmware:** name the rollback image by its version ([8cfc13b](https://github.com/lutyjj/esp32-streamline/commit/8cfc13b709b52dc39a4df4b84959e0657f0be391)), refs [#601](https://github.com/lutyjj/esp32-streamline/issues/601)


### Performance Improvements

* **bridge:** measure levels when status is read ([2d8ca6b](https://github.com/lutyjj/esp32-streamline/commit/2d8ca6bb4dd42cf102ca754f5a87d3d9184819f2))
* compose the device name in the console ([ba6a7b1](https://github.com/lutyjj/esp32-streamline/commit/ba6a7b1a3968d5a5b9b22a257383f25ee9a86d7c))
* **firmware:** compile again only when the embedded page changed ([ef78184](https://github.com/lutyjj/esp32-streamline/commit/ef78184462f61d1f1093b90145af4a320218fd85))
* **firmware:** stop posting HTTP server events ([49af3b9](https://github.com/lutyjj/esp32-streamline/commit/49af3b93a31f9dc3e6f37c3952a57a1a67643b9b))
* **firmware:** take the address that DHCP offers at once ([a75d8d8](https://github.com/lutyjj/esp32-streamline/commit/a75d8d80e5fb8dfc6a1b72477860847ca865d555))


### Code Refactoring

* **api:** describe the board with one model ([a66e1d4](https://github.com/lutyjj/esp32-streamline/commit/a66e1d401c340196d69635982ab7475d9e11614e))
* **bridge:** answer a refused request as the device does ([48875e7](https://github.com/lutyjj/esp32-streamline/commit/48875e7dc4e0d966cfb0eff08a45fdb3c89e9e2b))
* **bridge:** answer status and health under /api ([d151320](https://github.com/lutyjj/esp32-streamline/commit/d1513204b6867bd22bc8d0a8b159cb8e478f3815))
* **bridge:** drop the duplicate client drop counters ([aed4eb8](https://github.com/lutyjj/esp32-streamline/commit/aed4eb819b80b0dcad373de9b9683707d47f100a))
* **bridge:** leave slow HTTP clients to the kernel ([2f86f25](https://github.com/lutyjj/esp32-streamline/commit/2f86f2517baffc284d7e42ebffc38cadbfd0c43c))
* **bridge:** read every setting through one model ([35d05c0](https://github.com/lutyjj/esp32-streamline/commit/35d05c05470e3b23dcab727eac5e8e89652cabeb))
* drop the kept previous transport key ([5131594](https://github.com/lutyjj/esp32-streamline/commit/5131594169cd5328300b3f0192dd3e77e0c2121a)), refs [#606](https://github.com/lutyjj/esp32-streamline/issues/606)
* **firmware:** take JSON bodies and use PUT and DELETE ([f8e8d32](https://github.com/lutyjj/esp32-streamline/commit/f8e8d325b018bb4676b224193148fcc2bbf01606))
* **firmware:** update without the checksum list ([b34764a](https://github.com/lutyjj/esp32-streamline/commit/b34764a30a5ff3a129a6309e60fd2ac6c37ad1e3))
* **ha-app:** call the Home Assistant app an app ([3cb32be](https://github.com/lutyjj/esp32-streamline/commit/3cb32be7127dd2b290f8a8812b057761b8a89c31))

## [0.22.0](https://github.com/lutyjj/esp32-streamline/compare/v0.21.0...v0.22.0) (2026-12-10)


### Features

* **console:** adopt linen 0.8.1, with guides that keep the focus ([#620](https://github.com/lutyjj/esp32-streamline/issues/620)) ([59bb77c](https://github.com/lutyjj/esp32-streamline/commit/59bb77c74eb7fc7bddde2ed594a3c7acd5c46154))


### Bug Fixes

* **console:** a locked log and crash dump is a card that unlocks ([7fa0091](https://github.com/lutyjj/esp32-streamline/commit/7fa0091a1da312e38b18533bac6906475f84d1c8))
* **console:** adopt linen's one rhythm for cards and forms ([1f6bd86](https://github.com/lutyjj/esp32-streamline/commit/1f6bd86260dee9fb274b1fbd1e82e0f5e8b767eb))
* **console:** calibration is built the way the encryption guide is ([c570ba7](https://github.com/lutyjj/esp32-streamline/commit/c570ba7ec176fe7228b0ab1a8f65d0d973cfc562))
* **console:** export and import profiles from the card's head ([abae018](https://github.com/lutyjj/esp32-streamline/commit/abae018652c377cec43eb82bac88da4ab9dae412))
* **console:** name each thing once on a screen ([9c5ede4](https://github.com/lutyjj/esp32-streamline/commit/9c5ede424b9dd8869cd4e47ad172f49147633f36))
* **console:** no card holds a body of one sentence ([45d37e3](https://github.com/lutyjj/esp32-streamline/commit/45d37e34ffe168818dcf8a1a2e5b06a418f58560))
* **console:** no number parts from its unit, nor Wi-Fi in running text ([d6ea708](https://github.com/lutyjj/esp32-streamline/commit/d6ea708821c73bb8906e4089e205fe75b86bacd8))
* **console:** one width for every name, host and address field ([e157905](https://github.com/lutyjj/esp32-streamline/commit/e1579057be0cdd3764323c3a97b6f2350a92a270))
* **console:** the board and its codec read as facts ([7231edb](https://github.com/lutyjj/esp32-streamline/commit/7231edbcececedd6e3b23e0103da7deb4fed8d0b))
* **console:** the input line, gain and attenuation share one row ([29ffa5b](https://github.com/lutyjj/esp32-streamline/commit/29ffa5bb9aff5a2a74d5de39f75026a4237aa384))
* **console:** the setup's Join network stands inside its card ([7421551](https://github.com/lutyjj/esp32-streamline/commit/742155151c63c972770e68e0392639623cddeb8e))

## [0.21.0](https://github.com/lutyjj/esp32-streamline/compare/v0.20.0...v0.21.0) (2026-11-17)


### Features

* **console:** one layout across cards and forms, in the icon's peach ([#617](https://github.com/lutyjj/esp32-streamline/issues/617)) ([6cbfae8](https://github.com/lutyjj/esp32-streamline/commit/6cbfae89d38e8069bb96468d0ad47a2ee1fde946))

## [0.20.0](https://github.com/lutyjj/esp32-streamline/compare/v0.19.0...v0.20.0) (2026-11-16)


### Features

* **console:** adopt linen 0.7.0, with the theme under This browser on a phone ([#615](https://github.com/lutyjj/esp32-streamline/issues/615)) ([16d05fb](https://github.com/lutyjj/esp32-streamline/commit/16d05fbce5efa9439439484333163b9538b34ab3))

## [0.19.0](https://github.com/lutyjj/esp32-streamline/compare/v0.18.1...v0.19.0) (2026-11-16)


### ⚠ BREAKING CHANGES

* **console:** put the flasher on linen and delete the old console UI ([#610](https://github.com/lutyjj/esp32-streamline/issues/610))
* **console:** rebuild the bridge console on linen ([#609](https://github.com/lutyjj/esp32-streamline/issues/609))
* **console:** rebuild the device console on linen ([#608](https://github.com/lutyjj/esp32-streamline/issues/608))

### Features

* **console:** adopt linen 0.6.0 ([#611](https://github.com/lutyjj/esp32-streamline/issues/611)) ([b08b7f3](https://github.com/lutyjj/esp32-streamline/commit/b08b7f32921e1cf2244b48aa7077ef5fd4ef28ab))
* **console:** give StreamLine its icon ([4d34689](https://github.com/lutyjj/esp32-streamline/commit/4d3468915ed6aedc315a312802e15e6882e05fa8))
* **console:** put the flasher on linen and delete the old console UI ([#610](https://github.com/lutyjj/esp32-streamline/issues/610)) ([d74bf20](https://github.com/lutyjj/esp32-streamline/commit/d74bf208383be687618970be6ec1bd935b12adca))
* **console:** rebuild the bridge console on linen ([#609](https://github.com/lutyjj/esp32-streamline/issues/609)) ([790838b](https://github.com/lutyjj/esp32-streamline/commit/790838b2830c4dacd055a0308630e269abe06a04))
* **console:** rebuild the device console on linen ([#608](https://github.com/lutyjj/esp32-streamline/issues/608)) ([07fa4a2](https://github.com/lutyjj/esp32-streamline/commit/07fa4a2b7c9d8f00eeca40450a0f5d1709a7ec20))
* **firmware:** report the boot id and how the last update ended ([a6e9148](https://github.com/lutyjj/esp32-streamline/commit/a6e9148f79e96557fcd49fc1ef9581ea13969de7))
* **firmware:** report the running OTA slot ([#607](https://github.com/lutyjj/esp32-streamline/issues/607)) ([569c515](https://github.com/lutyjj/esp32-streamline/commit/569c51567399a0a5d999996a84eab36ea1ee8e89))
* **firmware:** state input rules in the contract and name refused fields ([9dadfcf](https://github.com/lutyjj/esp32-streamline/commit/9dadfcf08d4bf4c4dde4a8269d2c8f68a8696986))


### Bug Fixes

* declare GPL-3.0-or-later everywhere, matching LICENSE ([2a8e3c6](https://github.com/lutyjj/esp32-streamline/commit/2a8e3c6dc65403cf05092b735feb5bee0102af1f))
* **firmware:** keep the contract and the install outcome exact ([e7c3ac3](https://github.com/lutyjj/esp32-streamline/commit/e7c3ac345fd329fc004320d925ab054c5e9d3ef1))
* **firmware:** name refused fields only for the request that carries them ([44ef36d](https://github.com/lutyjj/esp32-streamline/commit/44ef36da29c5ea4ffe05746ad2f6a667301abd2c))

## [0.18.1](https://github.com/lutyjj/esp32-streamline/compare/v0.18.0...v0.18.1) (2026-11-15)


### Bug Fixes

* **firmware:** keep ESP-TLS errors from PCM reconnects out of the device log ([79b3adb](https://github.com/lutyjj/esp32-streamline/commit/79b3adb5ec5145a26662efaa3ffeb9a694202c72))
* **firmware:** keep requests a client gets wrong out of the device log ([9645029](https://github.com/lutyjj/esp32-streamline/commit/9645029f84ba6f1591da2fda348b2e4198aeff79))
* **firmware:** log the PCM sender's handshake stack mark only when it falls ([e669f33](https://github.com/lutyjj/esp32-streamline/commit/e669f333c6514abcaa303d20f3d5f40be36871e4))
* **firmware:** set the Wi-Fi station configuration from zeroed memory ([17e023b](https://github.com/lutyjj/esp32-streamline/commit/17e023bbb6cbd1758ab510fbc420408d2791a8a5))
* **tools:** fail a QEMU restart wait that ends in a panic ([3e38a42](https://github.com/lutyjj/esp32-streamline/commit/3e38a425bd1556813159241e2d4f58c4b855564f))
* **tools:** pace QEMU's output relay in the smoke harness ([db366c1](https://github.com/lutyjj/esp32-streamline/commit/db366c180135d5cdeef844685f33eb7efffd1238))

## [0.18.0](https://github.com/lutyjj/esp32-streamline/compare/v0.17.1...v0.18.0) (2026-11-14)


### ⚠ BREAKING CHANGES

* **bridge:** the Home Assistant add-on runs on the host network. It binds 39000 and 8088 on the Home Assistant host, and Supervisor port remapping does not apply to it; retarget devices that used a remapped port.

### Features

* **api:** mark the operations an update refuses ([5dddb4d](https://github.com/lutyjj/esp32-streamline/commit/5dddb4d4fad71d102bd6e572f69d0ffaf4c09997)), closes [#535](https://github.com/lutyjj/esp32-streamline/issues/535)
* **api:** report recovery mode and why the saved Wi-Fi failed ([dd25cc0](https://github.com/lutyjj/esp32-streamline/commit/dd25cc00a46c9ac08bbfa9a27c50605cb95a94ab)), closes [#220](https://github.com/lutyjj/esp32-streamline/issues/220)
* **bridge:** advertise the PCM listener over DNS-SD ([94f3b16](https://github.com/lutyjj/esp32-streamline/commit/94f3b16c9e7468691d02463dbbce100c3cf3b46e)), closes [#108](https://github.com/lutyjj/esp32-streamline/issues/108)
* **console:** explain recovery on the setup network ([6fa989a](https://github.com/lutyjj/esp32-streamline/commit/6fa989aa37a02fe65060da1d4c9264f89bef224c)), closes [#220](https://github.com/lutyjj/esp32-streamline/issues/220)
* **console:** offer the bridges the device finds ([9486ac3](https://github.com/lutyjj/esp32-streamline/commit/9486ac39b597cf9014467b7e84120cfabb7ccd58)), closes [#108](https://github.com/lutyjj/esp32-streamline/issues/108)
* **firmware:** browse for bridges through GET /api/bridges ([06bfecb](https://github.com/lutyjj/esp32-streamline/commit/06bfecb4feb2ca3930b4fce1d7fccce82fe48092)), closes [#108](https://github.com/lutyjj/esp32-streamline/issues/108)
* join open Wi-Fi networks by explicit choice ([7c5c0a4](https://github.com/lutyjj/esp32-streamline/commit/7c5c0a42ccc0b8f5c7bd858a06194536bb4ce10e))
* name a Wi-Fi security mismatch as the join failure ([1259823](https://github.com/lutyjj/esp32-streamline/commit/1259823ed1f8a2511349162562ceab4eda45a8b3))


### Bug Fixes

* **bridge:** give an allowlisted address its slot back after eviction ([44ad7fd](https://github.com/lutyjj/esp32-streamline/commit/44ad7fd906a14265b2e1c1e71c66738397b011d3)), closes [#517](https://github.com/lutyjj/esp32-streamline/issues/517)
* **bridge:** send devices no middlebox-compatibility change_cipher_spec ([a921b83](https://github.com/lutyjj/esp32-streamline/commit/a921b838c1553cf7ec707ae610b6953f42613850))
* **build:** fail the repository check on malformed YAML and JSON ([2f909b9](https://github.com/lutyjj/esp32-streamline/commit/2f909b99a4f2ba4206155cd2281e7702aa163ff8)), closes [#519](https://github.com/lutyjj/esp32-streamline/issues/519)
* **console:** count an unanswered status read as failed ([5125f52](https://github.com/lutyjj/esp32-streamline/commit/5125f52ee13304fbef8818a94edc1c101d78dfed))
* **console:** defer a passthrough fault retry in recovery ([f881781](https://github.com/lutyjj/esp32-streamline/commit/f8817815d2131b09621d8faff1503d74fbe4e198))
* **console:** fold the recovery startup report into a disclosure ([3085c79](https://github.com/lutyjj/esp32-streamline/commit/3085c799cb3e3d59a9098911c7f81e0c2d63dd80))
* **console:** hand an overdue reboot from recovery to the recovery banner ([2f671b2](https://github.com/lutyjj/esp32-streamline/commit/2f671b2b3eecef027adf8b26066827d51edfa6f2)), closes [#542](https://github.com/lutyjj/esp32-streamline/issues/542)
* **console:** hold calibration writes during an update and show each reason in place ([8264375](https://github.com/lutyjj/esp32-streamline/commit/8264375e8031fa16146f1d3a16062a6fc94af9ce))
* **console:** hold restart and factory reset while an update is busy ([f0f71fa](https://github.com/lutyjj/esp32-streamline/commit/f0f71fafd4a982165a560958f3bfae06a11a98c3)), closes [#535](https://github.com/lutyjj/esp32-streamline/issues/535)
* **console:** hold restarting actions while an update is busy ([855862c](https://github.com/lutyjj/esp32-streamline/commit/855862c70229a37a4044392cec30153a559af1d7))
* **console:** keep recovery claims to what the device reported ([bf69497](https://github.com/lutyjj/esp32-streamline/commit/bf69497d5e3975a2f7f6493457b06c69a660c913))
* **console:** let analog passthrough change in recovery ([97c350f](https://github.com/lutyjj/esp32-streamline/commit/97c350fb08ed40da1ccd74305c17da746119f3df))
* **console:** narrate a profile restart without first re-reading settings ([478ce28](https://github.com/lutyjj/esp32-streamline/commit/478ce2873f682b037199990ec96c9b59b2dfcccb))
* **console:** offer only what recovery can do with local analog output ([6fbb72b](https://github.com/lutyjj/esp32-streamline/commit/6fbb72bed0ae39e9f8734fb02ef87b03895a6522))
* **console:** read an overdue restart as overdue in the setup guides ([b69237f](https://github.com/lutyjj/esp32-streamline/commit/b69237fe19c318a4884abf1202227e81ffccea2f))
* **console:** refuse restarting writes in the fake device during an update ([c5bdb74](https://github.com/lutyjj/esp32-streamline/commit/c5bdb7413a49a3e0f1ff5519a3214d074a8cf8ad)), closes [#535](https://github.com/lutyjj/esp32-streamline/issues/535)
* **console:** say setup-mode levels and profiles wait for setup ([66de34a](https://github.com/lutyjj/esp32-streamline/commit/66de34aea640c52ce0df250d1949384b67b65982))
* **firmware:** back off PCM reconnects and log an outage once ([f866ebe](https://github.com/lutyjj/esp32-streamline/commit/f866ebe898fca192a1d9795a25aa4d65fb24c679))
* **firmware:** classify join failures by documented reason codes only ([3dbf496](https://github.com/lutyjj/esp32-streamline/commit/3dbf496bd063a760eed9dfc385b5b00360132985))
* **firmware:** confirm an updated image when setup accepts Wi-Fi ([4144d4a](https://github.com/lutyjj/esp32-streamline/commit/4144d4a54c7820f4e21acbe2916d796600abb7b0)), closes [#227](https://github.com/lutyjj/esp32-streamline/issues/227)
* **firmware:** document the restart that raises the setup network ([1ce488f](https://github.com/lutyjj/esp32-streamline/commit/1ce488fba81db52fdf89e3eab5e6bafc1fc73404))
* **firmware:** end a PCM failure run only after a connection holds ([7e6a968](https://github.com/lutyjj/esp32-streamline/commit/7e6a9683e76dc9d120dbbdc4a464162b16ed49d9))
* **firmware:** erase the previous boot's log in setup mode ([ae20437](https://github.com/lutyjj/esp32-streamline/commit/ae20437ea068e159da773c72ed2d2a38f3203307)), closes [#534](https://github.com/lutyjj/esp32-streamline/issues/534)
* **firmware:** give each captured record a line of its own ([796317e](https://github.com/lutyjj/esp32-streamline/commit/796317eaeb1a1e972240d7e6d215c7213a434df1))
* **firmware:** keep connection setup out of the send-stall metric ([a9a3cbc](https://github.com/lutyjj/esp32-streamline/commit/a9a3cbc8f221a1b336908a226e2b4e1ea1e35db0))
* **firmware:** keep setup-mode writes staged instead of restarting ([658bc54](https://github.com/lutyjj/esp32-streamline/commit/658bc541916c6375309706d50097b44f98f322fa))
* **firmware:** keep setup-network client traffic out of the device log ([240250a](https://github.com/lutyjj/esp32-streamline/commit/240250a843da4908e8f17c96f15421e43e35af15))
* **firmware:** keep the setup-network password out of the device log ([f5bad78](https://github.com/lutyjj/esp32-streamline/commit/f5bad78084df918a693d3c385711b35df6ce1e43))
* **firmware:** keep Wi-Fi configuration out of the driver's flash ([162904c](https://github.com/lutyjj/esp32-streamline/commit/162904ce845777bf2486692bf38ac16bd424b0e4)), closes [#532](https://github.com/lutyjj/esp32-streamline/issues/532)
* **firmware:** leave no configuration snapshot in flash after reset ([e73577d](https://github.com/lutyjj/esp32-streamline/commit/e73577db6704324c78f410851ea99e1d629ab9fe)), closes [#532](https://github.com/lutyjj/esp32-streamline/issues/532)
* **firmware:** log a persistent I2S read failure once per run ([084b197](https://github.com/lutyjj/esp32-streamline/commit/084b197c4868f4261c4425cb590549e9285b2909))
* **firmware:** open the setup network after a sustained Wi-Fi loss ([4dd56b5](https://github.com/lutyjj/esp32-streamline/commit/4dd56b5da7348424d166e689f5dead8657e660f8)), closes [#437](https://github.com/lutyjj/esp32-streamline/issues/437)
* **firmware:** print captured ESP-IDF log lines under the stdout lock ([9c48038](https://github.com/lutyjj/esp32-streamline/commit/9c480388b3cf9c9dbbf8313d9083649799853a82)), closes [#533](https://github.com/lutyjj/esp32-streamline/issues/533)
* **firmware:** refuse restarts while an update owns the boot slots ([600af76](https://github.com/lutyjj/esp32-streamline/commit/600af761f275d4603f49b02c8b66a30d8231db42)), closes [#531](https://github.com/lutyjj/esp32-streamline/issues/531)
* **firmware:** report the setup network address only while it runs ([24064bb](https://github.com/lutyjj/esp32-streamline/commit/24064bb28be42f839d1d9a917070f8ae4ddcbc0c)), closes [#539](https://github.com/lutyjj/esp32-streamline/issues/539)
* **firmware:** restart when the heap keeps refusing the audio queue ([040bb27](https://github.com/lutyjj/esp32-streamline/commit/040bb27f84a9a74f44c6ca6ca33238485abe994c))
* **firmware:** resume audio without aborting on a fragmented heap ([bf8cf9b](https://github.com/lutyjj/esp32-streamline/commit/bf8cf9b970f631155529a7b19e3088b41dd9c06f))
* **firmware:** reuse the connection across same-host update redirects ([866e7fe](https://github.com/lutyjj/esp32-streamline/commit/866e7fed82ec55cc03740f9512952b18991008ab))
* **firmware:** size the QEMU NIC's receive ring to the TCP window ([1aa6fa0](https://github.com/lutyjj/esp32-streamline/commit/1aa6fa07e49bf78c6271d4c53f7a336904417208)), closes [#537](https://github.com/lutyjj/esp32-streamline/issues/537)
* **firmware:** store configuration snapshots as NVS blobs ([b4bff16](https://github.com/lutyjj/esp32-streamline/commit/b4bff165efc72d4efd74eb3c85a2c6bc4ab559df)), closes [#227](https://github.com/lutyjj/esp32-streamline/issues/227)
* **ha-addon:** link add-on docs to the repository with absolute URLs ([54371e8](https://github.com/lutyjj/esp32-streamline/commit/54371e8ba403ddb9ff80f158c89582cee062b0ff))
* name Home Assistant apps the way Home Assistant does ([0611b06](https://github.com/lutyjj/esp32-streamline/commit/0611b067c4d54af9df9485afbe007eda78193ea2)), closes [#571](https://github.com/lutyjj/esp32-streamline/issues/571)
* **release:** tag the release when release-please drafts it ([110136b](https://github.com/lutyjj/esp32-streamline/commit/110136b9e5a64ef9669972f9cb810778b77f9edc)), closes [#516](https://github.com/lutyjj/esp32-streamline/issues/516)
* **tools:** end QEMU smoke waits when the emulator exits ([e1e4c58](https://github.com/lutyjj/esp32-streamline/commit/e1e4c58edf4d03398650a9648daf3cac43dba1bf))
* **tools:** let QEMU bind the smoke harness's ports ([6854288](https://github.com/lutyjj/esp32-streamline/commit/685428882ccc865224db2ac04e810b2aa68d5e0d))
* **tools:** name a QEMU exit that ends a request in flight ([23481a2](https://github.com/lutyjj/esp32-streamline/commit/23481a2a1f7b19c1ade544350887d261174b5d06))
* **tools:** report espflash exiting apart from the boot deadline ([2d0991c](https://github.com/lutyjj/esp32-streamline/commit/2d0991ce6e080813ce51ece4ca7f2b86bab0757d)), closes [#520](https://github.com/lutyjj/esp32-streamline/issues/520)

## [0.17.1](https://github.com/lutyjj/esp32-streamline/compare/v0.17.0...v0.17.1) (2026-11-13)


### Bug Fixes

* **bridge:** publish only sources a device has connected under ([c19d2da](https://github.com/lutyjj/esp32-streamline/commit/c19d2da2124c7c205a3446777441607be38fbc23)), closes [#505](https://github.com/lutyjj/esp32-streamline/issues/505)


### Reverts

* **tools:** capture without the stderr pipe ([9cac779](https://github.com/lutyjj/esp32-streamline/commit/9cac77916e2f30fc8c0198f0ba0cde39f25d9ab9))

## [0.17.0](https://github.com/lutyjj/esp32-streamline/compare/v0.16.0...v0.17.0) (2026-11-12)


### Features

* **bridge:** publish sources to Music Assistant over Sendspin ([b7269db](https://github.com/lutyjj/esp32-streamline/commit/b7269db4ef29ed95295530445356da99af47a0bb)), closes [#505](https://github.com/lutyjj/esp32-streamline/issues/505)


### Bug Fixes

* **bridge:** harden Sendspin publishing lifecycle ([6d0432e](https://github.com/lutyjj/esp32-streamline/commit/6d0432ef0c9857bd748e7dd8380b16c728530c7a)), closes [#505](https://github.com/lutyjj/esp32-streamline/issues/505)
* **bridge:** name the source and server in Sendspin retry logs ([32a0c84](https://github.com/lutyjj/esp32-streamline/commit/32a0c84057f7dd231666a034cec21c4ec70e4fed)), closes [#505](https://github.com/lutyjj/esp32-streamline/issues/505)
* **bridge:** retry Sendspin connections with tenacity ([18ac699](https://github.com/lutyjj/esp32-streamline/commit/18ac699efb3738ed54c8d6b7f4bd0e9822f96180)), closes [#505](https://github.com/lutyjj/esp32-streamline/issues/505)
* **console:** rerun npm ci after the lock target refreshes the lockfile ([46ce134](https://github.com/lutyjj/esp32-streamline/commit/46ce13416b095d7a955633c00b151874904e040a))
* **tools:** fail serial capture when espflash cannot pick the port ([52a0c7a](https://github.com/lutyjj/esp32-streamline/commit/52a0c7ad7c6e742d2e8b4751384976c15cfd97e6))

## [0.16.0](https://github.com/lutyjj/esp32-streamline/compare/v0.15.0...v0.16.0) (2026-11-04)


### Bug Fixes

* **firmware:** answer unrouted requests with 404 or 405 as ESP-IDF does ([c18314d](https://github.com/lutyjj/esp32-streamline/commit/c18314d7d09f275fde883da1b0e82a500f774aba))
* **firmware:** backport ESP-IDF's DRAM-safe OpenETH interrupt log ([4dea383](https://github.com/lutyjj/esp32-streamline/commit/4dea3833ff8ec0891314fcde7c5083e71a173109))
* **firmware:** keep the HTTP listener alive through a fatal startup error ([ab2fa77](https://github.com/lutyjj/esp32-streamline/commit/ab2fa7708efaab37338d34a46333109591ace14b))
* **firmware:** redirect captive probes from ESP-IDF's 404 handler ([e8556fb](https://github.com/lutyjj/esp32-streamline/commit/e8556fb53d5c75174fce5b520030f7d7102b560e))
* **firmware:** register every HTTP route before the network starts ([b5b7152](https://github.com/lutyjj/esp32-streamline/commit/b5b71520ebdd346f270aa2ae274598423c9c4542))
* **ha-addon:** check why the builder refuses the negative fixture ([18117fa](https://github.com/lutyjj/esp32-streamline/commit/18117fa000e34c4d2fd1b523d55b5c951a9b9c0c))


### Miscellaneous Chores

* cut the 0.16.0 release ([6296fbd](https://github.com/lutyjj/esp32-streamline/commit/6296fbdac052bcebd27d69a00d064c4c590c1dd2))

## [0.15.0](https://github.com/lutyjj/esp32-streamline/compare/v0.14.0...v0.15.0) (2026-10-09)


### Features

* **bridge:** adapt playout buffering to arrival delays ([2d4de1d](https://github.com/lutyjj/esp32-streamline/commit/2d4de1d79c8e3da8b11861938db2c9b425df2309))
* **ha-addon:** enforce AppArmor confinement ([bc1024f](https://github.com/lutyjj/esp32-streamline/commit/bc1024ff5af53de4fe108aa068e15da10d439ad0))
* **streaming:** distinguish intentional silence from missing audio ([dadb040](https://github.com/lutyjj/esp32-streamline/commit/dadb04055c7bbdafbcd5aa453d7299ca40a419dc))


### Bug Fixes

* **console:** keep silence distinct from audio transmission ([9e366cf](https://github.com/lutyjj/esp32-streamline/commit/9e366cf057d85b14bdda439f5b13056bb3df1fc6))
* **firmware:** preserve audio through network stalls and maintenance ([325273f](https://github.com/lutyjj/esp32-streamline/commit/325273f03cc9dc578a88d156b85cdd8f4e486613))

## [0.14.0](https://github.com/lutyjj/esp32-streamline/compare/v0.13.0...v0.14.0) (2026-09-23)


### Features

* **console:** redesign device and bridge controls around listening ([fa7c6df](https://github.com/lutyjj/esp32-streamline/commit/fa7c6dfac7c4e6c4296685d05aefdfc409c7d1fa))

## [0.13.0](https://github.com/lutyjj/esp32-streamline/compare/v0.12.0...v0.13.0) (2026-09-20)


### Features

* **tools:** analyze streaming TCP captures with TShark ([c9a9eea](https://github.com/lutyjj/esp32-streamline/commit/c9a9eeab145c0260cd053abf58588a4d5e07bbe9))


### Bug Fixes

* **bridge:** attach waiting listeners to encrypted sources ([1f72b06](https://github.com/lutyjj/esp32-streamline/commit/1f72b06be3c6cb4466faa914b34d7fc46dafb26c))
* describe heap low-water accounting accurately ([b7c040c](https://github.com/lutyjj/esp32-streamline/commit/b7c040cdc93a89d7e1609399a33d10500a12e42c))
* **firmware:** avoid aggregated Wi-Fi transmit stalls ([2dcf95e](https://github.com/lutyjj/esp32-streamline/commit/2dcf95e9788aa95895ab24b959e124c535dc5081))
* **firmware:** buffer HTTP responses without heap allocation ([aa2ee8e](https://github.com/lutyjj/esp32-streamline/commit/aa2ee8edba2998ad40412e2d008b28ee1c08b609))
* **firmware:** capture Rust records in remote diagnostics ([dabdf91](https://github.com/lutyjj/esp32-streamline/commit/dabdf9187769866010970cd29c2fc4e2376cbb3e))
* **firmware:** keep diagnostic buffers in RTC memory ([9613106](https://github.com/lutyjj/esp32-streamline/commit/9613106dc833235abd6a38c3d32e9fce40530170))
* **firmware:** keep PCM flowing through quiet input ([152f5ad](https://github.com/lutyjj/esp32-streamline/commit/152f5adbbbf240e7a834b6ef01aef2306c13a528))
* **firmware:** pin ESP-IDF 5.5.3 for audio streaming ([4645e78](https://github.com/lutyjj/esp32-streamline/commit/4645e7882e95a29e027a1d2d019300942a2e92bf))
* **firmware:** preserve active audio during detector relearning ([ac42f8c](https://github.com/lutyjj/esp32-streamline/commit/ac42f8cab183f7590980a374a13238d06f73ea38))
* **firmware:** reclaim OTA worker stack headroom ([8738859](https://github.com/lutyjj/esp32-streamline/commit/8738859d7764c4ff29d3ade59b9eb7c67f54c107))
* **firmware:** reclaim unused task stack memory ([2db66c4](https://github.com/lutyjj/esp32-streamline/commit/2db66c44d23217ef44caf5e39da1b29c19ca6767))
* **firmware:** report byte-addressable heap headroom ([707eebe](https://github.com/lutyjj/esp32-streamline/commit/707eebe1c5c25d88aae19335aba8df1b38dd8135))
* **firmware:** size NVS reads to their stored values ([d288ac8](https://github.com/lutyjj/esp32-streamline/commit/d288ac849a893132b98c5add1b8befe3db03f030))
* keep HTTP audio flowing during silence rebuffering ([9198c3d](https://github.com/lutyjj/esp32-streamline/commit/9198c3d084781c6ba4bd81628b27ea86cb175afb))
* **stream:** retain buffered audio through network delays ([192d095](https://github.com/lutyjj/esp32-streamline/commit/192d095cc6ea8be48eb455ab40e5ffdbf66015b6))
* **stream:** retain producer connections through gated silence ([aeae082](https://github.com/lutyjj/esp32-streamline/commit/aeae082502d781c716fbd2b625dd8eab7453ee02))

## [0.12.0](https://github.com/lutyjj/esp32-streamline/compare/v0.11.2...v0.12.0) (2026-09-20)


### Features

* sign development firmware through an explicit CI dispatch ([5380810](https://github.com/lutyjj/esp32-streamline/commit/53808103b6c86c89d741bd77c3049d4895a0cc0d))


### Bug Fixes

* apply codec changes before committing configuration ([965743c](https://github.com/lutyjj/esp32-streamline/commit/965743cadaef623d15b368ba8e0980602354ad8d))
* **console:** handle OTA poll failures against current state ([633bc5c](https://github.com/lutyjj/esp32-streamline/commit/633bc5c560d6d92f52c56789675bc3b65fb11bdc))
* **console:** preserve reloads during active resource reads ([018a3bf](https://github.com/lutyjj/esp32-streamline/commit/018a3bf726fee8012d2a329a345d42179c43a32e))
* **deps:** refresh packages rejected by the security audit ([0bc2d8d](https://github.com/lutyjj/esp32-streamline/commit/0bc2d8dfba1248cb2c0488d2a5c543bb3217fb1c))
* **firmware:** bound capture outages and packet send admission ([b8b999e](https://github.com/lutyjj/esp32-streamline/commit/b8b999e2a09ecb92dc3a30f0a774ee9d32aac944))
* **firmware:** defer recovery restart while OTA owns the device ([14125df](https://github.com/lutyjj/esp32-streamline/commit/14125df82caa6d89076fa66edd3b4d4fe198a75f))
* **firmware:** derive valid discovery names and reject inconsistent boards ([af416da](https://github.com/lutyjj/esp32-streamline/commit/af416dab4e6d68fdf6ee3d1ec4e61f13b1ed9a1a))
* **firmware:** invalidate key verification on every target edit ([f8d569e](https://github.com/lutyjj/esp32-streamline/commit/f8d569efb24ff3228418e6eef207766dd4c50489))
* **firmware:** reserve the OTA worker through the reboot delay ([29a588d](https://github.com/lutyjj/esp32-streamline/commit/29a588d1182a473fef669dea2b1412ddb0b1786c))
* **firmware:** verify crash dumps after scheduler startup ([a8f7874](https://github.com/lutyjj/esp32-streamline/commit/a8f7874f846dd7cdc12b5fb16b63433bff1ee7b9))
* initialize management listener before network exposure ([59032cf](https://github.com/lutyjj/esp32-streamline/commit/59032cf3224686194f5370fdfb99321bd9a96030))
* make OTA checks and management startup failure-atomic ([b088ccc](https://github.com/lutyjj/esp32-streamline/commit/b088ccc40459a507b02f076f1c52d42709e6b03f))
* preserve bounded configuration snapshots across failed saves ([5d59f71](https://github.com/lutyjj/esp32-streamline/commit/5d59f71b0f5bd4de30d515fadb562e1a8eee5e4d))
* preserve recovery across reboot and network failures ([35cda96](https://github.com/lutyjj/esp32-streamline/commit/35cda96661583bc35a9271304eaebc32bff2ace0))
* reboot failed OTA startups and prove rollback ([6d5668c](https://github.com/lutyjj/esp32-streamline/commit/6d5668c5507be638a6de6ff2c8713baf6e5dbc50))
* **tools:** keep QEMU failure evidence readable by the caller ([61846f1](https://github.com/lutyjj/esp32-streamline/commit/61846f1c1a40ca5ce4753710f2894e5a1312f3a1))

## [0.11.2](https://github.com/lutyjj/esp32-streamline/compare/v0.11.1...v0.11.2) (2026-08-07)


### Bug Fixes

* **console:** keep the lint gate silent and e2e-proof ([e3fe7e4](https://github.com/lutyjj/esp32-streamline/commit/e3fe7e40bc2117cdc18b33f69d6b1336603d4fb3))
* **firmware:** drop the storage layout that predates generations ([c9d1200](https://github.com/lutyjj/esp32-streamline/commit/c9d12000a57c41ba8842b2fad28f5fa88bc7bbd0))
* **firmware:** give setup-mode settings writes one policy ([0d1c0ff](https://github.com/lutyjj/esp32-streamline/commit/0d1c0ff574541949cfa676ab5f441ee305b20b4e))
* **firmware:** open setup when stored state cannot be decoded ([cc26f11](https://github.com/lutyjj/esp32-streamline/commit/cc26f11d5f3cde3d85adf21a487b9e8fb3452703))
* **firmware:** report console readiness only once the API can answer ([b1b0647](https://github.com/lutyjj/esp32-streamline/commit/b1b0647aae4460a6665a38ddf1834d04197cfb87))

## [0.11.1](https://github.com/lutyjj/esp32-streamline/compare/v0.11.0...v0.11.1) (2026-08-01)


### Bug Fixes

* **console:** stop the browser prompting for credentials on unlock ([0389158](https://github.com/lutyjj/esp32-streamline/commit/038915808f1666724f8c317c12c0fa2abc524650))
* **firmware:** hold one TLS receive buffer for the whole OTA download ([741ca6a](https://github.com/lutyjj/esp32-streamline/commit/741ca6a449b21a1c8fa394f79c1f791996d1d747)), closes [#373](https://github.com/lutyjj/esp32-streamline/issues/373)

## [0.11.0](https://github.com/lutyjj/esp32-streamline/compare/v0.10.0...v0.11.0) (2026-07-31)


### ⚠ BREAKING CHANGES

* **firmware:** prove the admin key with digest auth and make the setup password device identity

### Features

* **firmware:** prove the admin key with digest auth and make the setup password device identity ([d58ed51](https://github.com/lutyjj/esp32-streamline/commit/d58ed5120913e4433785bc25e9d02efb5a6a18f2))


### Bug Fixes

* **ci:** inherit secrets when release-please chains to publish ([#369](https://github.com/lutyjj/esp32-streamline/issues/369)) ([d0fe186](https://github.com/lutyjj/esp32-streamline/commit/d0fe186255a89865599893f6065f262906f1b081))
* **firmware:** make the OTA quiesce handshake explicit and stop regenerating the setup password on a read error ([799a0ed](https://github.com/lutyjj/esp32-streamline/commit/799a0ede8d11be92c928130419513c19ea0b3b8e))
* **firmware:** make the OTA quiesce handshake explicit; stop regenerating the setup password on a read error ([#370](https://github.com/lutyjj/esp32-streamline/issues/370)) ([799a0ed](https://github.com/lutyjj/esp32-streamline/commit/799a0ede8d11be92c928130419513c19ea0b3b8e))
* **tools:** keep pytest away from the admin-key descriptor in smoke-device ([29d4b14](https://github.com/lutyjj/esp32-streamline/commit/29d4b14e0037991959c6ed195cfb754bb9390d7e))


### Performance Improvements

* **tools:** run the QEMU smoke suite in parallel with SMOKE_JOBS ([08524a1](https://github.com/lutyjj/esp32-streamline/commit/08524a12022b48f1c41fbf2b806d76f02e119cfe))

## [0.10.0](https://github.com/lutyjj/esp32-streamline/compare/v0.9.0...v0.10.0) (2026-07-31)


### Features

* **console:** read the device log from System ([7007672](https://github.com/lutyjj/esp32-streamline/commit/7007672a2fb95839cab64df3473b702caedf0c89))
* **firmware:** capture a panic's core dump and serve it over the API ([c9554d4](https://github.com/lutyjj/esp32-streamline/commit/c9554d48592098ecb500c0eb56c1262a590bbaa1))
* **firmware:** open the setup AP for one boot when a button is held at power-on ([ef4fcba](https://github.com/lutyjj/esp32-streamline/commit/ef4fcba71f0934b64c76407b5605784d2a527b99))
* **firmware:** protect the setup AP with a per-device WPA2 password ([32f5910](https://github.com/lutyjj/esp32-streamline/commit/32f5910a9f5ec16e725e59ec1f824ee30094043e))
* **firmware:** report OTA signature enforcement and name rejections ([167b63d](https://github.com/lutyjj/esp32-streamline/commit/167b63d95add1c2b56a3873426464a91b70cefe3))
* **firmware:** serve the device log at /api/logs ([d8cd049](https://github.com/lutyjj/esp32-streamline/commit/d8cd049f8705f9cd0c2af4cac6b12f748d5a40b7))
* **firmware:** shrink the OTA image by 192 KB ([bb16232](https://github.com/lutyjj/esp32-streamline/commit/bb162320b10dd250a7dee0ee13291c9dba7e26ab))
* **firmware:** store the embedded console and OpenAPI artifact gzipped ([5061547](https://github.com/lutyjj/esp32-streamline/commit/5061547f0969e1fbfcee5d80a3c92425a568b522))
* **firmware:** verify vendor RSA-3072 signatures on OTA images ([3c8aef1](https://github.com/lutyjj/esp32-streamline/commit/3c8aef1689ed07d53e4e3d012b2e7d3feda87016))
* **tools:** attribute firmware flash bytes with make firmware-size-report ([3612722](https://github.com/lutyjj/esp32-streamline/commit/361272238a1c83506bf1890c00d0ac59857216bf))


### Bug Fixes

* **firmware:** package the two-slot OTA table in the full image ([824790f](https://github.com/lutyjj/esp32-streamline/commit/824790ffdd88c4a15b9d9fc6b06d0e5a48e5dff3))
* **firmware:** pause streaming during an OTA install so it cannot panic ([#366](https://github.com/lutyjj/esp32-streamline/issues/366)) ([62a2bb5](https://github.com/lutyjj/esp32-streamline/commit/62a2bb51b510066d13d17d791601170a9330f8af)), closes [#335](https://github.com/lutyjj/esp32-streamline/issues/335)
* **firmware:** treat the log hook as a stream, not a line at a time ([07eeaec](https://github.com/lutyjj/esp32-streamline/commit/07eeaec7413ed3bfa99f48419ccffac7ab1beec0))
* **firmware:** use dynamic mbedTLS buffers so the update check survives streaming ([36bff18](https://github.com/lutyjj/esp32-streamline/commit/36bff188d5ac48d2910f383be9af1f0d2143a491)), closes [#334](https://github.com/lutyjj/esp32-streamline/issues/334)
* identify the boot a log line belongs to ([1a142ad](https://github.com/lutyjj/esp32-streamline/commit/1a142ad481cca92afa7cbc5dc7eafb8b4deadf74))

## [0.9.0](https://github.com/lutyjj/esp32-streamline/compare/v0.8.1...v0.9.0) (2026-07-23)


### Features

* **console:** raise a critical callout while audio is dropping ([9497752](https://github.com/lutyjj/esp32-streamline/commit/94977525412624749ef051ed0d9d030ecfcac8c8))
* **firmware:** count and log send stalls ([e058ec4](https://github.com/lutyjj/esp32-streamline/commit/e058ec405fa0dcad3ef9903eb2039274308da97a))


### Bug Fixes

* **firmware:** disable Nagle on the TLS PCM socket and keep the radio awake ([069f0b9](https://github.com/lutyjj/esp32-streamline/commit/069f0b96d80f10286cd8eb3e039fb834bcd1658f))
* **firmware:** keep the audio pipeline above httpd in task priority ([cb76274](https://github.com/lutyjj/esp32-streamline/commit/cb76274b69a4d9ad5c87f381dfecd811840c381c))
* **firmware:** stop status reads from spinning the stream counters ([006bc51](https://github.com/lutyjj/esp32-streamline/commit/006bc515dce8d9b2ee70e261de69e2707baf77b3))
* **firmware:** stream HTTP bodies instead of materializing them ([3e83359](https://github.com/lutyjj/esp32-streamline/commit/3e83359bbc96c4e0f3ec304ad10a43c53556ddf7))

## [0.8.1](https://github.com/lutyjj/esp32-streamline/compare/v0.8.0...v0.8.1) (2026-07-21)


### Bug Fixes

* **bridge:** bound HTTP ingress bodies and stalled progress ([#327](https://github.com/lutyjj/esp32-streamline/issues/327)) ([bc4a113](https://github.com/lutyjj/esp32-streamline/commit/bc4a113972a7aed401c8e75e4302d6a20134f1bc))
* **bridge:** close evicted pipelines and bound playout admission ([#326](https://github.com/lutyjj/esp32-streamline/issues/326)) ([3cd0434](https://github.com/lutyjj/esp32-streamline/commit/3cd0434dfd7747c5ad7055525b2d8ec243f6d8d0))
* **bridge:** reject exposed transport state files ([#322](https://github.com/lutyjj/esp32-streamline/issues/322)) ([7c18517](https://github.com/lutyjj/esp32-streamline/commit/7c1851747cbac7956e4a4f69179e9b91e26b5064))
* **bridge:** revoke live TLS sessions on transport key mutation ([#328](https://github.com/lutyjj/esp32-streamline/issues/328)) ([b4f9aaa](https://github.com/lutyjj/esp32-streamline/commit/b4f9aaa21ea14235300b326fd7cb0f148673a409))
* **ci:** publish releases only for promoted mainline commits ([#329](https://github.com/lutyjj/esp32-streamline/issues/329)) ([3a92050](https://github.com/lutyjj/esp32-streamline/commit/3a92050568933591be300da422887a7c871f881e))
* **ota:** keep custom image URLs out of diagnostics ([#325](https://github.com/lutyjj/esp32-streamline/issues/325)) ([958348b](https://github.com/lutyjj/esp32-streamline/commit/958348b526ec11bad98a0ef7f83ddf57b1dc9906))
* **tools:** keep device credentials off process metadata ([#323](https://github.com/lutyjj/esp32-streamline/issues/323)) ([ef409bd](https://github.com/lutyjj/esp32-streamline/commit/ef409bdfbc3f5302c0808a764eae8f0202aae435))

## [0.8.0](https://github.com/lutyjj/esp32-streamline/compare/v0.7.2...v0.8.0) (2026-07-20)


### Features

* **console:** button action assignment and paused-streaming recovery ([e7aaa10](https://github.com/lutyjj/esp32-streamline/commit/e7aaa1014a312afcebef12d5238884aba96f08f8))
* **console:** Playwright journey specs against the mock backends ([89fead1](https://github.com/lutyjj/esp32-streamline/commit/89fead11f2c054a2138a78b96694da3c77f2bcc0))
* **console:** stateful mock backends for both consoles ([97754e4](https://github.com/lutyjj/esp32-streamline/commit/97754e4584a09ca796ba7365863b4acb2d63ba1e))
* **firmware:** assignable button actions and streaming pause ([9db8ba2](https://github.com/lutyjj/esp32-streamline/commit/9db8ba29e57e462bb1bf3990fd72ac783d981e89))
* **firmware:** carry the canonical example device in the contract ([952057d](https://github.com/lutyjj/esp32-streamline/commit/952057de135220fb89decdc370ba89fd2b9a1c2a))
* **firmware:** gain and attenuation step actions ([cb62faf](https://github.com/lutyjj/esp32-streamline/commit/cb62faf44b1c9b6866989481e93f1f6a49186d7f))


### Bug Fixes

* **api:** declare the complete mutation outcome taxonomy per endpoint ([1ab19e7](https://github.com/lutyjj/esp32-streamline/commit/1ab19e7da8f26d9db4f098c300e0ec99e71a482e)), closes [#231](https://github.com/lutyjj/esp32-streamline/issues/231)
* **console:** carry modal, announcement, and control semantics in the primitives ([d2ce3f0](https://github.com/lutyjj/esp32-streamline/commit/d2ce3f0ce89d4b3dfb7302c725fd03f8fffb3d69))
* **console:** centralize bridge authorization at the contract boundary ([b97cb8f](https://github.com/lutyjj/esp32-streamline/commit/b97cb8f7cb4c20a4e44a611c2f37509d553d8f59))
* **console:** end open disclosures at intrinsic height ([d4d6f3f](https://github.com/lutyjj/esp32-streamline/commit/d4d6f3f0b518d8f2bb8debf0d0f004c85116ea92))
* **console:** follow live device audio in the Audio tab controls ([8d22893](https://github.com/lutyjj/esp32-streamline/commit/8d2289346d70551d07e3a9dbcd7e4cce2533b72a))
* **console:** generate curl examples that authenticate and stay contract-true ([c022baa](https://github.com/lutyjj/esp32-streamline/commit/c022baadc5e83c1736340e0a2e99eb14cc940a44))
* **console:** keep local actions usable when locked and confirm destruction ([b1c37ec](https://github.com/lutyjj/esp32-streamline/commit/b1c37ec5fc9ed85116a556068a48a8be307f1d5b))
* **console:** make custom OTA a validated source-aware transaction ([f561118](https://github.com/lutyjj/esp32-streamline/commit/f5611182325d32bb497e00d540943175c12b0c03))
* **console:** make log text readable in the default theme ([4f01cd6](https://github.com/lutyjj/esp32-streamline/commit/4f01cd65a50159ef5c084f814fe574856ccb6664))
* **console:** model device settings as a failure-aware resource ([5aa1285](https://github.com/lutyjj/esp32-streamline/commit/5aa1285d8869326c82045553c9a74485753233c7))
* **console:** put storage and clipboard behind failure-aware custody ([1feb7d0](https://github.com/lutyjj/esp32-streamline/commit/1feb7d08a2568f51b2856d952c27fa35888a9e70))
* **console:** register the stale-drop counter in the metrics fixture ([f0cf115](https://github.com/lutyjj/esp32-streamline/commit/f0cf1153ea3d1af979460076530a44ff1d824c55))
* **console:** render the recording contract with explicit resource states ([fb978e4](https://github.com/lutyjj/esp32-streamline/commit/fb978e41138cd756d4c17247da8ab12bda9086f7))
* **console:** snapshot audio profiles from live status, not stale settings ([4d76248](https://github.com/lutyjj/esp32-streamline/commit/4d76248c21998d1b288231bcaf19234206597d9a))
* **console:** treat factory reset as a setup-network handoff ([6805859](https://github.com/lutyjj/esp32-streamline/commit/6805859d444463c230c31b07a328abae2e7da709))
* **firmware:** bound in-flight packet retry to the queue's latency budget ([b79cebb](https://github.com/lutyjj/esp32-streamline/commit/b79cebb0c6d99c0987f4a0948a6441b6257eef96)), closes [#224](https://github.com/lutyjj/esp32-streamline/issues/224)
* **firmware:** expire playback and account the timeline through capture stalls ([8e5edee](https://github.com/lutyjj/esp32-streamline/commit/8e5edeedc6567f3b7b818d3ae162bf18c6677a97)), closes [#225](https://github.com/lutyjj/esp32-streamline/issues/225)
* **firmware:** keep button-press stacks off the OTA check's heap margin ([6a4693e](https://github.com/lutyjj/esp32-streamline/commit/6a4693ebe9483561aa6b78f0415647e048386cb3))
* **firmware:** validate admin keys against one exact generated shape ([21106ff](https://github.com/lutyjj/esp32-streamline/commit/21106ffcef054891dcf99ee403ed57778de45146)), closes [#229](https://github.com/lutyjj/esp32-streamline/issues/229)
* **protocol:** coalesce short capture reads into fixed 256-frame packets ([392acc8](https://github.com/lutyjj/esp32-streamline/commit/392acc802c0596caaff1c8c72ce1d955863c0b1d)), closes [#223](https://github.com/lutyjj/esp32-streamline/issues/223)
* **tools:** build the smoke admin key without scanner-visible entropy ([00e24dd](https://github.com/lutyjj/esp32-streamline/commit/00e24dd5201f0dcc565ebcc29c4bca9e66b74d5b))

## [0.7.2](https://github.com/lutyjj/esp32-streamline/compare/v0.7.1...v0.7.2) (2026-07-17)


### Bug Fixes

* **ci:** publish from the release commit, not a tag that publish creates ([eadcc5b](https://github.com/lutyjj/esp32-streamline/commit/eadcc5b305d0f1c81c57fa8da6cc9ec1073ed266))
* **ci:** resolve the release commit from the release record alone ([d2d5bf5](https://github.com/lutyjj/esp32-streamline/commit/d2d5bf533de828c432bd985f7f61c86bdc2d7677))
* **ci:** scope release-please write permissions to its job ([4f14ebf](https://github.com/lutyjj/esp32-streamline/commit/4f14ebf86e11efc8c7da054a9c871e5ed0c4ae74))

## [0.7.1](https://github.com/lutyjj/esp32-streamline/compare/v0.7.0...v0.7.1) (2026-07-17)


### Bug Fixes

* **ci:** keep QEMU smoke reruns on the attempt's images ([8c91bba](https://github.com/lutyjj/esp32-streamline/commit/8c91bbade50cad33a28010706fa6060f50ab91ba))

## [0.7.0]

### 🚀 Features
- Build byte-reproducible release images
- Rejoin Wi-Fi on its own after a network outage

### 🐛 Bug Fixes
- Make source and listener lifecycles atomic
- Harden audio calibration and profile contracts

### 📚 Documentation
- Replace leftover em dashes with plain punctuation
- Promise self-heal and a recovery form on AP fallback

## [0.6.2]

### 🚀 Features
- Assign board LED roles from the System tab
- Steer setup clients to console
- Assign roles to board LEDs
- Show device resource health
- Expose device resource telemetry

### 🐛 Bug Fixes
- The A1S status light is active-low
- Report NVS free as writable entries, harden bytes()

### ⚡ Performance
- Right-size the metrics render buffer

## [0.6.1]

### 🚀 Features
- Flows as data, and an input guide that owns passthrough
- Guide encryption setup in the shared wizard sheet
- One bridge lock, guided encryption, and a Toggle primitive
- One API token and console-switched encryption
- Add local analog output

### 🐛 Bug Fixes
- Keep an armed inline confirm where its trigger stood
- Bridge polling died after one tick; one input meter
- One name for the input meter
- Keep action rows with their section
- Consistent Encryption section, unblocked reboot wait, lock gating
- Close the guided-setup seams from the second test round
- Void a pending verification when the stream target changes
- Match esp-tls error records as they are captured
- Name the real cause of a failed TLS connection

### 🚜 Refactor
- Require the complete transport state shape

## [0.6.0]

### 🚀 Features
- Guide the whole bridge hookup with a setup wizard
- Let a parent control a Disclosure
- Let owners discard the pending PCM key
- Report secure transport failures
- Manage secure PCM transport
- Define TLS 1.3 PCM transport contract
- Authenticate PCM with TLS 1.3 PSK
- Secure PCM transport with per-device keys

### 🐛 Bug Fixes
- Declare and smoke rollback conflict as 409
- Make dismissing the one-time PSK reveal unmistakable
- Integrate secure transport with design system
- Enforce the secure TLS profile
- Size HTTP stack for key writes
- Cut over when activating transport key
- Give the New recording form a full-width action row
- Polish masthead controls and bridge recording UI

### 🚜 Refactor
- Give mutation failures typed HTTP statuses
- Make stream runtime policies host-testable
- Move calibration restore-on-cancel into the engine
- Rebuild the encryption section from the design system
- Persist the PCM PSK as its hex form
- Move admin-key replacement into a tested step
- Extract stream-target host validation
- Move audio-profile edits into tested rules
- Default transport control to one disabled listener
- Fold transport failure kinds into one handshake flag
- Use one mutually exclusive PCM listener
- Split the analysis library into purpose-named modules
- Fold bridge storage into the New recording card
- Unify the device and bridge design system

### 📚 Documentation
- Match the Recovery sub-section label
- Describe the single PCM listener
- Document encrypted PCM operation
- Choose encrypted PCM transport

## [0.5.7]

### 🚀 Features
- Drive the QEMU smoke through pytest-embedded
- Add QEMU image variant with emulated ethernet
- Add theme preference
- Add live source console
- Add boot and API smoke harness for QEMU and USB devices

### 🐛 Bug Fixes
- Complete reboot responses before restarting
- Make board state recovery-safe
- Keep recording polling resilient
- Keep repeated recording scans current

### 🚜 Refactor
- Make HTTP policies host-testable
- Split HTTP adapter by concern
- Split the device library into purpose-named modules
- Make the smoke suite device-agnostic
- Give each image variant one named boot function
- Centralize browser preferences
- Derive console from API contract

## [0.5.6]

### 🐛 Bug Fixes
- Show the firmware version with a live status dot
- Rebuild the recordings console and serve it through HA ingress

## [0.5.5]

### 🚀 Features
- Unify navigation and design system

### 🐛 Bug Fixes
- Keep recordings out of backups

### 🚜 Refactor
- Generate API client with Orval
- Simplify dependency ownership

## [0.5.4]

### 🚀 Features
- Configure recording storage
- Add recording workspace
- Expose recording API
- Add lossless recording core

### 🐛 Bug Fixes
- Preserve the upstream dependency contract
- Enforce runtime validation invariants
- Secure host-facing boundaries
- Harden recording writes
- Align API endpoint descriptions (#141)
- Arm reboot waits after acknowledgement (#140)
- Add explicit docker.io registry prefix to container images (#137)

### 🚜 Refactor
- Keep uv out of runtime images
- Normalize audio-setting vocabulary and derive console import constraints (#143)
- Separate playout and source contracts (#142)

### 📚 Documentation
- Design lossless bridge recordings
- Remove internal note from customer-facing changelog (#138)

## [0.5.3]

### 🐛 Bug Fixes
- Enforce generated changelog (#117)
- Polish API contract layout (#116)

### 📚 Documentation
- Document architecture and debt audit (#136)

## [0.5.2]

### 🚀 Features
- Derive device contract and console client (#115)
- Add status light (#114)

## [0.5.1]

### 🚀 Features
- Add source audio profiles (#111)
- Add automatic update schedules (#98)
- Share the console build (#95)
- Log source connect/disconnect via the logging module

### 🐛 Bug Fixes
- Serve manifest during development (#97)
- Don't report an OTA rollback before the device reboots (#94)

### 🚜 Refactor
- Simplify issue templates (#101)

### 📚 Documentation
- Lead with the Home Assistant add-on to Music Assistant path

## [0.5.0]

### 🚀 Features
- Adopt 4 MB flash partition layout (#90)
- Split network settings into wifi and target endpoints (#89)

## [0.4.2]

### 🐛 Bug Fixes
- Run HA add-on with Supervisor data access

### ⚡ Performance
- Read rollback availability once at boot

## [0.4.1]

### 🚀 Features
- Package bridge as Home Assistant add-on (#85)
- Drive boards from JSON descriptors with custom upload (#83)
- Resolve board preset at boot
- Drive audio pins from board descriptors (#81)
- Route codec setup through board descriptors (#80)
- Board descriptor drives capabilities, validation, and the console (#79)

### 🐛 Bug Fixes
- One honest handoff for the first join (#78)
- Make the clip callout dismissible

### 🚜 Refactor
- Small DRY cleanups from the console review
- Wizard reuses the meter row
- One KeyReveal for every admin-key handoff
- Render the transact lifecycle through one component

### 📚 Documentation
- Define the user journey as the UX contract
- Every capability is an API first
- Testing, on-device proof, journey, and privacy rules

## [0.4.0]

### 🚀 Features
- Reimplement console component
- Advertise console over mdns (#65)
- Guided input-level calibration wizard (#63)
- Configurable device name (#60)
- Apply audio settings without rebooting (#59)
- Rebuild the web console on one design system (#54)

### 🐛 Bug Fixes
- Gate locked console controls generically (#64)
- Calibrate play detection to the tracked idle level (#53)
- Keep OTA partition table when flashing over serial (#50)

### 🚜 Refactor
- Structure API paths around nouns and verbs (#61)

## [0.3.4]

### 🚀 Features
- Expose firmware prometheus metrics

### 🐛 Bug Fixes
- Require explicit Wi-Fi password changes

## [0.3.3]

### 🚀 Features
- Install pinned custom images over the air

### 🐛 Bug Fixes
- Verify unlock keys and harden the OTA flow
- Harden source selection and error reporting

## [0.3.2]

### 🚀 Features
- Support multiple TCP producers (#41)

### 🐛 Bug Fixes
- Make OTA start atomic and tolerate junk in SHA256SUMS
- Rewrite play detection with amplitude and time hysteresis

### 🚜 Refactor
- Structure the console for maintainability
- Converge components on one shared Makefile contract

### 📚 Documentation
- Require meaningful unit tests (#42)
- Rewrite for concision, active voice, and single-source facts
- Refresh to current state

## [0.3.1]

### 🚀 Features
- Generate admin key during setup (#26)
- Add browser-based firmware installer (#24)
- Add silence detection to stop idle streaming (#23)
- Separate OTA check from install and redesign the update panel (#21)
- Add bounded non-interactive serial capture

### 🐛 Bug Fixes
- Correct browser support and clean-install copy

## [0.3.0]

### 🚀 Features
- Add verified OTA firmware updates

### 🐛 Bug Fixes
- Resolve OTA update issues with SNTP sync and GitHub redirects

### 🚜 Refactor
- Extract verifying-download pipeline behind host-testable traits

### 📚 Documentation
- Add core/adapter coding standards to AGENTS.md

## [0.2.1]

### 🚀 Features
- Authenticate mutating HTTP API with a console secret (#13)

### 📚 Documentation
- Prioritize pre-built artifacts in quickstart (#15)

## [0.2.0]

### 🚜 Refactor
- Isolate component build environments (#3)

## [0.1.2]

### 🐛 Bug Fixes
- Publish one-file firmware release image (#2)

## [0.1.1]

### 🚜 Refactor
- Organize components and release flow (#1)

### 📚 Documentation
- AI attribution
- Add AGENTS.md

## [0.1.0]

### 🚀 Features
- 0.1.0
