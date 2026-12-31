//! Joins the Wi-Fi network and stays on it.

use core::sync::atomic::{AtomicI8, AtomicI32, AtomicU32, Ordering::Relaxed};

use embassy_executor::Spawner;
use embassy_futures::select::{Either4, select4};
use embassy_net::{ConfigV4, Runner, Stack, StackResources};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_hal::{peripherals::WIFI, rng::Rng};
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, ConnectionError, ControllerConfig, Interface,
    PowerSaveMode, WifiController,
    sta::{DisconnectedInfo, StationConfig},
};
use log::{info, warn};

use crate::settings::Settings;

/// Times the connection was lost or could not be made since start-up.
pub static FAILURES: AtomicU32 = AtomicU32::new(0);
/// Latest signal strength in dBm, or 0 while disconnected.
pub static RSSI: AtomicI32 = AtomicI32::new(0);

/// Transmit power limit after start-up, in quarter dBm.
///
/// On this board, 12 dBm (48) and more ruin the connection within seconds, until a restart.
const DEFAULT_POWER: i8 = 20;
/// How long a power set by [`TRY_POWER`] lasts, in case it breaks the connection.
const TRIAL: Duration = Duration::from_secs(30);

/// The transmit power limit in use, in quarter dBm.
pub static POWER: AtomicI8 = AtomicI8::new(0);
/// Send a power limit here (8 to 84, in quarter dBm) to try it for [`TRIAL`].
pub static TRY_POWER: Signal<CriticalSectionRawMutex, i8> = Signal::new();

/// Signal this to lose the connection on purpose, to test what happens then.
pub static DROP_CONNECTION: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// After this long without Wi-Fi, the address may belong to someone else.
const ADDRESS_KEPT: Duration = Duration::from_secs(60);

/// Most packets the driver holds for sending, at about 1.6 KB of heap each.
const TX_BUFFERS: u16 = 16;
/// More buffers that only the driver uses, for small packets of its own. Without them, a busy
/// connection can leave no space for the answer when the access point renews its encryption key,
/// and then the driver gives up the connection.
const TX_RESERVE: u16 = 4;
/// Most received packets the driver holds, at up to 1.6 KB of heap each.
const RX_BUFFERS: u16 = 12;

/// Starts Wi-Fi and the network stack. Connecting continues in the background.
///
/// Needs a running `esp_rtos` scheduler and a heap.
pub fn start<const SOCKETS: usize>(
    spawner: Spawner,
    wifi: WIFI<'static>,
    settings: &Settings,
    resources: &'static mut StackResources<SOCKETS>,
) -> Stack<'static> {
    let authentication = if settings.password.is_empty() {
        AuthenticationMethodConfig::Open
    } else {
        let password = (settings.password)
            .try_into()
            .expect("Wi-Fi password is too long");
        AuthenticationMethodConfig::Wpa2Personal(password)
    };
    let station = StationConfig::default()
        .with_ssid(settings.ssid.try_into().expect("Wi-Fi name is too long"))
        .with_authentication(authentication);

    let interface = Interface::station();
    let mut controller = WifiController::new(
        wifi,
        ControllerConfig::default()
            .with_tx_queue_size(TX_BUFFERS.into())
            .with_dynamic_tx_buf_num(TX_BUFFERS + TX_RESERVE)
            .with_rx_queue_size(RX_BUFFERS.into())
            .with_dynamic_rx_buf_num(RX_BUFFERS)
            .with_initial_config(Config::Station(station)),
    )
    .expect("Wi-Fi did not start");
    // Power saving turns the radio off between beacons, which adds a lot of latency.
    controller
        .set_power_saving(PowerSaveMode::None)
        .expect("could not turn off power saving");
    set_power(&mut controller, DEFAULT_POWER);

    let rng = Rng::new();
    let seed = u64::from(rng.random()) << 32 | u64::from(rng.random());
    #[cfg(feature = "driver-log")]
    esp_radio::wifi_set_log_verbose();

    let config = embassy_net::Config::dhcpv4(Default::default());
    let (stack, runner) = embassy_net::new(interface, config, resources, seed);

    spawner.spawn(network(runner).unwrap());
    spawner.spawn(stay_connected(controller).unwrap());
    spawner.spawn(keep_address(stack).unwrap());
    stack
}

#[embassy_executor::task]
async fn network(mut runner: Runner<'static, Interface>) {
    runner.run().await
}

/// Keeps the address from DHCP through short losses of the connection.
///
/// With DHCP on, the network stack drops the address as soon as Wi-Fi is lost, and with it every
/// open TCP connection. The lease is not renewed, so the router should reserve the address.
#[embassy_executor::task]
async fn keep_address(stack: Stack<'static>) {
    loop {
        stack.wait_config_up().await;
        if let Some(config) = stack.config_v4() {
            stack.set_config_v4(ConfigV4::Static(config));
        }
        loop {
            stack.wait_link_down().await;
            if with_timeout(ADDRESS_KEPT, stack.wait_link_up())
                .await
                .is_err()
            {
                break;
            }
        }
        stack.set_config_v4(ConfigV4::Dhcp(Default::default()));
    }
}

#[embassy_executor::task]
async fn stay_connected(mut controller: WifiController<'static>) {
    loop {
        // The network's name is deliberately not logged.
        match controller.connect_async().await {
            Ok(_) => {
                info!("Wi-Fi connected");
                match watch(&mut controller).await {
                    Some(info) => warn!(
                        "Wi-Fi connection lost: {:?}, signal {} dBm",
                        info.reason, info.rssi
                    ),
                    None => warn!("Wi-Fi connection lost, reason missed"),
                }
            }
            Err(e) => {
                // The installer explains these reasons.
                match e {
                    ConnectionError::Failed(info) => {
                        warn!("Wi-Fi did not connect: {:?}", info.reason);
                    }
                    _ => warn!("Wi-Fi did not connect"),
                }
                Timer::after(Duration::from_secs(1)).await;
            }
        }
        RSSI.store(0, Relaxed);
        FAILURES.fetch_add(1, Relaxed);
    }
}

/// Looks after the connection until it is lost, and returns the reason if it is known.
async fn watch(controller: &mut WifiController<'static>) -> Option<DisconnectedInfo> {
    let mut trial_end = None;
    let mut info = None;
    while controller.is_connected() {
        RSSI.store(controller.rssi().unwrap_or(0), Relaxed);
        let pause = Timer::after(Duration::from_secs(2));
        let lost = controller.wait_for_disconnect_async();
        match select4(lost, pause, TRY_POWER.wait(), DROP_CONNECTION.wait()).await {
            Either4::First(result) => {
                info = result.ok();
                break;
            }
            Either4::Second(()) => {}
            Either4::Third(power) => {
                set_power(controller, power);
                trial_end = Some(Instant::now() + TRIAL);
            }
            Either4::Fourth(()) => {
                let _ = controller.disconnect_async().await;
            }
        }
        if trial_end.is_some_and(|end| Instant::now() >= end) {
            set_power(controller, DEFAULT_POWER);
            trial_end = None;
        }
    }
    if trial_end.is_some() {
        set_power(controller, DEFAULT_POWER);
    }
    info
}

fn set_power(controller: &mut WifiController<'static>, power: i8) {
    match controller.set_max_tx_power(power) {
        Ok(()) => POWER.store(power, Relaxed),
        Err(e) => warn!("could not set the transmit power to {power}: {e:?}"),
    }
}
