#![cfg(all(windows, target_pointer_width = "64"))]

mod device;
mod driver;
mod frame;
mod link;
mod timing;
pub use device::{Device, devices};

pub use link::CanLink;
pub use peak_can::{error::CanError as PeakError, hw::ChannelConditionStatus};

#[derive(Debug)]
pub struct CanDevice {
    handle: u16,
    pub name: String,
    pub device_id: u32,
    pub controller: u8,
    pub fd_capable: bool,
    pub condition: ChannelConditionStatus,
}

impl CanDevice {
    pub fn id(&self) -> String {
        format!("peak-can:0x{:X}", self.handle)
    }

    pub fn handle(&self) -> u16 {
        self.handle
    }
}

impl std::fmt::Display for CanDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "CAN   0x{:X}  {}  controller {}  {:?}",
            self.handle, self.name, self.controller, self.condition
        )
    }
}

/// List attached PCAN channels without opening them.
pub fn enumerate() -> Result<Vec<CanDevice>, PeakError> {
    use peak_can::hw;
    if hw::attached_channels_count()? == 0 {
        return Ok(Vec::new());
    }
    let mut devices = Vec::new();
    for channel in hw::attached_channels()? {
        let info = channel.channel_information;
        if info.channel_handle == 0 {
            continue;
        }
        devices.push(CanDevice {
            handle: info.channel_handle,
            name: channel.device_name(),
            device_id: info.device_id,
            controller: info.controller_number,
            fd_capable: channel.is_fd_capable(),
            condition: info
                .channel_condition
                .try_into()
                .unwrap_or(ChannelConditionStatus::Unavailable),
        });
    }
    devices.sort_by_key(CanDevice::handle);
    Ok(devices)
}
