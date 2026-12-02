// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! USB CDC-ACM for the `RB:` lines, on OTG_FS pins PA12 (D+) and PA11 (D-).
//!
//! The stack runs on an interrupt executor, so it answers the host while a
//! benchmark runs in thread mode, but [`write_and_flush`] returns only once
//! the host has every byte, so no transfer overlaps a timed region. Closing
//! the port after opening it at 1200 baud jumps to the ROM DFU bootloader;
//! the same at 300 baud resets the firmware. The run starts only once the
//! host sends [`GO`].
//!
//! VBUS sensing stays off. On the Tinyhawk, PA9 is a timer and UART pin, not
//! a VBUS input, and the board is USB-powered.

use core::sync::atomic::{AtomicBool, Ordering};
use embassy_executor::InterruptExecutor;
use embassy_stm32::interrupt::{self, InterruptExt, Priority};
use embassy_stm32::peripherals;
use embassy_stm32::usb::{Driver, InterruptHandler};
use embassy_stm32::{Peri, bind_interrupts};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::pipe::Pipe;
use embassy_usb::Builder;
use embassy_usb::class::cdc_acm::{CdcAcmClass, ControlChanged, Receiver, Sender, State};
use static_cell::StaticCell;

use crate::board::UsbPins;

bind_interrupts!(struct Irqs {
    OTG_FS => InterruptHandler<peripherals::USB_OTG_FS>;
});

type UsbDriver = Driver<'static, peripherals::USB_OTG_FS>;

static EXECUTOR: InterruptExecutor = InterruptExecutor::new();
static OUT: Pipe<CriticalSectionRawMutex, 2048> = Pipe::new();
static CONNECTED: AtomicBool = AtomicBool::new(false);
/// Set while the host holds DTR, that is, has the port open.
static DTR: AtomicBool = AtomicBool::new(false);
/// What the capture host sends to start the run.
pub const GO: &[u8] = b"rind-bench:go\n";
static GO_SEEN: AtomicBool = AtomicBool::new(false);
/// Set while the writer holds bytes it has taken from `OUT` but not sent.
static SENDING: AtomicBool = AtomicBool::new(false);

#[cortex_m_rt::interrupt]
unsafe fn USART6() {
    // SAFETY: the executor's interrupt, as `InterruptExecutor` requires.
    unsafe { EXECUTOR.on_interrupt() }
}

pub fn start(pins: UsbPins) {
    // F411 has no software-only interrupt. USART6 is free: its peripheral
    // interrupt enable is never set, and the executor only software-pends
    // the vector. USB's own IRQ is OTG_FS, at a higher priority, so the
    // driver ISR preempts the executor.
    interrupt::OTG_FS.set_priority(Priority::P4);
    interrupt::USART6.set_priority(Priority::P6);
    let spawner = EXECUTOR.start(interrupt::USART6);
    spawner.spawn(usb_main(pins.usb, pins.dp, pins.dm).unwrap());
}

/// Builds the device on the USB executor itself, since its parts are not
/// `Send`, then runs it, the writer, and the 1200-baud watch together.
#[embassy_executor::task]
async fn usb_main(
    usb: Peri<'static, peripherals::USB_OTG_FS>,
    dp: Peri<'static, peripherals::PA12>,
    dm: Peri<'static, peripherals::PA11>,
) {
    static EP_OUT: StaticCell<[u8; 256]> = StaticCell::new();
    let mut config = embassy_stm32::usb::Config::default();
    config.vbus_detection = false;
    let driver = Driver::new_fs(usb, Irqs, dp, dm, EP_OUT.init([0; 256]), config);

    let mut config = embassy_usb::Config::new(0x1209, 0x0001);
    config.manufacturer = Some("rind-bench");
    config.product = Some("rind-bench STM32F411");
    config.serial_number = Some("rind-bench");
    config.max_power = 100;
    config.max_packet_size_0 = 64;

    static CONFIG_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static BOS_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static STATE: StaticCell<State<'static>> = StaticCell::new();
    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESC.init([0; 256]),
        BOS_DESC.init([0; 256]),
        &mut [],
        CONTROL_BUF.init([0; 64]),
    );
    let class = CdcAcmClass::new(&mut builder, STATE.init(State::new()), 64);
    let mut usb = builder.build();
    let (sender, receiver, control) = class.split_with_control();
    embassy_futures::join::join3(usb.run(), writer(sender), touch(receiver, control)).await;
}

async fn writer(mut sender: Sender<'static, UsbDriver>) {
    let mut buf = [0u8; 64];
    loop {
        sender.wait_connection().await;
        CONNECTED.store(true, Ordering::Release);
        loop {
            let n = OUT.read(&mut buf).await;
            SENDING.store(true, Ordering::Release);
            let ok = sender.write_packet(&buf[..n]).await.is_ok();
            // A full packet leaves the transfer open; end it if nothing follows.
            if ok && n == 64 && OUT.is_empty() {
                let _ = sender.write_packet(&[]).await;
            }
            SENDING.store(false, Ordering::Release);
            if !ok {
                CONNECTED.store(false, Ordering::Release);
                break;
            }
        }
    }
}

/// Tracks DTR, and when the host drops it jumps to the ROM DFU if the port
/// is at 1200 baud or restarts the firmware if it is at 300 baud. Also
/// watches what the host sends for [`GO`].
async fn touch(mut receiver: Receiver<'static, UsbDriver>, control: ControlChanged<'static>) {
    use embassy_futures::select::{Either, select};
    let mut buf = [0u8; 64];
    let mut matched = 0;
    loop {
        let read = match select(control.control_changed(), receiver.read_packet(&mut buf)).await {
            Either::First(()) => None,
            Either::Second(r) => Some(r),
        };
        match read {
            None => {
                let dtr = control.dtr();
                DTR.store(dtr, Ordering::Release);
                match (receiver.line_coding().data_rate(), dtr) {
                    (1200, false) => crate::board::enter_bootloader(),
                    (300, false) => cortex_m::peripheral::SCB::sys_reset(),
                    _ => {}
                }
            }
            Some(Ok(n)) => {
                for &b in &buf[..n] {
                    matched = if b == GO[matched] {
                        matched + 1
                    } else {
                        usize::from(b == GO[0])
                    };
                    if matched == GO.len() {
                        GO_SEEN.store(true, Ordering::Release);
                        matched = 0;
                    }
                }
            }
            Some(Err(_)) => receiver.wait_connection().await,
        }
    }
}

fn host_ready() -> bool {
    CONNECTED.load(Ordering::Acquire)
        && DTR.load(Ordering::Acquire)
        && GO_SEEN.load(Ordering::Acquire)
}

/// Blocks until a host has the port open and has sent [`GO`].
pub fn wait_for_host() {
    while !host_ready() {
        cortex_m::asm::wfi();
    }
}

/// Queues `s` and returns once the host has taken all of it.
pub fn write_and_flush(s: &str) {
    let mut bytes = s.as_bytes();
    while !bytes.is_empty() {
        match OUT.try_write(bytes) {
            Ok(n) => bytes = &bytes[n..],
            Err(_) => cortex_m::asm::wfi(),
        }
    }
    while !OUT.is_empty() || SENDING.load(Ordering::Acquire) {
        cortex_m::asm::wfi();
    }
}

/// For the panic handler: queue what fits and give USB a moment to send it.
pub fn emergency_write(msg: &str) {
    let _ = OUT.try_write(b"RB:{\"type\":\"panic\",\"message\":\"");
    let _ = OUT.try_write(msg.as_bytes());
    let _ = OUT.try_write(b"\"}\n");
    let start = crate::board::cycles();
    while !OUT.is_empty()
        && crate::board::cycles().wrapping_sub(start) < crate::board::CPU_HZ as u32
    {}
    let start = crate::board::cycles();
    while crate::board::cycles().wrapping_sub(start) < crate::board::CPU_HZ as u32 / 2 {}
}
