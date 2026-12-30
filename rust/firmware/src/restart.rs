//! Restarts the board when the server crashed or hangs, so that nobody has to unplug it.

use esp_hal::{
    peripherals::RTC_TIMER,
    rtc_cntl::{Rtc, Rwdt, RwdtStage},
    time::Duration,
};

/// Far longer than anything takes, even starting Wi-Fi.
const PATIENCE: Duration = Duration::from_secs(20);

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
    esp_hal::system::software_reset()
}
