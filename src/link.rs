use crate::{
    CanDevice,
    driver::{Channel, Event},
    timing::timing,
};
use commkit::{ConfigurableLink, DataLink};
use commkit_link_can::{
    CanBusConfig, CanBusState, CanDataLink, CanError, CanErrorCounters, CanFilter,
    CanFilterBackend, CanFilterError, CanFrame, CanRxQueueId, CanRxQueues, TrackedCan,
};
use std::collections::VecDeque;

const RX_CAPACITY: usize = 4096;

fn matches(filters: &[CanFilter], frame: &CanFrame) -> bool {
    !frame.rtr && filters.iter().any(|filter| filter.matches(frame.id))
}

fn echo_matches(tx: CanFrame, echo: CanFrame) -> bool {
    tx == echo || (tx.rtr && echo.rtr && tx.id == echo.id && tx.data().len() == echo.data().len())
}

pub struct CanLink {
    handle: u16,
    fd_capable: bool,
    channel: Option<Channel>,
    pending: Option<CanFrame>,
    tracked: bool,
    received: VecDeque<CanFrame>,
    filters: Option<Vec<CanFilter>>,
    staged: Vec<CanFilter>,
}

impl CanLink {
    /// Starts closed. Receive all frames until a filter manager commits a subscription set.
    pub fn new(device: &CanDevice) -> Self {
        Self {
            handle: device.handle(),
            fd_capable: device.fd_capable,
            channel: None,
            pending: None,
            tracked: false,
            received: VecDeque::new(),
            filters: None,
            staged: Vec::new(),
        }
    }

    fn channel(&self) -> Result<&Channel, CanError> {
        self.channel.as_ref().ok_or(CanError::NotOpen)
    }

    fn require_idle(&mut self) -> Result<(), CanError> {
        if self.tracked || (self.pending.is_some() && !self.poll_tx()?) {
            return Err(CanError::TxBusy);
        }
        Ok(())
    }

    // Echoes and incoming frames share one PCAN queue. Preserve RX while polling TX.
    fn pump(&mut self, wait_for_echo: bool) -> Result<(), CanError> {
        for _ in 0..32 {
            match self.channel()?.read()? {
                None => break,
                Some(Event::Status) => continue,
                Some(Event::Echo(frame)) => {
                    if self.pending.is_some_and(|tx| echo_matches(tx, frame)) {
                        self.pending = None;
                        if wait_for_echo {
                            break;
                        }
                    }
                }
                Some(Event::Frame(frame)) => {
                    if let Some(filters) = &self.filters
                        && !matches(filters, &frame)
                    {
                        continue;
                    }
                    if self.received.len() == RX_CAPACITY {
                        return Err(CanError::Overrun);
                    }
                    self.received.push_back(frame);
                    if !wait_for_echo {
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

impl DataLink for CanLink {
    type Packet = CanFrame;
    type PhysicalConfig = CanBusConfig;
    type Error = CanError;

    fn send(&mut self, packet: &CanFrame) -> Result<(), CanError> {
        self.require_idle()?;
        self.channel()?.send(packet)?;
        self.pending = Some(*packet);
        Ok(())
    }

    fn recv(&mut self) -> Result<Option<CanFrame>, CanError> {
        if self.received.is_empty() {
            self.pump(false)?;
        }
        Ok(self.received.pop_front())
    }
}

impl CanRxQueues for CanLink {
    fn queue_count(&self) -> usize {
        1
    }

    fn recv_queue(&mut self, queue: CanRxQueueId) -> Result<Option<CanFrame>, CanError> {
        match queue.0 {
            0 => self.recv(),
            _ => Err(CanError::Unsupported),
        }
    }
}

impl TrackedCan for CanLink {
    fn send_tracked(&mut self, frame: &CanFrame) -> Result<(), CanError> {
        self.send(frame)?;
        self.tracked = true;
        Ok(())
    }

    fn poll_tx(&mut self) -> Result<bool, CanError> {
        self.channel()?;
        if self.pending.is_some()
            && let Err(error) = self.pump(true)
        {
            self.abort_tracked();
            return Err(error);
        }
        if self.pending.is_none() {
            self.tracked = false;
        }
        Ok(self.pending.is_none())
    }

    /// PCAN resets both driver queues when cancelling an outstanding transmission.
    fn abort_tracked(&mut self) {
        self.tracked = false;
        if self.pending.take().is_some()
            && let Some(channel) = &self.channel
            && channel.reset_queues().is_err()
        {
            self.channel = None;
            self.received.clear();
        }
    }
}

impl CanDataLink for CanLink {
    fn open(&mut self, config: &CanBusConfig) -> Result<(), CanError> {
        if self.channel.is_some() {
            return self.apply_config(config);
        }
        let timing = timing(config, self.fd_capable)?;
        self.channel = Some(Channel::open(self.handle, *config, timing)?);
        Ok(())
    }

    fn close(&mut self) -> Result<(), CanError> {
        self.abort_tracked();
        self.channel = None;
        self.received.clear();
        Ok(())
    }

    fn state(&self) -> CanBusState {
        self.channel
            .as_ref()
            .map_or(CanBusState::Closed, Channel::state)
    }

    /// PCAN-Basic exposes bus state but no live TEC/REC values.
    fn error_counters(&self) -> CanErrorCounters {
        CanErrorCounters::default()
    }
}

impl ConfigurableLink for CanLink {
    fn verify_config(&self, config: &CanBusConfig) -> Result<(), CanError> {
        timing(config, self.fd_capable).map(|_| ())
    }

    fn apply_config(&mut self, config: &CanBusConfig) -> Result<(), CanError> {
        let previous = self.channel()?.config;
        self.require_idle()?;
        if *config == previous {
            return Ok(());
        }
        self.verify_config(config)?;
        self.close()?;
        if let Err(error) = self.open(config) {
            self.open(&previous)?;
            return Err(error);
        }
        Ok(())
    }
}

impl CanFilterBackend for CanLink {
    fn begin(&mut self) {
        self.staged.clear();
    }

    fn add(&mut self, filter: CanFilter) -> Result<(), CanFilterError> {
        if !filter.is_valid() {
            return Err(CanFilterError::InvalidFilter);
        }
        self.staged.push(filter);
        Ok(())
    }

    fn commit(&mut self) -> Result<(), CanFilterError> {
        let filters = self.filters.get_or_insert_default();
        std::mem::swap(filters, &mut self.staged);
        self.received.retain(|frame| matches(filters, frame));
        self.staged.clear();
        Ok(())
    }

    fn abort(&mut self) {
        self.staged.clear();
    }
}
