use commkit_link_can::{CanError, CanFrame, CanId};
use peak_can_sys as sys;

const LENGTHS: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

pub(super) fn encode(frame: &CanFrame) -> Result<sys::TPEAKMsgFD, CanError> {
    frame.validate()?;
    let (id, mut flags) = match frame.id {
        CanId::Standard(id) => (u32::from(id), sys::PEAK_MESSAGE_STANDARD),
        CanId::Extended(id) => (id, sys::PEAK_MESSAGE_EXTENDED),
    };
    if frame.fd {
        flags |= sys::PEAK_MESSAGE_FD;
    }
    if frame.brs {
        flags |= sys::PEAK_MESSAGE_BRS;
    }
    if frame.rtr {
        flags |= sys::PEAK_MESSAGE_RTR;
    }
    let len = frame.data().len();
    let dlc = LENGTHS
        .iter()
        .position(|&n| n == len)
        .ok_or(CanError::DataTooLong)?;
    let mut data = [0; 64];
    data[..len].copy_from_slice(frame.data());
    Ok(sys::TPEAKMsgFD {
        ID: id,
        MSGTYPE: flags as u8,
        DLC: dlc as u8,
        DATA: data,
    })
}

pub(super) fn decode(id: u32, flags: u8, dlc: u8, data: &[u8]) -> Result<CanFrame, CanError> {
    let flags = u32::from(flags);
    let id = if flags & sys::PEAK_MESSAGE_EXTENDED != 0 {
        CanId::Extended(id)
    } else {
        CanId::Standard(id.try_into().map_err(|_| CanError::InvalidId)?)
    };
    let len = *LENGTHS.get(usize::from(dlc)).ok_or(CanError::DataTooLong)?;
    let bytes = data.get(..len).ok_or(CanError::DataTooLong)?;
    CanFrame::new(
        id,
        flags & sys::PEAK_MESSAGE_FD != 0,
        flags & sys::PEAK_MESSAGE_BRS != 0,
        flags & sys::PEAK_MESSAGE_RTR != 0,
        bytes,
    )
}
