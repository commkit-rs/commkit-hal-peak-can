use crate::{CanDevice, PeakError, enumerate};
use commkit_hal_desktop::{DeviceDescriptor, InterfaceDescriptor, InterfaceKind};
use peak_can_sys as sys;

/// One adapter, or one independently addressed controller when identity is unavailable.
#[derive(Debug)]
pub struct Device {
    pub descriptor: DeviceDescriptor,
    channels: Vec<CanDevice>,
}
impl Device {
    pub fn channels(&self) -> &[CanDevice] {
        &self.channels
    }
    pub fn channel(&self, key: &str) -> Option<&CanDevice> {
        self.descriptor
            .interfaces
            .iter()
            .position(|i| i.key == key)
            .map(|i| &self.channels[i])
    }
    /// Also accept the original PCAN-Basic handle from older workspaces.
    pub fn resolve(&self, id: &str, key: &str) -> Option<(&str, &CanDevice)> {
        if id.eq_ignore_ascii_case(&self.descriptor.id) {
            return self
                .descriptor
                .interfaces
                .iter()
                .zip(&self.channels)
                .find(|(i, _)| i.key == key)
                .map(|(i, c)| (i.key.as_str(), c));
        }
        if !key.is_empty() {
            return None;
        }
        self.descriptor
            .interfaces
            .iter()
            .zip(&self.channels)
            .find(|(_, c)| c.id().eq_ignore_ascii_case(id))
            .map(|(i, c)| (i.key.as_str(), c))
    }
}

fn guid(api: &sys::Pcan, channel: u16) -> Option<String> {
    const PCAN_DEVICE_GUID: u8 = 0x30;
    let mut bytes = [0u8; 256];
    // SAFETY: PCAN-Basic accepts uninitialized channel handles for this query
    // and writes at most the supplied byte count, including the terminator.
    let status = unsafe {
        api.CAN_GetValue(
            channel,
            PCAN_DEVICE_GUID,
            bytes.as_mut_ptr().cast(),
            bytes.len() as u32,
        )
    };
    if status != sys::PEAK_ERROR_OK {
        return None;
    }
    let value = std::str::from_utf8(&bytes[..bytes.iter().position(|&v| v == 0)?])
        .ok()?
        .trim_matches(['{', '}']);
    let digits = value.replace('-', "");
    (digits.len() == 32
        && digits.bytes().all(|b| b.is_ascii_hexdigit())
        && digits.bytes().any(|b| b != b'0'))
    .then(|| value.to_ascii_lowercase())
}

/// Group only by a persistent hardware GUID. Device IDs are user assignable.
pub fn devices() -> Result<Vec<Device>, PeakError> {
    let list = enumerate()?;
    // SAFETY: use the same PCAN-Basic provider as enumerate().
    let api = unsafe { sys::Pcan::new("PCANBasic.dll") }.ok();
    Ok(group(list, |h| api.as_ref().and_then(|api| guid(api, h))))
}
fn group(list: Vec<CanDevice>, lookup: impl Fn(u16) -> Option<String>) -> Vec<Device> {
    let mut boards: Vec<Device> = vec![];
    for channel in list {
        let identity = lookup(channel.handle());
        let (id, key, name) = match identity {
            Some(guid) => (
                format!("peak-can:guid:{guid}"),
                format!("can{}", channel.controller),
                format!("{} · 0x{:X}", channel.name, channel.handle()),
            ),
            None => (channel.id(), String::new(), channel.to_string()),
        };
        let index = boards
            .iter()
            .position(|d| d.descriptor.id == id)
            .unwrap_or_else(|| {
                boards.push(Device {
                    descriptor: DeviceDescriptor {
                        id,
                        name,
                        interfaces: vec![],
                    },
                    channels: vec![],
                });
                boards.len() - 1
            });
        let board = &mut boards[index];
        board.descriptor.interfaces.push(InterfaceDescriptor::new(
            key,
            format!("CAN{}", channel.controller),
            InterfaceKind::Can {
                fd_capable: channel.fd_capable,
            },
        ));
        board.channels.push(channel);
    }
    boards
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_by_guid_only_and_resolve_legacy_handles() {
        let controller = |handle, controller| CanDevice {
            handle,
            controller,
            name: "USB".into(),
            device_id: 0,
            fd_capable: true,
            condition: crate::ChannelConditionStatus::Available,
        };
        let boards = group(
            vec![
                controller(0x51, 0),
                controller(0x52, 1),
                controller(0x53, 0),
                controller(0x54, 1),
            ],
            |h| (h <= 0x52).then(|| "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".into()),
        );
        assert_eq!(boards.len(), 3);
        let first = &boards[0];
        assert_eq!(first.descriptor.interfaces.len(), 2);
        assert_eq!(first.channel("can0").unwrap().handle(), 0x51);
        assert_eq!(first.resolve("peak-can:0x52", "").unwrap().0, "can1");
        assert_eq!(
            first
                .resolve(&first.descriptor.id, "can1")
                .unwrap()
                .1
                .handle(),
            0x52
        );
        assert!(first.resolve("peak-can:0x53", "").is_none());
    }
}
