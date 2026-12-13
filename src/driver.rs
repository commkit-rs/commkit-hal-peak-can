use crate::{frame, timing::Timing};
use commkit_link_can::{CanBusConfig, CanBusState, CanError, CanFrame};
use peak_can_sys as sys;
use std::ptr;

// The high-level sockets omit RTR flags, channel status and queue cancellation.
pub(super) struct Channel {
    api: sys::Pcan,
    handle: u16,
    pub config: CanBusConfig,
}

pub(super) enum Event {
    Frame(CanFrame),
    Echo(CanFrame),
    Status,
}

impl Channel {
    pub fn open(handle: u16, config: CanBusConfig, timing: Timing) -> Result<Self, CanError> {
        // SAFETY: PCAN-Basic exports the Windows PCAN API bound by peak-can-sys.
        let api = unsafe { sys::Pcan::new("PCANBasic.dll") }.map_err(|_| CanError::NotOpen)?;
        if config.listen_only {
            enable(&api, handle, sys::PEAK_LISTEN_ONLY)?;
        }
        // SAFETY: the FD timing string is NUL terminated and live through initialization.
        let status = unsafe {
            match timing {
                Timing::Classic(rate) => api.CAN_Initialize(handle, rate.into(), 0, 0, 0),
                Timing::Fd(mut params) => api.CAN_InitializeFD(handle, params.as_mut_ptr().cast()),
            }
        };
        if status == sys::PEAK_ERROR_CAUTION {
            // The driver opened at a different rate. Do not use that connection.
            unsafe { api.CAN_Uninitialize(handle) };
            return Err(CanError::UnsupportedBitTiming);
        }
        check(status)?;
        let channel = Self {
            api,
            handle,
            config,
        };
        if !config.listen_only {
            enable(&channel.api, handle, sys::PEAK_ALLOW_ECHO_FRAMES)?;
        }
        Ok(channel)
    }

    pub fn state(&self) -> CanBusState {
        let status = unsafe { self.api.CAN_GetStatus(self.handle) };
        if status & sys::PEAK_ERROR_BUSOFF != 0 {
            CanBusState::BusOff
        } else if status & sys::PEAK_ERROR_BUSPASSIVE != 0 {
            CanBusState::ErrorPassive
        } else if status & !sys::PEAK_ERROR_ANYBUSERR != 0 {
            CanBusState::Closed
        } else {
            CanBusState::ErrorActive
        }
    }

    pub fn reset_queues(&self) -> Result<(), CanError> {
        check(unsafe { self.api.CAN_Reset(self.handle) })
    }

    pub fn send(&self, frame: &CanFrame) -> Result<(), CanError> {
        if self.config.listen_only {
            return Err(CanError::Unsupported);
        }
        if frame.fd && !self.config.fd_enabled {
            return Err(CanError::FdNotSupported);
        }
        let mut msg = frame::encode(frame)?;
        // SAFETY: use the message layout matching the channel's initialization mode.
        if self.config.fd_enabled {
            check(unsafe { self.api.CAN_WriteFD(self.handle, &mut msg) })
        } else {
            let mut classic = sys::TPEAKMsg {
                ID: msg.ID,
                MSGTYPE: msg.MSGTYPE,
                LEN: msg.DLC,
                DATA: [0; 8],
            };
            classic.DATA.copy_from_slice(&msg.DATA[..8]);
            check(unsafe { self.api.CAN_Write(self.handle, &mut classic) })
        }
    }

    pub fn read(&self) -> Result<Option<Event>, CanError> {
        let mut msg = sys::TPEAKMsgFD {
            ID: 0,
            MSGTYPE: 0,
            DLC: 0,
            DATA: [0; 64],
        };
        // SAFETY: PCAN writes one message. The optional timestamp pointer may be null.
        let result = if self.config.fd_enabled {
            unsafe { self.api.CAN_ReadFD(self.handle, &mut msg, ptr::null_mut()) }
        } else {
            let mut classic = sys::TPEAKMsg {
                ID: 0,
                MSGTYPE: 0,
                LEN: 0,
                DATA: [0; 8],
            };
            let result = unsafe {
                self.api
                    .CAN_Read(self.handle, &mut classic, ptr::null_mut())
            };
            msg.ID = classic.ID;
            msg.MSGTYPE = classic.MSGTYPE;
            msg.DLC = classic.LEN;
            msg.DATA[..8].copy_from_slice(&classic.DATA);
            result
        };
        if result == sys::PEAK_ERROR_QRCVEMPTY {
            return Ok(None);
        }
        let flags = u32::from(msg.MSGTYPE);
        if flags & (sys::PEAK_MESSAGE_STATUS | sys::PEAK_MESSAGE_ERRFRAME) != 0 {
            check(
                result
                    & !(sys::PEAK_ERROR_BUSLIGHT
                        | sys::PEAK_ERROR_BUSHEAVY
                        | sys::PEAK_ERROR_BUSPASSIVE),
            )?;
            return Ok(Some(Event::Status));
        }
        check(result)?;
        let frame = frame::decode(msg.ID, msg.MSGTYPE, msg.DLC, &msg.DATA)?;
        Ok(Some(if flags & sys::PEAK_MESSAGE_ECHO != 0 {
            Event::Echo(frame)
        } else {
            Event::Frame(frame)
        }))
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        unsafe { self.api.CAN_Uninitialize(self.handle) };
    }
}

fn enable(api: &sys::Pcan, handle: u16, parameter: u32) -> Result<(), CanError> {
    let mut on = sys::PEAK_PARAMETER_ON;
    check(unsafe {
        api.CAN_SetValue(
            handle,
            parameter as u8,
            (&raw mut on).cast(),
            size_of_val(&on) as u32,
        )
    })
}

fn check(status: u32) -> Result<(), CanError> {
    use sys::*;
    match status {
        PEAK_ERROR_OK => Ok(()),
        code if code & PEAK_ERROR_BUSOFF != 0 => Err(CanError::BusOff),
        code if code & (PEAK_ERROR_OVERRUN | PEAK_ERROR_QOVERRUN) != 0 => Err(CanError::Overrun),
        PEAK_ERROR_XMTFULL | PEAK_ERROR_QXMTFULL => Err(CanError::TxBusy),
        PEAK_ERROR_ILLDATA => Err(CanError::InvalidFormat),
        PEAK_ERROR_ILLPARAMVAL
        | PEAK_ERROR_ILLPARAMTYPE
        | PEAK_ERROR_ILLMODE
        | PEAK_ERROR_ILLOPERATION => Err(CanError::Unsupported),
        PEAK_ERROR_ILLHW
        | PEAK_ERROR_ILLNET
        | PEAK_ERROR_ILLCLIENT
        | PEAK_ERROR_INITIALIZE
        | PEAK_ERROR_NODRIVER
        | PEAK_ERROR_HWINUSE
        | PEAK_ERROR_NETINUSE => Err(CanError::NotOpen),
        _ => Err(CanError::TransmitFailed),
    }
}
