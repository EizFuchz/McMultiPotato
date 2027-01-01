//! Talks to a board that is connected with a USB cable.

use std::{
    fs,
    io::Read,
    time::{Duration, Instant},
};

use espflash::{
    Error,
    connection::{Connection, Port, ResetAfterOperation, ResetBeforeOperation},
    flasher::Flasher,
    image_format::Segment,
    target::{Chip, ProgressCallbacks},
};
use mc_core::settings::{MAX_BYTES, OFFSET, Settings};
use serialport::{SerialPort, SerialPortInfo, SerialPortType, UsbPortInfo};
use wifi_bench::Result;

use crate::{
    image::{self, Image},
    ui::{self, Progress},
};

const LOG_BAUD: u32 = 115_200;
const FLASH_BAUD: u32 = 460_800;
const SECTOR: usize = 4096;
/// Makers of the USB chips on ESP32 boards: WCH, Silicon Labs, FTDI, Espressif.
const USB_CHIPS: [u16; 4] = [0x1A86, 0x10C4, 0x0403, 0x303A];
/// How long a board may take to get on the network.
const START_PATIENCE: Duration = Duration::from_secs(45);
/// A single failure can be bad luck.
const FAILURES: usize = 3;

pub struct Board {
    flasher: Flasher,
    /// The partition table and the settings, as they were when the board was connected.
    table: Vec<u8>,
    settings: Vec<u8>,
}

impl Board {
    /// Finds the board and prepares it for flashing. Asks for help if that doesn't work.
    pub fn connect(port: Option<&str>) -> Result<Self> {
        let (name, usb) = find_port(port)?;
        println!("Connecting to the board on {name} ...");
        let mut flasher = loop {
            match open(&name, usb.clone()) {
                Ok(flasher) => break flasher,
                Err(Problem::Final(reason)) => return Err(reason),
                Err(Problem::NoAnswer(reason)) => {
                    println!(
                        "The board does not answer ({reason}).\n\
                         Hold its BOOT button, press Enter here, and let go of the button once \
                         the board is connected."
                    );
                    if !ui::confirm("Try again?", true)? {
                        return Err("the board was not connected".into());
                    }
                }
            }
        };
        let size = flasher.device_info()?.flash_size.size() as usize;
        if size < image::FLASH_BYTES {
            return Err("the board needs at least 4 MB of flash".into());
        }
        let start = image::TABLE;
        let settings = OFFSET as usize - start;
        let bytes = read(&mut flasher, start, settings + SECTOR)?;
        println!("Connected.");
        Ok(Self {
            flasher,
            table: bytes[..image::TABLE_BYTES].to_vec(),
            settings: bytes[settings..][..MAX_BYTES].to_vec(),
        })
    }

    /// Whether the board already has McMultiPotato, so that there can be a world on it.
    pub fn is_set_up(&self, image: &Image) -> bool {
        self.table == image.table()
    }

    pub fn settings(&self) -> Option<Settings<'_>> {
        Settings::parse(&self.settings)
    }

    /// Writes a version and settings to the board, and starts it.
    pub fn install(mut self, image: &Image, settings: &Settings, erase: bool) -> Result<Start> {
        if erase {
            self.erase_world()?;
        }
        let blank = [0xFF; image::SELECTION_BYTES];
        let settings = sector(settings)?;
        self.write(&[
            (image::BOOTLOADER, image.bootloader()),
            (image::TABLE, image.table()),
            (image::SELECTION, &blank),
            (image::PROGRAM, image.program()),
            (OFFSET as usize, &settings),
        ])?;
        self.start()
    }

    pub fn change_settings(mut self, settings: &Settings) -> Result<Start> {
        self.write(&[(OFFSET as usize, &sector(settings)?)])?;
        self.start()
    }

    /// Starts the board with another world.
    pub fn change_seed(self, seed: u32) -> Result<Start> {
        let old = self.settings.clone();
        let old = Settings::parse(&old).ok_or("this board has no settings yet")?;
        self.change_settings(&Settings { seed, ..old })
    }

    pub fn erase_world(&mut self) -> Result<()> {
        println!("Erasing the world ...");
        let len = image::FLASH_BYTES - image::WORLD;
        self.flasher.erase_region(image::WORLD as u32, len as u32)?;
        Ok(())
    }

    fn write(&mut self, parts: &[(usize, &[u8])]) -> Result<()> {
        let segments: Vec<_> = parts
            .iter()
            .map(|(address, bytes)| Segment::new(*address as u32, bytes))
            .collect();
        let mut progress = Writing(None);
        self.flasher.write_bins_to_flash(&segments, &mut progress)?;
        Ok(())
    }

    /// Restarts the board and waits until it is on the network.
    pub fn start(self) -> Result<Start> {
        println!("Starting the board ...");
        let mut connection = self.flasher.into_connection();
        connection.set_baud(LOG_BAUD)?;
        connection.reset()?;
        let mut port: Port = connection.into_serial();
        port.set_timeout(Duration::from_millis(200))?;
        let (mut log, mut buffer) = (String::new(), [0; 1024]);
        let begin = Instant::now();
        while begin.elapsed() < START_PATIENCE {
            match port.read(&mut buffer) {
                Ok(len) => log.push_str(&String::from_utf8_lossy(&buffer[..len])),
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) => return Err(format!("the connection to the board was lost: {e}").into()),
            }
            if let Some(start) = understand(&log) {
                return Ok(start);
            }
        }
        Ok(Start::Unclear)
    }
}

/// What the board does after a restart.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    Ready {
        address: String,
        /// The program contains settings of its own, and ignores the others.
        has_own_settings: bool,
    },
    WrongPassword,
    NoNetwork,
    NoSettings,
    Crash,
    /// It is not on the network, for an unknown reason.
    Unclear,
}

/// Looks for what matters in the board's log. The last line may not be complete yet.
fn understand(log: &str) -> Option<Start> {
    let complete = &log[..log.rfind('\n')?];
    let count = |text: &str| complete.matches(text).count();
    let ready = complete.lines().find_map(|line| {
        let (_, address) = line.split_once("Ready: ")?;
        // Colour codes and line ends follow the address.
        let is_part = |c: char| c.is_ascii_digit() || c == '.';
        Some(address.split(|c| !is_part(c)).next()?.to_owned())
    });
    if let Some(address) = ready {
        return Some(Start::Ready {
            address,
            has_own_settings: count("Settings: built in") > 0,
        });
    }
    if count("Settings: none") > 0 {
        return Some(Start::NoSettings);
    }
    if count("PANIC") > 0 {
        return Some(Start::Crash);
    }
    let handshakes = [
        "FourWayHandshakeTimeout",
        "HandshakeTimeout",
        "AuthenticationFailed",
    ];
    if handshakes.iter().any(|reason| count(reason) >= FAILURES) {
        return Some(Start::WrongPassword);
    }
    (count("NoAccessPointFound") >= FAILURES).then_some(Start::NoNetwork)
}

enum Problem {
    /// Holding BOOT may help.
    NoAnswer(String),
    Final(Box<dyn std::error::Error + Send + Sync>),
}

fn open(name: &str, usb: UsbPortInfo) -> std::result::Result<Flasher, Problem> {
    let port = serialport::new(name, LOG_BAUD)
        .timeout(Duration::from_secs(3))
        .open_native()
        .map_err(|e| Problem::Final(explain(name, &e).into()))?;
    let connection = Connection::new(
        port,
        usb,
        ResetAfterOperation::HardReset,
        ResetBeforeOperation::DefaultReset,
        LOG_BAUD,
    );
    let chip = Some(Chip::Esp32);
    Flasher::connect(connection, true, true, false, chip, Some(FLASH_BAUD)).map_err(|e| match e {
        Error::ChipMismatch(_, found) => {
            Problem::Final(format!("this is an {found}, but only the ESP32 works").into())
        }
        e => Problem::NoAnswer(e.to_string()),
    })
}

fn explain(name: &str, error: &serialport::Error) -> String {
    use serialport::ErrorKind::{Io, NoDevice};
    let is_denied = error.kind() == Io(std::io::ErrorKind::PermissionDenied);
    if is_denied && cfg!(unix) {
        return format!(
            "you are not allowed to use {name}. Run `sudo usermod -aG dialout $USER`, log out, \
             log in and try again"
        );
    }
    if is_denied || error.kind() == NoDevice {
        return format!("{name} can't be opened. Is another program using it? ({error})");
    }
    format!("{name} can't be opened: {error}")
}

/// The port that the board is connected to. Asks if there are several.
fn find_port(wanted: Option<&str>) -> Result<(String, UsbPortInfo)> {
    let ports = serialport::available_ports()?;
    if let Some(name) = wanted {
        let port = ports
            .into_iter()
            .find(|port| port.port_name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("there is no port {name}"))?;
        return Ok(with_usb(port));
    }
    let mut candidates = likely_ports(ports);
    match candidates.len() {
        0 => Err(
            "no board was found. Connect it with a USB cable that can transfer data. If it still \
             isn't found on Windows, install the driver for its USB chip, usually CH340 or CP210x"
                .into(),
        ),
        1 => Ok(candidates.remove(0)),
        _ => {
            let names: Vec<_> = candidates
                .iter()
                .map(|(name, usb)| match &usb.product {
                    Some(product) => format!("{name} ({product})"),
                    None => name.clone(),
                })
                .collect();
            let choice = ui::choose("Which port is the board connected to?", &names)?;
            Ok(candidates.remove(choice))
        }
    }
}

/// USB ports. If any of them has a chip that is common on ESP32 boards, only those.
fn likely_ports(ports: Vec<SerialPortInfo>) -> Vec<(String, UsbPortInfo)> {
    let mut ports: Vec<_> = ports
        .into_iter()
        .filter(|port| matches!(port.port_type, SerialPortType::UsbPort(_)))
        .map(with_usb)
        .collect();
    let is_likely = |(_, usb): &(String, UsbPortInfo)| USB_CHIPS.contains(&usb.vid);
    if ports.iter().any(is_likely) {
        ports.retain(is_likely);
    }
    ports
}

fn with_usb(port: SerialPortInfo) -> (String, UsbPortInfo) {
    let usb = match port.port_type {
        SerialPortType::UsbPort(usb) => usb,
        _ => UsbPortInfo {
            vid: 0,
            pid: 0,
            serial_number: None,
            manufacturer: None,
            product: None,
        },
    };
    (port.port_name, usb)
}

fn read(flasher: &mut Flasher, start: usize, len: usize) -> Result<Vec<u8>> {
    // The library can only read into a file. This one is private, and deleted at the end.
    let file = tempfile::NamedTempFile::new()?;
    let path = file.path().to_owned();
    flasher.read_flash(start as u32, len as u32, 0x1000, 64, path)?;
    Ok(fs::read(file.path())?)
}

/// The settings as they are stored. The rest of the sector is blank.
fn sector(settings: &Settings) -> Result<Vec<u8>> {
    if let Some(problem) = settings.problem() {
        return Err(problem.into());
    }
    let mut text = String::new();
    settings.write(&mut text)?;
    let mut bytes = text.into_bytes();
    if bytes.len() > MAX_BYTES {
        return Err("the settings are too long".into());
    }
    bytes.resize(SECTOR, 0xFF);
    Ok(bytes)
}

/// Shows progress for the program. The other parts are done in a moment.
struct Writing(Option<Progress>);

impl ProgressCallbacks for Writing {
    fn init(&mut self, address: u32, total: usize) {
        let is_program = address as usize == image::PROGRAM;
        self.0 = is_program.then(|| Progress::new("Writing the program", total));
    }

    fn update(&mut self, current: usize) {
        if let Some(progress) = &mut self.0 {
            progress.show(current);
        }
    }

    fn verifying(&mut self) {}

    fn finish(&mut self, _skipped: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_tells_how_the_start_went() {
        let ready = "\x1b[32mINFO - Settings: stored\x1b[0m\r\n\
                     \x1b[33mWARN - Wi-Fi did not connect: NoAccessPointFound\x1b[0m\r\n\
                     \x1b[32mINFO - Ready: 10.42.42.38\x1b[0m\r\n";
        let start = |has_own_settings| Start::Ready {
            address: "10.42.42.38".to_owned(),
            has_own_settings,
        };
        assert_eq!(understand(ready), Some(start(false)));
        let built_in = ready.replace("stored", "built in");
        assert_eq!(understand(&built_in), Some(start(true)));
        assert_eq!(understand("INFO - Ready: 10.42"), None);
        assert_eq!(understand(""), None);

        let failure = |reason: &str| format!("WARN - Wi-Fi did not connect: {reason}\r\n");
        let wrong = failure("FourWayHandshakeTimeout");
        assert_eq!(understand(&wrong), None);
        assert_eq!(understand(&wrong.repeat(3)), Some(Start::WrongPassword));
        let missing = failure("NoAccessPointFound").repeat(3);
        assert_eq!(understand(&missing), Some(Start::NoNetwork));
        let none = "ERROR - Settings: none. Set up the board\r\n";
        assert_eq!(understand(none), Some(Start::NoSettings));
        assert_eq!(understand("ERROR - === PANIC ===\r\n"), Some(Start::Crash));
    }

    #[test]
    fn stored_settings_can_be_read_by_the_firmware() {
        let settings = Settings {
            ssid: "Potato",
            password: "12345678",
            key: None,
            seed: 5,
        };
        let sector = sector(&settings).unwrap();
        assert_eq!(sector.len(), SECTOR);
        assert!(Settings::parse(&sector[..MAX_BYTES]) == Some(settings));
        let invalid = Settings {
            ssid: "",
            ..settings
        };
        assert!(super::sector(&invalid).is_err());
    }

    #[test]
    fn other_usb_devices_are_only_offered_without_a_likely_one() {
        let port = |name: &str, vid| SerialPortInfo {
            port_name: name.to_owned(),
            port_type: SerialPortType::UsbPort(UsbPortInfo {
                vid,
                pid: 0,
                serial_number: None,
                manufacturer: None,
                product: None,
            }),
        };
        let names = |ports| -> Vec<String> {
            (likely_ports(ports).into_iter().map(|(name, _)| name)).collect()
        };
        let (modem, board) = (port("modem", 0x2CB7), port("board", 0x1A86));
        assert_eq!(names(vec![modem.clone(), board]), ["board"]);
        assert_eq!(names(vec![modem]), ["modem"]);
    }
}
