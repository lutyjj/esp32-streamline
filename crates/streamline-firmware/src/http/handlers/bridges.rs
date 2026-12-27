//! Bridge discovery handler.

use anyhow::Result;
use streamline_core::{api, mode::Mode};

use super::super::{
    Request,
    responses::{json_response, unavailable},
};
use crate::device::Device;

pub(super) fn list_bridges(request: Request<'_, '_>, device: &Device) -> Result<()> {
    let Some(mdns) = &device.mdns else {
        // mDNS runs only on the home network, where it can also fail to start.
        let reason = if device.mode == Mode::Provisioned {
            "mDNS did not start; see the device log"
        } else {
            "bridge discovery needs the home network"
        };
        return unavailable(request, reason);
    };
    let found = mdns.lock().expect("mDNS lock poisoned").bridges();
    match found {
        Ok(bridges) => json_response(request, 200, &api::BridgesResponse { bridges }),
        Err(error) => {
            log::warn!("bridge discovery failed: {error:#}");
            unavailable(request, "bridge discovery failed")
        }
    }
}
