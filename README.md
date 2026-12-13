# commkit-hal-peak-can

This crate connects Windows PEAK adapters to [commkit](https://github.com/commkit-rs/commkit) through PCAN-Basic. `enumerate()` lists attached channels, and `CanLink` sends and receives Classic CAN and CAN FD frames with software filters and transmit confirmation for ISO-TP. Run `cargo run --example enumerate` to list devices.
