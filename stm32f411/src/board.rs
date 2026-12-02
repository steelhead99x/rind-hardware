// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! The STM32F411 underneath the benchmarks: the 100 MHz clock, the DWT
//! cycle counter, the flash accelerator, and the jump back to the ROM
//! DFU bootloader.
//!
//! The Emax Tinyhawk target `EMAX_TINYHAWKF4SX1280` (betaflight/config)
//! sets `SYSTEM_HSE_MHZ 8` and `FC_TARGET_MCU STM32F411`. USB full-speed
//! needs 48 MHz. One PLL cannot divide to both 100 MHz and 48 MHz, so
//! SYSCLK is the main PLL at 100 MHz and the USB clock is PLLI2S Q.
//! Register fields are RM0383 (STM32F411), RCC and FLASH chapters.

use embassy_stm32::gpio::{Level, Output, Speed};
use embassy_stm32::peripherals;
use embassy_stm32::rcc;
use embassy_stm32::time::Hertz;
use embassy_stm32::{Config, Peri};

/// Nominal CPU clock. The start record also prints the readback from RCC.
pub const CPU_HZ: u64 = 100_000_000;

/// HSE on this board, from Betaflight's `SYSTEM_HSE_MHZ`.
const HSE_HZ: u32 = 8_000_000;

/// What [`init`] hands to USB. Every other pin stays in its reset state
/// (input). Motor, SPI, and radio pins are not configured.
pub struct UsbPins {
    pub usb: Peri<'static, peripherals::USB_OTG_FS>,
    pub dp: Peri<'static, peripherals::PA12>,
    pub dm: Peri<'static, peripherals::PA11>,
}

/// 8 MHz HSE to 100 MHz SYSCLK, PLLI2S Q to 48 MHz for USB, ART on, DWT on.
/// Drives PC13 low (Betaflight `LED0_PIN`) and leaves it driven.
pub fn init() -> UsbPins {
    let mut config = Config::default();
    {
        use rcc::*;
        config.rcc.hse = Some(Hse {
            freq: Hertz(HSE_HZ),
            mode: HseMode::Oscillator,
        });
        config.rcc.pll_src = PllSource::HSE;
        // 8 MHz / 8 * 200 / 2 = 100 MHz. Q is 50 MHz and is not the USB clock.
        config.rcc.pll = Some(Pll {
            prediv: PllPreDiv::DIV8,
            mul: PllMul::MUL200,
            divp: Some(PllPDiv::DIV2),
            divq: Some(PllQDiv::DIV4),
            divr: None,
        });
        // F411 PLLI2S has its own M. 8 MHz / 8 * 192 / 4 = 48 MHz on Q.
        // R is unused; a legal divider keeps that output in range.
        config.rcc.plli2s = Some(Pll {
            prediv: PllPreDiv::DIV8,
            mul: PllMul::MUL192,
            divp: None,
            divq: Some(PllQDiv::DIV4),
            divr: Some(PllRDiv::DIV2),
        });
        config.rcc.ahb_pre = AHBPrescaler::DIV1;
        // APB1 max is 50 MHz.
        config.rcc.apb1_pre = APBPrescaler::DIV2;
        config.rcc.apb2_pre = APBPrescaler::DIV1;
        config.rcc.sys = Sysclk::PLL1_P;
        // On this chip the second 48 MHz choice is PLLI2S Q. The PAC names
        // that mux source PLLSAI1_Q (CK48MSEL = 1).
        config.rcc.mux.clk48sel = mux::Clk48sel::PLLSAI1_Q;
    }
    let p = embassy_stm32::init(config);
    enable_art();
    enable_dwt();

    // Active level of the Tinyhawk LED is not something this tree can see.
    // Driving the pin low turns an active-low LED on. The bench does not
    // read it. `forget` keeps the pin configured after this returns.
    let led = Output::new(p.PC13, Level::Low, Speed::Low);
    core::mem::forget(led);

    UsbPins {
        usb: p.USB_OTG_FS,
        dp: p.PA12,
        dm: p.PA11,
    }
}

/// Instruction cache, data cache, and prefetch. embassy's clock setup sets
/// the wait states (3 at 100 MHz, its 30 MHz step) and leaves ART off.
/// Betaflight runs with the accelerator on; without it every flash fetch
/// pays the wait states and the cycle counts are not the flight-controller
/// case. FLASH_ACR is at 0x40023C00 (RM0383 §3.8.1): PRFTEN bit 8, ICEN 9,
/// DCEN 10. Latency in bits 3:0 is left as embassy wrote it.
pub fn enable_art() {
    const FLASH_ACR: *mut u32 = 0x4002_3C00 as *mut u32;
    unsafe {
        let acr = FLASH_ACR.read_volatile();
        FLASH_ACR.write_volatile(acr | (1 << 8) | (1 << 9) | (1 << 10));
        let _ = FLASH_ACR.read_volatile();
    }
}

fn enable_dwt() {
    // SAFETY: called once, before anything else takes the core peripherals.
    let mut core = unsafe { cortex_m::Peripherals::steal() };
    core.DCB.enable_trace();
    core.DWT.set_cycle_count(0);
    core.DWT.enable_cycle_counter();
}

/// DWT_CYCCNT. One count is one CPU cycle. Wraps at 2^32 (about 43 s at
/// 100 MHz).
pub fn cycles() -> u32 {
    cortex_m::peripheral::DWT::cycle_count()
}

/// RCC and FLASH as the hardware holds them after [`init`], so a capture
/// can see whether SYSCLK and the USB clock came up as configured.
pub struct ClockRegs {
    pub cr: u32,
    pub pllcfgr: u32,
    pub cfgr: u32,
    pub plli2scfgr: u32,
    pub dckcfgr: u32,
    pub flash_acr: u32,
    /// SYSCLK from those registers, assuming the HSE really is 8 MHz when
    /// PLLSRC selects it. Zero if the source is not HSI, HSE, or PLL.
    pub sysclk_hz: u32,
    /// The 48 MHz mux output (PLLQ or PLLI2SQ), same HSE assumption.
    pub usb_hz: u32,
}

pub fn clock_regs() -> ClockRegs {
    // RCC base 0x40023800 (RM0383 §6.3).
    let cr = read_vol(0x4002_3800);
    let pllcfgr = read_vol(0x4002_3804);
    let cfgr = read_vol(0x4002_3808);
    let plli2scfgr = read_vol(0x4002_3884);
    let dckcfgr = read_vol(0x4002_388C);
    let flash_acr = read_vol(0x4002_3C00);
    let sysclk_hz = sysclk_from(cfgr, pllcfgr);
    let usb_hz = usb_from(dckcfgr, pllcfgr, plli2scfgr);
    ClockRegs {
        cr,
        pllcfgr,
        cfgr,
        plli2scfgr,
        dckcfgr,
        flash_acr,
        sysclk_hz,
        usb_hz,
    }
}

fn read_vol(addr: u32) -> u32 {
    unsafe { (addr as *const u32).read_volatile() }
}

fn pll_hz(src_hz: u32, m: u32, n: u32, div: u32) -> u32 {
    if m == 0 || div == 0 {
        return 0;
    }
    src_hz / m * n / div
}

fn sysclk_from(cfgr: u32, pllcfgr: u32) -> u32 {
    // CFGR SWS is bits 3:2. 00 HSI, 01 HSE, 10 PLL.
    match (cfgr >> 2) & 0b11 {
        0 => 16_000_000,
        1 => HSE_HZ,
        2 => {
            let m = pllcfgr & 0x3f;
            let n = (pllcfgr >> 6) & 0x1ff;
            // PLLP bits 17:16: 00 /2, 01 /4, 10 /6, 11 /8.
            let p = (((pllcfgr >> 16) & 0x3) + 1) * 2;
            let src = if (pllcfgr >> 22) & 1 == 1 {
                HSE_HZ
            } else {
                16_000_000
            };
            pll_hz(src, m, n, p)
        }
        _ => 0,
    }
}

fn usb_from(dckcfgr: u32, pllcfgr: u32, plli2scfgr: u32) -> u32 {
    // DCKCFGR CK48MSEL, bit 27: 0 = PLLQ, 1 = PLLI2SQ.
    if (dckcfgr >> 27) & 1 == 1 {
        let m = plli2scfgr & 0x3f;
        let n = (plli2scfgr >> 6) & 0x1ff;
        let q = (plli2scfgr >> 24) & 0xf;
        // PLLI2S takes the same source as the main PLL (PLLSRC).
        let src = if (pllcfgr >> 22) & 1 == 1 {
            HSE_HZ
        } else {
            16_000_000
        };
        pll_hz(src, m, n, q)
    } else {
        let m = pllcfgr & 0x3f;
        let n = (pllcfgr >> 6) & 0x1ff;
        let q = (pllcfgr >> 24) & 0xf;
        let src = if (pllcfgr >> 22) & 1 == 1 {
            HSE_HZ
        } else {
            16_000_000
        };
        pll_hz(src, m, n, q)
    }
}

/// Gives usage, bus, and memory faults their own handlers, below USB, so a
/// fault in a benchmark can still print over USB before the ROM bootloader.
pub fn enable_fault_reports() {
    use cortex_m::peripheral::scb::SystemHandler;
    // SAFETY: called once at start-up, before any fault can be taken.
    let mut core = unsafe { cortex_m::Peripherals::steal() };
    // F411 implements 4 priority bits, so the value sits in bits 7:4.
    // Logical 8 is below USB (P4) and the USB executor (P6).
    unsafe {
        core.SCB.set_priority(SystemHandler::UsageFault, 8 << 4);
        core.SCB.set_priority(SystemHandler::BusFault, 8 << 4);
        core.SCB
            .set_priority(SystemHandler::MemoryManagement, 8 << 4);
    }
    // SHCSR: USGFAULTENA, BUSFAULTENA, MEMFAULTENA.
    unsafe { core.SCB.shcsr.modify(|v| v | (0b111 << 16)) };
}

/// Resets into the STM32 system-memory DFU bootloader (0483:df11).
///
/// The ROM looks at address 0, so system memory is mapped there
/// (SYSCFG_MEMRMP MEM_MODE = 1, RM0383 §8.2.1) before the jump. USB is
/// held in reset first so the host drops the CDC device and enumerates
/// the ROM. This has not been run on a Tinyhawk; holding BOOT0 and
/// resetting does the same thing from the chip, without this function.
pub fn enter_bootloader() -> ! {
    unsafe {
        cortex_m::interrupt::disable();
        // RCC_AHB2RSTR bit 7 is OTGFSRST (RM0383 §6.3.8).
        const RCC_AHB2RSTR: *mut u32 = 0x4002_3814 as *mut u32;
        let ahb2 = RCC_AHB2RSTR.read_volatile();
        RCC_AHB2RSTR.write_volatile(ahb2 | (1 << 7));
        cortex_m::asm::delay(1_000_000);
        RCC_AHB2RSTR.write_volatile(ahb2 & !(1 << 7));

        const SYST_CSR: *mut u32 = 0xE000_E010 as *mut u32;
        SYST_CSR.write_volatile(0);
        // ICER: disable every external interrupt. Eight words cover the
        // F411's vectors.
        for i in 0..8 {
            (0xE000_E180 as *mut u32).add(i).write_volatile(0xFFFF_FFFF);
        }

        // RCC_APB2ENR bit 14 is SYSCFGEN (RM0383 §6.3.11).
        const RCC_APB2ENR: *mut u32 = 0x4002_3844 as *mut u32;
        RCC_APB2ENR.write_volatile(RCC_APB2ENR.read_volatile() | (1 << 14));
        cortex_m::asm::delay(2);
        // SYSCFG_MEMRMP at 0x40013800. MEM_MODE = 01 maps system flash at 0.
        (0x4001_3800 as *mut u32).write_volatile(1);
        cortex_m::asm::dsb();
        // VTOR, 0xE000ED08. The ROM is mapped at 0, so the table base is 0.
        (0xE000_ED08 as *mut u32).write_volatile(0);
        cortex_m::asm::dsb();
        let sysmem = 0x1FFF_0000 as *const u32;
        // `bootstrap` treats the pointer values as the new MSP and the
        // reset address. The vector table holds those two words.
        let msp = sysmem.read() as *const u32;
        let reset = sysmem.add(1).read() as *const u32;
        cortex_m::asm::bootstrap(msp, reset);
    }
}

/// `getrandom` 0.4's custom backend (the symbol keeps the 0.3 name).
///
/// The STM32F411 has no RNG peripheral. This is SplitMix64 from a fixed
/// seed, the same generator the RP2040 port and the nRF52840 `seeded-rng`
/// image use. It is not an entropy source. Nothing in the timed ELRS
/// operations calls it: HMAC is pre-keyed, the AEADs take the caller's
/// nonce, X25519 loads a scalar, and HKDF expands a loaded PRK.
/// `PrivateKey::generate` and `RandomizedNonceKey` would draw these bytes
/// and must not be used for keys.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    dest: *mut u8,
    len: usize,
) -> Result<(), getrandom::Error> {
    // SAFETY: getrandom passes a writable buffer of `len` bytes.
    let dest = unsafe { core::slice::from_raw_parts_mut(dest, len) };
    fill_splitmix(dest);
    Ok(())
}

/// Fills one byte from the fixed-seed generator and keeps the getrandom
/// symbol referenced, including in the harness image that never calls rind.
pub fn probe_rng() {
    let mut byte = [0u8; 1];
    fill_splitmix(&mut byte);
    core::hint::black_box(byte);
    core::hint::black_box(__getrandom_v03_custom as *const ());
}

fn fill_splitmix(dest: &mut [u8]) {
    use core::cell::Cell;
    use cortex_m::interrupt::{Mutex, free};
    static STATE: Mutex<Cell<u64>> = Mutex::new(Cell::new(0x5EED_0F41_DBE4));
    for chunk in dest.chunks_mut(8) {
        let mut z = free(|cs| {
            let s = STATE.borrow(cs);
            s.set(s.get().wrapping_add(0x9E37_79B9_7F4A_7C15));
            s.get()
        });
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        chunk.copy_from_slice(&z.to_le_bytes()[..chunk.len()]);
    }
}

#[cortex_m_rt::exception]
unsafe fn HardFault(_frame: &cortex_m_rt::ExceptionFrame) -> ! {
    enter_bootloader()
}

// The three configurable faults share a handler. Benchmarks run in thread
// mode on the main stack, so the frame is at MSP.
core::arch::global_asm!(
    ".section .text.rind_bench_fault, \"ax\"",
    ".global UsageFault",
    ".global BusFault",
    ".global MemoryManagement",
    ".type UsageFault, %function",
    ".type BusFault, %function",
    ".type MemoryManagement, %function",
    ".thumb_func",
    "UsageFault:",
    ".thumb_func",
    "BusFault:",
    ".thumb_func",
    "MemoryManagement:",
    "mrs r0, msp",
    "b {report}",
    report = sym fault_report,
);

unsafe extern "C" fn fault_report(frame: *const u32) -> ! {
    use core::fmt::Write;
    // SAFETY: `frame` is the exception frame the core stacked on entry.
    let (lr, pc) = unsafe { (frame.add(5).read(), frame.add(6).read()) };
    // SAFETY: SCB fault status and address registers, read-only here.
    let (cfsr, mmfar, bfar) = unsafe {
        (
            (0xE000_ED28 as *const u32).read_volatile(),
            (0xE000_ED34 as *const u32).read_volatile(),
            (0xE000_ED38 as *const u32).read_volatile(),
        )
    };
    let mut msg = crate::heapless_line::Line::new();
    let _ = write!(
        msg,
        "fault: pc={pc:#010x} lr={lr:#010x} cfsr={cfsr:#010x} mmfar={mmfar:#010x} bfar={bfar:#010x}"
    );
    crate::usb::emergency_write(msg.as_str());
    enter_bootloader()
}
