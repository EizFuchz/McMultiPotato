# McMultiPotato

A Minecraft Java Edition server written in Rust that runs entirely on an ESP32: 520 KB of RAM, no external memory. It is a challenge in performance optimisation: multiplayer on a potato.

An unmodified Minecraft **26.3** client can join, explore an endless generated world with forests, deserts, mountains and seas, and build in it together with up to three other players. What you build survives restarts and power cuts, and players continue where they left, with the items they had.

Everyone starts in creative mode. `/gamemode survival` switches to an early version of survival mode, with mining, crafting, chests, furnaces, farming, health and hunger. Players can fight each other with weapons, armour and shields. Cows, pigs, sheep and chickens live in the grassland, cod and squid in the sea. Zombies, skeletons, creepers, spiders, endermen and witches come out at night and in dark places, and deserts and snow have their own. Mining, fighting and smelting give experience. Beds skip the night, bows shoot, fishing rods catch fish, brewing stands make potions, anvils repair tools, hoppers move items, boats carry two players, TNT explodes, and fire spreads. It rains now and then, and thunderstorms bring lightning. `/gamemode creative` switches back. Water and lava flow in both. Signs, campfires, cakes, composters, note blocks and many other blocks do what they should when you click on them.

`/tp <name>` takes you to another player, `/tp <x> <y> <z>` to a place. `/time set day` or `night` changes the time, `/time add 1d` lets a day pass, `/weather rain`, `thunder` or `clear` the weather, `/difficulty peaceful` keeps monsters away while `easy`, `normal` and `hard` decide how dangerous they are, and `/gamerule keep_inventory true` lets everyone keep their items and experience when they die. A bar shows in which directions the other players are, unless you turn it off with `/gamerule locator_bar false`. `/gamerule creeper_confetti true` makes creepers harmless, `/gamerule mob_griefing false` keeps them from breaking blocks, and `/whitelist on` only lets in players that you have added with `/whitelist add <name>`. `/seed` tells the world's seed. `/effect give @s speed` and `/xp add @s 5 levels` work too.

[PLAN.md](PLAN.md) has the status, measurements, design and next steps.

## Run it on a PC

Needs [Rust](https://rustup.rs).

```
cd rust
cargo run --release -p desktop
```

Then join `localhost` with Minecraft 26.3. Only the same PC can connect, unless you pass another address, such as `0.0.0.0:25565`. A seed after the address, a number or any word, picks another world:

```
cargo run --release -p desktop -- 127.0.0.1:25565 5
```

What you build is saved in `world-<number>.dat` in the current folder.

**Warning:** the server does not check accounts. Don't make it reachable from the internet.

## Run it on an ESP32

Needs an original ESP32 with 4 MB of flash, and a USB cable that can transfer data.

1. Download the installer from the [latest release](https://github.com/EizFuchz/McMultiPotato/releases/latest): `multipotato-setup-windows.exe` or `multipotato-setup-linux`.
2. Connect the board and start the installer. On Linux, run `chmod +x multipotato-setup-linux` first and start it in a terminal. Windows may warn about an unknown publisher, because the program is not signed.
3. Choose "Set up a board" and answer the questions. If the board doesn't answer, hold its BOOT button. At the end, the installer shows the address to join.

The installer can also change the Wi-Fi network, install another version over USB or Wi-Fi, and erase the world. It asks for a seed for each new world. Updates keep the world and the settings.

The board also announces a name in the local network: `multipotato-<last number of its address>.local`, for example `multipotato-34.local`. Joining by address is a little faster.

**Keep the update key private.** The installer makes one for your boards. Whoever has it can replace their firmware over Wi-Fi. To update your boards from several computers, import the same key on each. The board stores the key and the Wi-Fi password unencrypted, so whoever has the board can read them.

## Build the firmware yourself

Needs the `esp` Rust toolchain from [espup](https://github.com/esp-rs/espup), and [espflash](https://github.com/esp-rs/espflash).

1. Create a file `sdkconfig` in the top folder with your Wi-Fi details (2.4 GHz only):

   ```
   CONFIG_ESPSERVER_WIFI_SSID="name"
   CONFIG_ESPSERVER_WIFI_PASSWORD="password"
   ```

2. Create `rust/update-key.txt` with exactly 32 random letters and digits, without a line break. It lets your PC replace the firmware over Wi-Fi. Without this file, updates over Wi-Fi are off.
3. In `rust/firmware/`, run `cargo run --release --bin server`. Some boards need BOOT held for that. The log shows the address to join.

Git ignores both files. **Firmware built like this contains your Wi-Fi password and the update key, so don't share it.** If the environment variable `MULTIPOTATO_PUBLIC` is set to `1` or `sdkconfig` is missing, it contains neither, and uses what the installer stored on the board.

To install your own build with the installer, make a file of it in `rust/firmware/`, and start the installer with `--image multipotato.bin`:

```
espflash save-image --chip esp32 --flash-size 4mb --merge --skip-padding --bootloader bootloader.bin --partition-table partitions.csv target/xtensa-esp32-none-elf/release/server multipotato.bin
```

## Layout

| Folder | Contents |
|---|---|
| `rust/core` | Protocol, rules of the game, storage and connections, independent of the hardware |
| `rust/land` | The landscape, and how chunks of it are made and compressed |
| `rust/firmware` | The ESP32 programs: `server`, and `chunk_bench` and `wifi_bench` for measurements |
| `rust/desktop` | The same server for a PC |
| `rust/installer` | `multipotato-setup`: installs the firmware and changes the board's settings |
| `rust/bench` | `wifi-bench`: Wi-Fi tests, and firmware updates over Wi-Fi |
| `rust/codegen` | Makes the ID lists, recipes and login data from the official server's reports |
| `main` | The ESP-IDF web server the project started with |

## Licence

[MIT](LICENSE). The libraries it uses have licences of their own. All of them are permissive, except for `serialport` in the installer, which has the MPL 2.0. The published files come with a list. `rust/firmware/bootloader.bin` is built from [ESP-IDF](https://github.com/espressif/esp-idf) and has the Apache 2.0 licence.

The lists in `rust/core/src/generated` and `rust/land/src/ids.rs` hold names and numbers from the reports of the official Minecraft server. They are only there so that the client understands this server, and the MIT licence does not cover anything in them that belongs to Mojang. This repository contains no code, textures or sounds from Minecraft.

**This is not an official Minecraft product. It is not approved by or associated with Mojang or Microsoft.**
