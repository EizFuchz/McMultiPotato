//! Restarts the board when the server crashed or hangs, so that nobody has to unplug it, and after
//! an update.

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use embassy_time::Timer;
use esp_hal::{
    peripherals::RTC_TIMER,
    rtc_cntl::{Rtc, Rwdt, RwdtStage},
    system::software_reset,
    time::Duration,
};

/// Far longer than anything takes, even starting Wi-Fi.
const PATIENCE: Duration = Duration::from_secs(20);

static IS_DUE: AtomicBool = AtomicBool::new(false);

/// Whether someone should store everything and restart the board.
pub fn is_due() -> bool {
    IS_DUE.load(Relaxed)
}

/// Restarts the board as soon as everything is stored, or after a while if nobody does that.
pub async fn soon() -> ! {
    IS_DUE.store(true, Relaxed);
    Timer::after_secs(5).await;
    software_reset()
}

/// From now on, the board restarts if the watchdog isn't fed for a while.
pub fn if_it_hangs(timer: RTC_TIMER<'static>) -> Rwdt {
    let mut watchdog = Rtc::new(timer).rwdt;
    watchdog.set_timeout(RwdtStage::Stage0, PATIENCE);
    watchdog.enable();
    watchdog
}

/// `esp-backtrace` calls this after a crash, once the log says what happened.
#[unsafe(no_mangle)]
fn custom_halt() -> ! {
    software_reset()
}
