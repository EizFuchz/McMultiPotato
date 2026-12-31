//! Runs the flash chip at 80 instead of 40 MHz.
//!
//! The program is read from there while it runs, and only a small part of it fits into the cache, so
//! nearly everything gets faster. The bootloader always starts with 40 MHz, and replacing it over
//! Wi-Fi would be risky. So the program switches by itself, with the same values that ESP-IDF uses
//! for 80 MHz.

use esp_hal::{
    peripherals::{DPORT, IO_MUX, SPI0},
    ram,
};

unsafe extern "C" {
    fn Cache_Flush_rom(core: u32);
    fn esp_rom_spiflash_config_clk(divider: u8, controller: u8) -> i32;
    fn esp_rom_spiflash_read(from: u32, to: *mut u32, bytes: u32) -> i32;
    /// How many cycles the two controllers wait longer than usual for an answer.
    static mut g_rom_spiflash_dummy_len_plus: [u8; 2];
}

/// Switches to 80 MHz. Goes back if that does not work without errors, and returns whether it did.
///
/// # Safety
///
/// Nothing else may run at the same time: no interrupts, and not the second core.
pub unsafe fn double() -> bool {
    // The values below are only right for reading with two data lines, as the bootloader does.
    SPI0::regs().ctrl().read().fread_dio().bit() && try_it()
}

/// While the cache is off or the speed is uncertain, the program can't be read from flash. So all
/// of this is in RAM.
#[ram]
fn try_it() -> bool {
    /// Each one reads 72 KB.
    const ROUNDS: usize = 4;
    turn_cache_off();
    let directly = sum_directly();
    turn_cache_on();
    let cached = sum_cached();
    turn_cache_off();
    set(1);
    let mut works = true;
    let mut round = 0;
    while round < ROUNDS {
        works &= sum_directly() == directly;
        turn_cache_on();
        works &= sum_cached() == cached;
        turn_cache_off();
        round += 1;
    }
    if !works {
        set(2);
    }
    turn_cache_on();
    works
}

#[ram]
fn turn_cache_off() {
    let dport = DPORT::regs();
    while dport.pro_dcache_dbug0().read().pro_cache_state().bits() != 1 {}
    dport
        .pro_cache_ctrl()
        .modify(|_, w| w.pro_cache_enable().clear_bit());
    let _ = dport.pro_cache_ctrl().read();
}

/// Also empties it. What it was reading when it was turned off may be wrong.
#[ram]
fn turn_cache_on() {
    // SAFETY: It is off.
    unsafe { Cache_Flush_rom(0) };
    let dport = DPORT::regs();
    dport
        .pro_cache_ctrl()
        .modify(|_, w| w.pro_cache_enable().set_bit());
    let _ = dport.pro_cache_ctrl().read();
}

/// Divides 80 MHz by 1 or 2. The cache must be off.
#[ram]
fn set(divider: u8) {
    let (strength, wait) = if divider == 1 { (3, 2) } else { (2, 1) };
    // SAFETY: All values come from ESP-IDF, and nothing uses the flash chip now.
    unsafe {
        IO_MUX::regs()
            .gpio6() // the clock of the flash chip
            .modify(|_, w| w.fun_drv().bits(strength));
        (&raw mut g_rom_spiflash_dummy_len_plus).write_volatile([wait; 2]);
        SPI0::regs()
            .user1()
            .modify(|_, w| w.usr_dummy_cyclelen().bits(1 + wait));
        esp_rom_spiflash_config_clk(divider, 0); // for the cache
        esp_rom_spiflash_config_clk(divider, 1); // for everything else
    }
}

/// Sums up 8 KB of the program without the cache, which must be off.
#[ram]
fn sum_directly() -> u32 {
    const START: u32 = 0x2_0000;
    const BLOCK: usize = 64;
    let mut sum = 0u32;
    let mut words = [0u32; BLOCK];
    let mut block = 0;
    while block < 32 {
        let bytes = 4 * BLOCK as u32;
        // SAFETY: The buffer is as long as it says.
        let result =
            unsafe { esp_rom_spiflash_read(START + block * bytes, words.as_mut_ptr(), bytes) };
        sum = sum.wrapping_mul(31).wrapping_add(result as u32);
        let mut i = 0;
        while i < BLOCK {
            sum = sum.rotate_left(5) ^ words[i];
            i += 1;
        }
        block += 1;
    }
    sum
}

/// Sums up 64 KB of the program's constants through the cache, which is half as large.
#[ram]
fn sum_cached() -> u32 {
    const START: usize = 0x3F40_1000;
    let mut sum = 0u32;
    let mut i = 0;
    while i < 0x4000 {
        // SAFETY: There are over 200 KB of constants, and nobody changes them.
        sum = sum.rotate_left(5) ^ unsafe { (START as *const u32).add(i).read_volatile() };
        i += 1;
    }
    sum
}
