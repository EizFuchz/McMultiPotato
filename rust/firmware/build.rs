use std::{env, fs, path::Path};

/// The Wi-Fi details saved by ESP-IDF's configuration editor. Ignored by Git.
const SDKCONFIG: &str = "../../sdkconfig";

fn main() {
    println!("cargo:rustc-link-arg=-Tlinkall.x");
    println!("cargo:rustc-link-search={}/ld", env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed=ld/rwtext_hook.x");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={SDKCONFIG}");

    let config = fs::read_to_string(SDKCONFIG)
        .unwrap_or_else(|e| panic!("cannot read the Wi-Fi details from {SDKCONFIG}: {e}"));
    let ssid = setting(&config, "CONFIG_ESPSERVER_WIFI_SSID");
    let password = setting(&config, "CONFIG_ESPSERVER_WIFI_PASSWORD");
    assert!(!ssid.is_empty(), "no Wi-Fi name is set in {SDKCONFIG}");

    // Written to a file rather than printed, so the password stays out of build logs.
    let out = Path::new(&env::var_os("OUT_DIR").unwrap()).join("wifi_details.rs");
    let code = format!("const SSID: &str = {ssid:?};\nconst PASSWORD: &str = {password:?};\n");
    fs::write(out, code).unwrap();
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
