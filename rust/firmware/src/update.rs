//! Replaces the firmware over Wi-Fi, so that BOOT does not have to be held.
//!
//! The client sends the key, the image length and its CRC-32 (both little-endian), then the
//! image. The board answers `ok` once the stored image has been read back correctly.
//!
//! A new version has to prove itself: it is only kept once it is on the network. If it crashes,
//! hangs or can't connect, the bootloader goes back to the version before. This needs a bootloader
//! that was built with `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`. Others start the new version again.

use embassy_net::{Stack, tcp::TcpSocket};
use embassy_time::{Duration, Timer, with_timeout};
use esp_bootloader_esp_idf::{
    ota::OtaImageState,
    ota_updater::OtaUpdater,
    partitions::{FlashStorage, PARTITION_TABLE_MAX_LEN},
};
use esp_hal::peripherals::FLASH;
use log::{info, warn};

const PORT: u16 = 5003;
const KEY: &[u8; 32] = include_bytes!("../../update-key.txt");
const SECTOR: usize = 4096;
/// How long a new version may take to get on the network.
const TRIAL: Duration = Duration::from_secs(120);

/// Memory used while updating.
pub struct Buffers {
    rx: [u8; 8192],
    sector: [u8; SECTOR],
    table: [u8; PARTITION_TABLE_MAX_LEN],
}

impl Buffers {
    pub const fn new() -> Self {
        Self {
            rx: [0; 8192],
            sector: [0; SECTOR],
            table: [0; PARTITION_TABLE_MAX_LEN],
        }
    }
}

impl Default for Buffers {
    fn default() -> Self {
        Self::new()
    }
}

#[embassy_executor::task]
pub async fn serve(stack: Stack<'static>, flash: FLASH<'static>, buffers: &'static mut Buffers) {
    let mut flash = match FlashStorage::new(flash, Default::default()) {
        Ok(flash) => flash,
        Err(e) => {
            warn!("Updates are off, the flash chip was not recognised: {e:?}");
            return;
        }
    };
    let is_on_trial = state(&mut flash, &mut buffers.table) == Some(OtaImageState::PendingVerify);
    if is_on_trial && with_timeout(TRIAL, stack.wait_config_up()).await.is_err() {
        warn!("This version can't connect, going back to the last one");
        esp_hal::system::software_reset();
    }
    stack.wait_config_up().await;
    keep_version(&mut flash, &mut buffers.table);
    let mut tx = [0; 64];
    loop {
        let mut socket = TcpSocket::new(stack, &mut buffers.rx, &mut tx);
        socket.set_timeout(Some(Duration::from_secs(20)));
        if socket.accept(PORT).await.is_ok() {
            let result = receive(
                &mut socket,
                &mut flash,
                &mut buffers.sector,
                &mut buffers.table,
            )
            .await;
            match result {
                Ok(()) => {
                    info!("Update stored, restarting");
                    let _ = socket.write(b"ok").await;
                    socket.close();
                    let _ = socket.flush().await;
                    Timer::after(Duration::from_millis(500)).await;
                    esp_hal::system::software_reset();
                }
                Err(reason) => {
                    warn!("Update refused: {reason}");
                    let _ = socket.write(reason.as_bytes()).await;
                    socket.close();
                }
            }
        }
        let _ = socket.flush().await;
        socket.abort();
        let _ = socket.flush().await;
    }
}

async fn receive(
    socket: &mut TcpSocket<'_>,
    flash: &mut FlashStorage<'_>,
    sector: &mut [u8; SECTOR],
    table: &mut [u8; PARTITION_TABLE_MAX_LEN],
) -> Result<(), &'static str> {
    let mut header = [0; KEY.len() + 8];
    read_exact(socket, &mut header).await?;
    let (key, numbers) = header.split_at(KEY.len());
    if key != KEY {
        return Err("wrong key");
    }
    let len = u32::from_le_bytes(numbers[..4].try_into().unwrap()) as usize;
    let expected_crc = u32::from_le_bytes(numbers[4..].try_into().unwrap());

    let mut updater = OtaUpdater::new(flash, table).map_err(|_| "no update partitions")?;
    let (mut slot, _) = updater.next_partition().map_err(|_| "no free slot")?;
    if len == 0 || len > slot.partition_size() {
        return Err("the image does not fit");
    }

    for offset in (0..len).step_by(SECTOR) {
        let used = SECTOR.min(len - offset);
        read_exact(socket, &mut sector[..used]).await?;
        sector[used..].fill(0xFF);
        let start = offset as u32;
        slot.erase(start, start + SECTOR as u32)
            .and_then(|()| slot.write(start, sector))
            .map_err(|_| "flash write failed")?;
    }

    let mut crc = crc32fast::Hasher::new();
    for offset in (0..len).step_by(SECTOR) {
        slot.read(offset as u32, sector)
            .map_err(|_| "flash read failed")?;
        crc.update(&sector[..SECTOR.min(len - offset)]);
    }
    if crc.finalize() != expected_crc {
        return Err("the stored image is damaged");
    }
    updater
        .activate_next_partition()
        .and_then(|()| updater.set_current_ota_state(OtaImageState::New))
        .map_err(|_| "could not switch to the new image")
}

/// What the bootloader knows about the running version. Nothing on a board that was never updated
/// over Wi-Fi.
fn state(
    flash: &mut FlashStorage<'_>,
    table: &mut [u8; PARTITION_TABLE_MAX_LEN],
) -> Option<OtaImageState> {
    let mut updater = OtaUpdater::new(flash, table).ok()?;
    updater.current_ota_state().ok()
}

/// Tells the bootloader that the running version works, so that it can receive the next one.
fn keep_version(flash: &mut FlashStorage<'_>, table: &mut [u8; PARTITION_TABLE_MAX_LEN]) {
    let (Some(OtaImageState::New | OtaImageState::PendingVerify), Ok(mut updater)) =
        (state(flash, table), OtaUpdater::new(flash, table))
    else {
        return;
    };
    match updater.set_current_ota_state(OtaImageState::Valid) {
        Ok(()) => info!("This version is kept"),
        Err(e) => warn!("This version may be replaced by the last one: {e:?}"),
    }
}

async fn read_exact(socket: &mut TcpSocket<'_>, mut out: &mut [u8]) -> Result<(), &'static str> {
    while !out.is_empty() {
        match socket.read(out).await {
            Ok(n) if n > 0 => out = &mut out[n..],
            _ => return Err("the connection was lost"),
        }
    }
    Ok(())
}
