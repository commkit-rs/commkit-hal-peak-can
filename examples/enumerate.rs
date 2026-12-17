#[cfg(all(windows, target_pointer_width = "64"))]
fn main() -> Result<(), commkit_hal_peak_can::PeakError> {
    for device in commkit_hal_peak_can::enumerate()? {
        println!(
            "0x{:X}  {}  controller {}  device ID {}  {:?}",
            device.handle(),
            device.name,
            device.controller,
            device.device_id,
            device.condition
        );
    }
    Ok(())
}

#[cfg(not(all(windows, target_pointer_width = "64")))]
fn main() {
    eprintln!("PEAK CAN enumeration requires 64-bit Windows and PCAN-Basic.");
}
