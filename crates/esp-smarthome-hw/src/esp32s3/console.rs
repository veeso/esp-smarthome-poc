//! The log console on both serial ports of the board.
//!
//! The firmware cannot know which USB port of the board the user monitors, so
//! every log byte goes out on UART0 and on the USB Serial/JTAG port. A USB port
//! with no reading host drops the output after a short timeout instead of
//! blocking the log.

use core::convert::Infallible;

use esp_hal::Blocking;
use esp_hal::peripherals::{GPIO19, GPIO20, GPIO43, UART0, USB_DEVICE};
use esp_hal::uart::{Config as UartConfig, UartTx};
use esp_hal::usb::usb_serial_jtag::{Config as UsbConfig, UsbSerialJtag, UsbSerialJtagTx};
use static_cell::StaticCell;

/// The console that the logger owns once [`init`] has run.
static CONSOLE: StaticCell<Console> = StaticCell::new();

/// The transmit side of the two serial ports.
struct Console {
    uart: UartTx<'static, Blocking>,
    usb: UsbSerialJtagTx<'static, Blocking>,
}

impl embedded_io::ErrorType for Console {
    type Error = Infallible;
}

impl embedded_io::Write for Console {
    /// Sends `buf` to both ports, and drops what a port refuses.
    fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        let mut uart = buf;
        while let Ok(written @ 1..) = self.uart.write(uart) {
            uart = &uart[written..];
        }
        let mut usb = buf;
        while let Ok(written @ 1..) = self.usb.write(usb) {
            usb = &usb[written..];
        }
        Ok(buf.len())
    }

    /// Pushes the buffered bytes out of both ports, and ignores their errors.
    fn flush(&mut self) -> Result<(), Self::Error> {
        let _ = self.uart.flush();
        let _ = self.usb.flush();
        Ok(())
    }
}

/// Installs the logger on UART0 and on the USB Serial/JTAG port.
///
/// `usb_d_plus` and `usb_d_minus` are the D+ and D- pins of the USB
/// Serial/JTAG PHY, and `uart_tx` is the TX pin of UART0 that the board routes
/// to its USB-to-UART bridge. The logger filters records at build time with
/// `ESP_LOG` from `.cargo/esp-config.toml`. Output logged before this call is
/// dropped.
///
/// # Panics
///
/// Panics when called a second time, because the console is already taken,
/// or when a port rejects its default configuration.
pub fn init(
    usb_device: USB_DEVICE<'static>,
    usb_d_plus: GPIO20<'static>,
    usb_d_minus: GPIO19<'static>,
    uart: UART0<'static>,
    uart_tx: GPIO43<'static>,
) {
    let (_, usb) = UsbSerialJtag::new(usb_device, usb_d_plus, usb_d_minus, UsbConfig::default())
        .expect("USB Serial/JTAG uses its default pins, GPIO20 and GPIO19")
        .split();
    let uart = UartTx::new(uart, UartConfig::default())
        .expect("UART0 accepts its default configuration")
        .with_tx(uart_tx);
    esp_log::init(CONSOLE.init(Console { uart, usb }));
}
