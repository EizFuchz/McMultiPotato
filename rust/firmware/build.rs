use std::{env, fs, path::Path};

/// The Wi-Fi details saved by ESP-IDF's configuration editor. Ignored by Git.
const SDKCONFIG: &str = "../../sdkconfig";
const UPDATE_KEY: &str = "../update-key.txt";
/// If this is set, the firmware gets no Wi-Fi details and no key, so that it can be published.
const PUBLIC: &str = "MULTIPOTATO_PUBLIC";

fn main() {
    println!("cargo:rustc-link-arg=-Tlinkall.x");
    println!("cargo:rustc-link-search={}/ld", env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed=ld/rwdata_hook.x");
    println!("cargo:rerun-if-changed=ld/rwtext_hook.x");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={SDKCONFIG}");
    println!("cargo:rerun-if-changed={UPDATE_KEY}");
    println!("cargo:rerun-if-env-changed={PUBLIC}");

    let is_public = env::var_os(PUBLIC).is_some_and(|value| !value.is_empty());
    let settings = if is_public || !Path::new(SDKCONFIG).exists() {
        "None".to_owned()
    } else {
        built_in()
    };
    // Written to a file rather than printed, so the password stays out of build logs.
    let out = Path::new(&env::var_os("OUT_DIR").unwrap()).join("built_in.rs");
    let code = format!("const BUILT_IN: Option<Settings<'static>> = {settings};\n");
    fs::write(out, code).unwrap();
}

/// The settings on this computer, as Rust code.
fn built_in() -> String {
    let config = fs::read_to_string(SDKCONFIG)
        .unwrap_or_else(|e| panic!("cannot read the Wi-Fi details from {SDKCONFIG}: {e}"));
    let ssid = setting(&config, "CONFIG_ESPSERVER_WIFI_SSID");
    let password = setting(&config, "CONFIG_ESPSERVER_WIFI_PASSWORD");
    assert!(!ssid.is_empty(), "no Wi-Fi name is set in {SDKCONFIG}");
    let key = match fs::read(UPDATE_KEY) {
        Ok(key) => {
            assert_eq!(key.len(), 32, "{UPDATE_KEY} must have exactly 32 bytes");
            format!("Some(&{key:?})")
        }
        Err(_) => "None".to_owned(),
    };
    format!("Some(Settings {{ ssid: {ssid:?}, password: {password:?}, key: {key}, seed: mc_core::settings::FIRST_SEED }})")
}

/// Reads a quoted string from sdkconfig, undoing its `\"` and `\\` escapes.
fn setting(config: &str, key: &str) -> String {
    let quoted = config
        .lines()
        .find_map(|line| {
            line.strip_prefix(key)?
                .strip_prefix("=\"")?
                .strip_suffix('"')
        })
        .unwrap_or_else(|| panic!("{key} is missing from {SDKCONFIG}"));
    let mut text = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        text.push(if c == '\\' {
            chars.next().unwrap_or(c)
        } else {
            c
        });
    }
    text
}
