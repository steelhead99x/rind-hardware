// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! ELRS-auth costs of rind's portable backend on an STM32F411 (Cortex-M4F,
//! 100 MHz), printed as `RB:` JSON lines over USB CDC-ACM.
//!
//! The shape matches the nRF52840 port: no OS, `embedded-alloc`, DWT cycle
//! counter, embassy USB on an interrupt executor, each line flushed before
//! the next timed region. The chip has no hardware RNG; see `board.rs`.
//! This image replaces whatever is in the 512 KB flash, including
//! Betaflight. It does not configure motor pins. Do not flash it until
//! the board's owner says so.

#![no_std]
#![no_main]

#[macro_use]
extern crate alloc;

#[cfg(feature = "_crypto")]
mod benches;
mod board;
#[cfg(feature = "_crypto")]
mod kat;
mod usb;

use core::sync::atomic::{AtomicUsize, Ordering};

static HEAP: embedded_alloc::LlffHeap = embedded_alloc::LlffHeap::empty();

/// The heap, plus its high-water mark for the done record.
struct PeakTracking;
static HEAP_PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards to `HEAP`, which upholds `GlobalAlloc`'s contract.
unsafe impl core::alloc::GlobalAlloc for PeakTracking {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        // SAFETY: the caller's layout, passed on.
        let p = unsafe { HEAP.alloc(layout) };
        HEAP_PEAK.fetch_max(HEAP.used(), Ordering::Relaxed);
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: core::alloc::Layout) {
        // SAFETY: `ptr` came from `alloc` above with this layout.
        unsafe { HEAP.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: PeakTracking = PeakTracking;

/// 32 KB. The F411 has 128 KB of SRAM; flip-link gives the rest to the stack.
/// The nRF52840 images use 96 KB because ML-KEM needs it. These operations do not.
const HEAP_SIZE: usize = 32 * 1024;

#[cortex_m_rt::entry]
fn main() -> ! {
    {
        use core::mem::MaybeUninit;
        static mut MEMORY: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];
        // SAFETY: runs once, before anything allocates; MEMORY is used only here.
        unsafe { HEAP.init(&raw mut MEMORY as usize, HEAP_SIZE) }
    }
    let pins = board::init();
    board::probe_rng();
    board::enable_fault_reports();
    usb::start(pins);
    usb::wait_for_host();

    criterion::set_output(usb::write_and_flush);
    criterion::set_clock(board::cycles);
    let regs = board::clock_regs();
    let cpu_hz = if regs.sysclk_hz == 0 {
        board::CPU_HZ
    } else {
        u64::from(regs.sysclk_hz)
    };
    criterion::set_config(criterion::Config {
        cpu_hz,
        warm_up_cycles: cpu_hz / 5,
        sample_cycles: cpu_hz / 500,
        samples: 51,
        min_samples: 11,
        max_measure_cycles: cpu_hz * 2,
    });

    criterion::emit(&format!(
        concat!(
            "{{\"type\":\"start\",\"chip\":\"stm32f411\",\"board\":\"emax-tinyhawk\",",
            "\"image\":\"{}\",\"cpu_hz\":{},\"cpu_hz_nominal\":{},\"sysclk_hz\":{},",
            "\"usb_hz\":{},\"rind_backend\":\"portable\",\"rind\":\"d7f03362879a1d263a788dc061a7bc4f9e554e3b\",",
            "\"profile\":\"{}\",\"flash_acr\":\"{:#x}\",\"rcc_cr\":\"{:#x}\",",
            "\"pllcfgr\":\"{:#x}\",\"plli2scfgr\":\"{:#x}\",\"dckcfgr\":\"{:#x}\",",
            "\"cfgr\":\"{:#x}\",\"heap\":{},\"rng\":\"splitmix64\"}}"
        ),
        image_name(),
        cpu_hz,
        board::CPU_HZ,
        regs.sysclk_hz,
        regs.usb_hz,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        regs.flash_acr,
        regs.cr,
        regs.pllcfgr,
        regs.plli2scfgr,
        regs.dckcfgr,
        regs.cfgr,
        HEAP_SIZE,
    ));

    run();
}

fn image_name() -> &'static str {
    match (
        cfg!(feature = "hmac"),
        cfg!(feature = "chacha20poly1305"),
        cfg!(feature = "aes_gcm"),
        cfg!(feature = "x25519"),
        cfg!(feature = "hkdf"),
    ) {
        (true, true, true, true, true) => "elrs",
        (true, false, false, false, false) => "hmac",
        (false, true, false, false, false) => "chacha20poly1305",
        (false, false, true, false, false) => "aes_gcm",
        (false, false, false, true, false) => "x25519",
        (false, false, false, false, true) => "hkdf",
        (false, false, false, false, false) => "harness",
        _ => "mixed",
    }
}

#[cfg(feature = "_crypto")]
fn run() -> ! {
    use alloc::vec::Vec;
    let mut failed: Vec<&str> = Vec::new();
    let mut check = |name: &'static str, result: Result<(), &'static str>| {
        if let Err(what) = result {
            failed.push(name);
            criterion::emit(&format!(
                "{{\"type\":\"kat\",\"primitive\":\"{name}\",\"ok\":false,\"what\":\"{what}\"}}"
            ));
        } else {
            criterion::emit(&format!(
                "{{\"type\":\"kat\",\"primitive\":\"{name}\",\"ok\":true}}"
            ));
        }
    };
    #[cfg(feature = "hmac")]
    check("hmac", kat::hmac());
    #[cfg(feature = "chacha20poly1305")]
    check("chacha20poly1305", kat::chacha());
    #[cfg(feature = "aes_gcm")]
    check("aes_gcm", kat::aes_gcm());
    #[cfg(feature = "x25519")]
    check("x25519", kat::x25519());
    #[cfg(feature = "hkdf")]
    check("hkdf", kat::hkdf());

    benches::run(&failed);
    criterion::emit(&format!(
        "{{\"type\":\"done\",\"heap_used_max\":{}}}",
        HEAP_PEAK.load(Ordering::Relaxed)
    ));
    loop {
        cortex_m::asm::wfi();
    }
}

#[cfg(not(feature = "_crypto"))]
fn run() -> ! {
    criterion::emit(&format!(
        "{{\"type\":\"done\",\"heap_used_max\":{}}}",
        HEAP_PEAK.load(Ordering::Relaxed)
    ));
    loop {
        cortex_m::asm::wfi();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    use core::fmt::Write;
    let mut msg = heapless_line::Line::new();
    let _ = write!(msg, "{info}");
    usb::emergency_write(msg.as_str());
    board::enter_bootloader()
}

/// A fixed buffer for the panic message: the heap may be what failed.
pub mod heapless_line {
    pub struct Line {
        buf: [u8; 256],
        len: usize,
    }

    impl Line {
        pub const fn new() -> Self {
            Self {
                buf: [0; 256],
                len: 0,
            }
        }

        pub fn as_str(&self) -> &str {
            core::str::from_utf8(&self.buf[..self.len]).unwrap_or("panic")
        }
    }

    impl Default for Line {
        fn default() -> Self {
            Self::new()
        }
    }

    impl core::fmt::Write for Line {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            for &b in s.as_bytes() {
                if self.len < self.buf.len() && b != b'"' && b != b'\\' && b >= 0x20 {
                    self.buf[self.len] = b;
                    self.len += 1;
                }
            }
            Ok(())
        }
    }
}
