//! The captive portal of the setup network: its DNS answers names with the address of the
//! console, so that a phone opens the console by itself.

use std::{
    net::{Ipv4Addr, UdpSocket},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};

const DNS_PORT: u16 = 53;
const PACKET_BYTES: usize = 512;
/// The third byte of a DNS header holds the flag for an authoritative answer.
const FLAGS: usize = 2;
const AUTHORITATIVE: u8 = 0x04;
const TASK_STACK_BYTES: usize = 4_096;
const TTL: Duration = Duration::from_mins(1);

/// The address of the setup console, where the portal sends every browser.
pub fn console_url(address: Ipv4Addr) -> String {
    format!("http://{address}/")
}

/// Answer names until the device restarts, which every setup ends with.
pub fn start(address: Ipv4Addr) -> Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, DNS_PORT))
        .context("bind setup DNS responder to UDP port 53")?;
    thread::Builder::new()
        .name("portal-dns".to_owned())
        .stack_size(TASK_STACK_BYTES)
        .spawn(move || serve(&socket, address))
        .context("spawn setup DNS responder")?;
    Ok(())
}

fn serve(socket: &UdpSocket, address: Ipv4Addr) {
    let mut request = [0; PACKET_BYTES];
    let mut response = [0; PACKET_BYTES];
    loop {
        let (length, peer) = match socket.recv_from(&mut request) {
            Ok(received) => received,
            Err(error) => {
                log::warn!("setup DNS responder stopped: {error}");
                return;
            }
        };
        // Two servers that answer each other never stop, and neither does one that answers itself.
        if peer.port() == DNS_PORT {
            continue;
        }
        // A line per query would push the setup lines out of the device log.
        match edge_captive::reply(&request[..length], &address.octets(), TTL, &mut response) {
            Ok(length) => {
                // Without it, a resolver takes the empty answer for an IPv6 address as a failure
                // and asks again.
                response[FLAGS] |= AUTHORITATIVE;
                if let Err(error) = socket.send_to(&response[..length], peer) {
                    log::warn!("could not answer setup DNS query from {peer}: {error}");
                }
            }
            Err(error) => log::debug!("ignored setup DNS query from {peer}: {error}"),
        }
    }
}
