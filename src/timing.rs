use commkit_link_can::{CanBusConfig, CanError};
use peak_can::socket::{Baudrate, CanFdBitTiming};

pub(super) enum Timing {
    Classic(Baudrate),
    Fd(String),
}

pub(super) fn timing(config: &CanBusConfig, fd_capable: bool) -> Result<Timing, CanError> {
    use CanError::UnsupportedBitTiming;
    if !config.fd_enabled {
        if config.fd_baud_rate.is_some() {
            return Err(CanError::InvalidFormat);
        }
        return Ok(Timing::Classic(match config.baud_rate {
            1_000_000 => Baudrate::Baud1M,
            800_000 => Baudrate::Baud800K,
            500_000 => Baudrate::Baud500K,
            250_000 => Baudrate::Baud250K,
            125_000 => Baudrate::Baud125K,
            100_000 => Baudrate::Baud100K,
            95_000 | 95_238 => Baudrate::Baud95K,
            83_000 | 83_333 => Baudrate::Baud83K,
            50_000 => Baudrate::Baud50K,
            47_000 | 47_619 => Baudrate::Baud47K,
            33_000 | 33_333 => Baudrate::Baud33K,
            20_000 => Baudrate::Baud20K,
            10_000 => Baudrate::Baud10K,
            5_000 => Baudrate::Baud5K,
            _ => return Err(UnsupportedBitTiming),
        }));
    }
    if !fd_capable {
        return Err(CanError::FdNotSupported);
    }
    let data = config.fd_baud_rate.unwrap_or(config.baud_rate);
    if data < config.baud_rate {
        return Err(UnsupportedBitTiming);
    }
    let (nom_brp, nom_tseg1, nom_tseg2) = phase(config.baud_rate)?;
    let (data_brp, data_tseg1, data_tseg2) = phase(data)?;
    CanFdBitTiming::new(
        nom_brp,
        1,
        nom_tseg1.into(),
        nom_tseg2,
        data_brp,
        1,
        data_tseg1,
        data_tseg2,
    )
    .map_err(|_| UnsupportedBitTiming)?;
    Ok(Timing::Fd(format!(
        "f_clock_mhz=80,nom_brp={nom_brp},nom_tseg1={nom_tseg1},nom_tseg2={nom_tseg2},nom_sjw=1,\
         data_brp={data_brp},data_tseg1={data_tseg1},data_tseg2={data_tseg2},data_sjw=1\0"
    )))
}

// Exact rates at 80 MHz, preferring an 80% sample point.
fn phase(rate: u32) -> Result<(u16, u8, u8), CanError> {
    for quanta in [20u8, 16, 10, 8, 5] {
        let divisor = u64::from(rate) * u64::from(quanta);
        if divisor != 0 && 80_000_000 % divisor == 0 && 80_000_000 / divisor <= 1024 {
            let tseg2 = (quanta + 2) / 5;
            return Ok(((80_000_000 / divisor) as u16, quanta - tseg2 - 1, tseg2));
        }
    }
    Err(CanError::UnsupportedBitTiming)
}
