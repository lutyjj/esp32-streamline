//! ESP-IDF Wi-Fi ownership and mode transitions.

use core::{
    convert::TryInto,
    ffi::CStr,
    mem::MaybeUninit,
    sync::atomic::{AtomicU16, Ordering},
};
use std::net::Ipv4Addr;

use anyhow::{anyhow, Context, Result};
use embedded_svc::wifi::{AccessPointConfiguration, AuthMethod, Configuration};
use esp_idf_svc::{
    eventloop::{EspSubscription, EspSystemEventLoop, System},
    hal::{delay::FreeRtos, modem::Modem},
    sys::{
        esp_netif_dhcp_option_id_t_ESP_NETIF_DOMAIN_NAME_SERVER,
        esp_netif_dhcp_option_mode_t_ESP_NETIF_OP_SET, esp_netif_dhcps_option,
        esp_netif_dhcps_start, esp_netif_dhcps_stop, esp_netif_dns_info_t,
        esp_netif_dns_type_t_ESP_NETIF_DNS_MAIN, esp_netif_get_handle_from_ifkey,
        esp_netif_get_ip_info, esp_netif_ip_info_t, esp_netif_is_netif_up, esp_netif_set_dns_info,
        esp_wifi_set_config, esp_wifi_set_mode, esp_wifi_set_ps, esp_wifi_sta_get_ap_info,
        wifi_ap_record_t, wifi_auth_mode_t_WIFI_AUTH_OPEN, wifi_auth_mode_t_WIFI_AUTH_WPA2_PSK,
        wifi_config_t, wifi_init_config_t, wifi_interface_t_WIFI_IF_STA, wifi_mode_t,
        wifi_mode_t_WIFI_MODE_APSTA, wifi_mode_t_WIFI_MODE_STA, wifi_ps_type_t_WIFI_PS_NONE,
        wifi_scan_method_t_WIFI_ALL_CHANNEL_SCAN, wifi_sta_config_t, EspError,
        ESP_ERR_ESP_NETIF_DHCP_ALREADY_STARTED, ESP_ERR_ESP_NETIF_DHCP_ALREADY_STOPPED,
        ESP_IPADDR_TYPE_V4, ESP_OK, WIFI_PRIVACY_ENHANCEMENTS_ENABLED,
        WIFI_RMAC_AUTO_RESET_INTERVAL,
    },
    wifi::{BlockingWifi, EspWifi, WifiEvent},
};
use streamline_core::{
    config::RuntimeConfig, identity, join_failure::JoinFailure, setup_network::SetupNetwork,
};

pub type WifiController<'d> = BlockingWifi<EspWifi<'d>>;

/// The latest station disconnect reason; zero while associated or before any
/// attempt.
static LAST_DISCONNECT_REASON: AtomicU16 = AtomicU16::new(0);

/// Record why the station last failed to join, and keep radio disconnect
/// reasons in the retained boot log without network names or access-point
/// identifiers.
pub fn observe_station_events(
    event_loop: &EspSystemEventLoop,
) -> Result<EspSubscription<'static, System>> {
    Ok(event_loop.subscribe::<WifiEvent, _>(|event| match event {
        WifiEvent::StaConnected(_) => {
            LAST_DISCONNECT_REASON.store(0, Ordering::Relaxed);
            log::info!("Wi-Fi station associated");
        }
        WifiEvent::StaDisconnected(event) => {
            LAST_DISCONNECT_REASON.store(event.reason(), Ordering::Relaxed);
            log::warn!(
                "Wi-Fi station disconnected: reason={} rssi={}",
                event.reason(),
                event.rssi()
            );
        }
        _ => {}
    })?)
}

/// Why the station's latest join attempt failed; `None` while it is associated
/// or before it has tried.
pub fn join_failure() -> Option<JoinFailure> {
    match LAST_DISCONNECT_REASON.load(Ordering::Relaxed) {
        0 => None,
        reason => Some(JoinFailure::from_reason(reason)),
    }
}

/// The driver keeps its configuration in RAM: every boot applies the saved
/// state, so the driver's own flash copy would only duplicate credentials
/// that factory reset must erase.
pub fn create<'d>(
    modem: Modem<'d>,
    system_event_loop: EspSystemEventLoop,
) -> Result<WifiController<'d>> {
    Ok(BlockingWifi::wrap(
        EspWifi::new(modem, system_event_loop.clone(), None)?,
        system_event_loop,
    )?)
}

/// `EspWifi::new` fills `wifi_init_config_t` field by field and zeroes the
/// rest, so a field esp-idf-svc does not know starts at zero, not at its
/// `WIFI_INIT_CONFIG_DEFAULT` value. Naming every field fails the build when an
/// ESP-IDF bump adds one; check its default before adding it here.
const _: fn(wifi_init_config_t) = |config| {
    let wifi_init_config_t {
        osi_funcs: _,
        wpa_crypto_funcs: _,
        static_rx_buf_num: _,
        dynamic_rx_buf_num: _,
        tx_buf_type: _,
        static_tx_buf_num: _,
        dynamic_tx_buf_num: _,
        rx_mgmt_buf_type: _,
        rx_mgmt_buf_num: _,
        cache_tx_buf_num: _,
        csi_enable: _,
        ampdu_rx_enable: _,
        ampdu_tx_enable: _,
        amsdu_tx_enable: _,
        nvs_enable: _,
        nano_enable: _,
        rx_ba_win: _,
        wifi_task_core_id: _,
        beacon_max_len: _,
        mgmt_sbuf_num: _,
        feature_caps: _,
        sta_disconnected_pm: _,
        espnow_max_encrypt_num: _,
        tx_hetb_queue_num: _,
        dump_hesigb_enable: _,
        privacy_enhancements: _,
        rmac_auto_reset_int: _,
        wifi_task_stack_size: _,
        magic: _,
    } = config;
};

/// esp-idf-svc zeroes these two fields, which matches ESP-IDF only while their
/// Kconfig options stay off.
const _: () = assert!(WIFI_PRIVACY_ENHANCEMENTS_ENABLED == 0 && WIFI_RMAC_AUTO_RESET_INTERVAL == 0);

/// Transient association or DHCP failures are common right after a reboot (the
/// access point still holds state for this MAC), and a setup-AP fallback on a
/// freshly installed OTA image triggers rollback — so one flaky attempt must
/// not decide the boot.
const CONNECT_ATTEMPTS: u32 = 3;
const CONNECT_RETRY_DELAY_MS: u32 = 2_000;

/// Bounded poll for the soft-AP address when the framework's blocking wait
/// cannot be used because the station shares the radio (recovery mode). About
/// five seconds total.
const AP_READY_POLLS: u32 = 50;
const AP_READY_POLL_INTERVAL_MS: u32 = 100;
/// Bounded poll for the station address after a recovery association attempt,
/// covering the DHCP lease. About five seconds total.
const STATION_READY_POLLS: u32 = 50;
const STATION_READY_POLL_INTERVAL_MS: u32 = 100;

/// Apply the saved home network as the station configuration, shared by the
/// initial connect and recovery. The auth mode is ESP-IDF's threshold: a
/// protected network accepts WPA2 or stronger, never an open network by the
/// same name.
///
/// Workaround: esp-idf-sys's bindings place the station's flag bits and
/// `sae_h2e_identifier` later than ESP-IDF's compiler does, so none of them can
/// be set through the bindings, and esp-idf-svc's conversion leaves the bytes
/// ESP-IDF reads as flags, such as `owe_enabled`, uninitialized. Zeroed memory,
/// as in ESP-IDF's station example, leaves every flag off.
fn set_station(config: &RuntimeConfig) -> Result<()> {
    let mut wifi_config = MaybeUninit::<wifi_config_t>::zeroed();
    // SAFETY: all-zero bytes are a valid configuration, and the fields below
    // are written in place, so no byte ESP-IDF reads is left uninitialized.
    let station = unsafe { &mut (*wifi_config.as_mut_ptr()).sta };
    copy_field(&mut station.ssid, &config.ssid).context("Wi-Fi network name")?;
    copy_field(&mut station.password, &config.password).context("Wi-Fi password")?;
    // Join the strongest access point of the network, not the first found.
    station.scan_method = wifi_scan_method_t_WIFI_ALL_CHANNEL_SCAN;
    station.threshold.authmode = if config.open_network() {
        wifi_auth_mode_t_WIFI_AUTH_OPEN
    } else {
        wifi_auth_mode_t_WIFI_AUTH_WPA2_PSK
    };
    esp_error(unsafe {
        esp_wifi_set_config(wifi_interface_t_WIFI_IF_STA, wifi_config.as_mut_ptr())
    })
    .context("configure Wi-Fi station")
}

/// The bindings place the station's first flag unit at byte 132, where ESP-IDF's
/// compiler packs it into byte 130 after the two-byte `pmf_cfg`. This fails once
/// the bindings change; then recheck whether `set_station` still needs its
/// workaround.
const _: () = assert!(core::mem::offset_of!(wifi_sta_config_t, _bitfield_1) == 132);

/// The error leaves out the value's length, which for a password is secret.
fn copy_field(field: &mut [u8], value: &str) -> Result<()> {
    let capacity = field.len();
    field
        .get_mut(..value.len())
        .ok_or_else(|| anyhow!("exceeds the driver's {capacity}-byte field"))?
        .copy_from_slice(value.as_bytes());
    Ok(())
}

fn set_mode(mode: wifi_mode_t) -> Result<()> {
    esp_error(unsafe { esp_wifi_set_mode(mode) }).context("set Wi-Fi mode")
}

/// Start the radio with modem sleep off.
///
/// ESP-IDF defaults a station to `WIFI_PS_MIN_MODEM`, which parks the radio
/// between DTIM beacons. That trades round-trip time for power: latency rises
/// into the tens of milliseconds and TCP throughput, bounded by the send window
/// over the round trip, falls below the bitrate a 48 kHz stereo capture
/// produces — so the packet queue overflows and the stream loses audio. This
/// device is mains-powered and streams continuously, so it keeps the radio
/// awake. `esp_wifi_set_ps` applies to the station and is inert in AP-only
/// setup, so every start path can share one call.
fn start_radio(wifi: &mut WifiController<'_>) -> Result<()> {
    wifi.start()?;
    esp_error(unsafe { esp_wifi_set_ps(wifi_ps_type_t_WIFI_PS_NONE) })
        .context("disable Wi-Fi power save")
}

pub fn connect_station(wifi: &mut WifiController<'_>, config: &RuntimeConfig) -> Result<()> {
    set_mode(wifi_mode_t_WIFI_MODE_STA)?;
    set_station(config)?;
    start_radio(wifi)?;

    let mut attempt = 1;
    loop {
        let connected = wifi
            .connect()
            .map_err(|error| anyhow!("Wi-Fi association failed ({}): {error}", error.code()))
            .and_then(|()| {
                wifi.wait_netif_up().map_err(|error| {
                    anyhow!(
                        "Wi-Fi address acquisition failed ({}): {error}",
                        error.code()
                    )
                })
            });
        match connected {
            Ok(()) => return Ok(()),
            Err(error) if attempt < CONNECT_ATTEMPTS => {
                log::warn!("Wi-Fi connect attempt {attempt}/{CONNECT_ATTEMPTS} failed: {error}");
                let _ = wifi.disconnect();
                FreeRtos::delay_ms(CONNECT_RETRY_DELAY_MS);
                attempt += 1;
            }
            Err(error) => {
                return Err(error.context(format!(
                    "Wi-Fi connect failed after {CONNECT_ATTEMPTS} attempts"
                )))
            }
        }
    }
}

/// Which protection the setup access point starts with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApProtection {
    /// WPA2 with the device-generated password: the default, anchoring
    /// commissioning to possession of the board or its label.
    Wpa2,
    /// Open, for one boot: the physical-presence escape hatch a held button
    /// selects when the password is unavailable. The next boot without the
    /// button locks the network again.
    OpenThisBoot,
}

/// Start the physical-presence setup network. Joining it requires the
/// password from the device's serial log, the flasher, or its label — or a
/// button held at power-on, which starts it open for this boot. The AP runs
/// only in setup and recovery, never while the device is on its home network.
pub fn start_setup_ap(
    wifi: &mut WifiController<'_>,
    network: &SetupNetwork,
    protection: ApProtection,
) -> Result<()> {
    start_ap(wifi, network, protection, None)
}

/// Start the setup AP alongside a station that keeps retrying the saved Wi-Fi.
/// A provisioned device that fell back to recovery runs both interfaces, so the
/// owner keeps a reachable console while the device rejoins its home network on
/// its own through repeated [`reconnect_station`] calls. The AP stays up whether
/// or not the station associates.
pub fn start_recovery_ap(
    wifi: &mut WifiController<'_>,
    network: &SetupNetwork,
    protection: ApProtection,
    config: &RuntimeConfig,
) -> Result<()> {
    start_ap(wifi, network, protection, Some(config))
}

fn start_ap(
    wifi: &mut WifiController<'_>,
    network: &SetupNetwork,
    protection: ApProtection,
    station: Option<&RuntimeConfig>,
) -> Result<()> {
    let (auth_method, password) = match protection {
        ApProtection::Wpa2 => (AuthMethod::WPA2Personal, network.password.as_str()),
        ApProtection::OpenThisBoot => (AuthMethod::None, ""),
    };
    let access_point = AccessPointConfiguration {
        ssid: network.ssid.as_str().try_into()?,
        ssid_hidden: false,
        auth_method,
        password: password.try_into()?,
        channel: 1,
        ..Default::default()
    };
    wifi.set_configuration(&Configuration::AccessPoint(access_point))?;
    // The station stays out of esp-idf-svc's conversion; see `set_station`.
    if let Some(config) = station {
        set_mode(wifi_mode_t_WIFI_MODE_APSTA)?;
        set_station(config)?;
    }
    start_radio(wifi)?;
    wait_access_point_ready(wifi, station.is_none())?;
    if let Err(error) = advertise_setup_dns() {
        log::warn!("setup DHCP DNS advertisement unavailable: {error:#}");
    }
    Ok(())
}

/// Wait for the soft-AP interface to obtain its address before advertising DNS.
///
/// In AP-only setup the framework's blocking wait suffices. In recovery the
/// station is configured but not yet connected, so `wait_netif_up` could block
/// on the station link; poll the AP address directly instead.
fn wait_access_point_ready(wifi: &mut WifiController<'_>, ap_only: bool) -> Result<()> {
    if ap_only {
        wifi.wait_netif_up()?;
        return Ok(());
    }
    for _ in 0..AP_READY_POLLS {
        if access_point_address().is_some() {
            return Ok(());
        }
        FreeRtos::delay_ms(AP_READY_POLL_INTERVAL_MS);
    }
    Err(anyhow!("setup AP address did not come up"))
}

/// Association and DHCP must both be live; a cached lease is not connectivity.
pub fn station_connected(wifi: &WifiController<'_>) -> bool {
    wifi.is_connected().unwrap_or(false) && station_ip().is_some()
}

/// Drive one station association attempt without tearing down the setup AP.
///
/// The station configuration is already set at boot, so this initiates
/// association in provisioned or recovery mode and reports whether
/// the station obtained an address. A failure leaves the AP up for the next
/// attempt; success means the home network is reachable again.
pub fn reconnect_station(wifi: &mut WifiController<'_>) -> bool {
    // A prior attempt may have associated but leased an address only after its
    // poll window closed; if the station now holds one, the network is back and
    // there is no need to reconnect an already-connected station.
    if station_connected(wifi) {
        return true;
    }
    if let Err(error) = wifi.connect() {
        log::info!("Wi-Fi retry did not associate: {error}");
        return false;
    }
    for _ in 0..STATION_READY_POLLS {
        if station_connected(wifi) {
            return true;
        }
        FreeRtos::delay_ms(STATION_READY_POLL_INTERVAL_MS);
    }
    false
}

/// Make the setup AP's DNS responder authoritative in every DHCP lease.
///
/// ESP-IDF can add the AP address implicitly when no DNS server is configured,
/// but an explicit option survives client and SDK differences. DHCP must be
/// stopped while its advertised DNS address is changed.
fn advertise_setup_dns() -> Result<()> {
    let netif = unsafe { esp_netif_get_handle_from_ifkey(c"WIFI_AP_DEF".as_ptr()) };
    if netif.is_null() {
        return Err(anyhow!("setup AP network interface is unavailable"));
    }

    match unsafe { esp_netif_dhcps_stop(netif) } {
        ESP_OK | ESP_ERR_ESP_NETIF_DHCP_ALREADY_STOPPED => {}
        code => return esp_error(code).context("stop setup DHCP server"),
    }

    let configured = (|| {
        let mut offer_dns = 1_u8;
        esp_error(unsafe {
            esp_netif_dhcps_option(
                netif,
                esp_netif_dhcp_option_mode_t_ESP_NETIF_OP_SET,
                esp_netif_dhcp_option_id_t_ESP_NETIF_DOMAIN_NAME_SERVER,
                (&mut offer_dns as *mut u8).cast(),
                core::mem::size_of_val(&offer_dns) as u32,
            )
        })
        .context("enable setup DHCP DNS option")?;

        let mut ip_info: esp_netif_ip_info_t = unsafe { core::mem::zeroed() };
        esp_error(unsafe { esp_netif_get_ip_info(netif, &mut ip_info) })
            .context("read setup AP address")?;
        let mut dns: esp_netif_dns_info_t = unsafe { core::mem::zeroed() };
        dns.ip.u_addr.ip4 = ip_info.ip;
        dns.ip.type_ = ESP_IPADDR_TYPE_V4 as u8;
        esp_error(unsafe {
            esp_netif_set_dns_info(netif, esp_netif_dns_type_t_ESP_NETIF_DNS_MAIN, &mut dns)
        })
        .context("set setup DHCP DNS server")
    })();

    let restarted = match unsafe { esp_netif_dhcps_start(netif) } {
        ESP_OK | ESP_ERR_ESP_NETIF_DHCP_ALREADY_STARTED => Ok(()),
        code => esp_error(code).context("restart setup DHCP server"),
    };
    configured?;
    restarted?;
    log::info!("setup DHCP advertises the AP as DNS");
    Ok(())
}

fn esp_error(code: i32) -> Result<()> {
    if code == ESP_OK {
        Ok(())
    } else {
        Err(EspError::from(code)
            .expect("ESP-IDF error code is nonzero")
            .into())
    }
}

/// Current station RSSI in dBm, or `None` when not associated.
pub fn rssi() -> Option<i32> {
    let mut record: wifi_ap_record_t = unsafe { core::mem::zeroed() };
    let code = unsafe { esp_wifi_sta_get_ap_info(&mut record) };
    (code == ESP_OK).then_some(i32::from(record.rssi))
}

/// Dotted IPv4 of the station interface, or `None` when it has no address.
pub fn station_ip() -> Option<String> {
    interface_ipv4(c"WIFI_STA_DEF").map(|address| address.to_string())
}

/// Dotted IPv4 of the soft-AP interface, or `None` when the AP is not up.
pub fn access_point_ip() -> Option<String> {
    access_point_address().map(|address| address.to_string())
}

/// IPv4 of the soft-AP interface, or `None` when the AP is not up.
pub fn access_point_address() -> Option<Ipv4Addr> {
    interface_ipv4(c"WIFI_AP_DEF")
}

/// The interface's address while it is up. `EspWifi::new` gives the soft-AP
/// interface its static address whether or not the AP ever starts; ESP-IDF
/// marks an interface up only once its driver has started it.
fn interface_ipv4(key: &CStr) -> Option<Ipv4Addr> {
    let netif = unsafe { esp_netif_get_handle_from_ifkey(key.as_ptr()) };
    if netif.is_null() || !unsafe { esp_netif_is_netif_up(netif) } {
        return None;
    }
    let mut info: esp_netif_ip_info_t = unsafe { core::mem::zeroed() };
    if unsafe { esp_netif_get_ip_info(netif, &mut info) } != ESP_OK || info.ip.addr == 0 {
        return None;
    }
    // esp_ip4_addr stores the address in network order: the first octet is the
    // least-significant byte on this little-endian target.
    Some(Ipv4Addr::from(info.ip.addr.to_le_bytes()))
}

pub fn device_suffix() -> Result<String> {
    Ok(identity::setup_suffix(default_mac()?))
}

pub fn mdns_hostname() -> Result<String> {
    Ok(identity::mdns_hostname(default_mac()?))
}

fn default_mac() -> Result<[u8; 6]> {
    let mut mac = [0_u8; 6];
    let code = unsafe { esp_idf_svc::sys::esp_efuse_mac_get_default(mac.as_mut_ptr()) };
    if code != esp_idf_svc::sys::ESP_OK {
        return Err(esp_idf_svc::sys::EspError::from(code).unwrap().into());
    }
    Ok(mac)
}
