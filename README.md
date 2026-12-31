# McMultiPotato

A Minecraft Java Edition server written in Rust that runs entirely on an ESP32: 520 KB of RAM, no external memory. It is a challenge in performance optimisation: multiplayer on a potato.

An unmodified Minecraft **26.3** client can join, explore an endless generated world with forests, deserts, mountains and seas, and build in it together with up to three other players. What you build survives restarts and power cuts, and players continue where they left, with the items they had.

Everyone starts in creative mode. `/gamemode survival` switches to an early version of survival mode, with mining, crafting, chests, furnaces, farming, health and hunger. Players can fight each other with weapons, armour and shields. Cows, pigs, sheep and chickens live in the grassland. Zombies, skeletons, creepers and spiders come out at night and in dark places. Beds skip the night, bows shoot, and TNT explodes. `/gamemode creative` switches back. Water and lava flow in both. Signs, campfires, cakes, composters, note blocks and many other blocks do what they should when you click on them.

`/time set day` or `night` changes the time, and `/difficulty peaceful` keeps monsters away.

[PLAN.md](PLAN.md) has the status, measurements, design and next steps.

## Run it on a PC

Needs [Rust](https://rustup.rs).

```
cd rust
cargo run --release -p desktop
```

Then join `localhost` with Minecraft 26.3. Only the same PC can connect, unless you pass another address, such as `0.0.0.0:25565`. A number after the address picks another world:

```
cargo run --release -p desktop -- 127.0.0.1:25565 5
```

What you build is saved in `world-<number>.dat` in the current folder.

**Warning:** the server does not check accounts. Don't make it reachable from the internet.

## Run it on an ESP32

Needs an original ESP32 with 4 MB of flash, the `esp` Rust toolchain from [espup](https://github.com/esp-rs/espup), and [espflash](https://github.com/esp-rs/espflash).

1. Create a file `sdkconfig` in the top folder with your Wi-Fi details (2.4 GHz only):

   ```
   CONFIG_ESPSERVER_WIFI_SSID="name"
   CONFIG_ESPSERVER_WIFI_PASSWORD="password"
   ```

2. Create `rust/update-key.txt` with exactly 32 random letters and digits, without a line break. It lets your PC replace the firmware over Wi-Fi.
3. In `rust/firmware/`, hold BOOT on the board and run `cargo run --release --bin server`. The log shows the address to join.

The board also announces a name in the local network: `multipotato-<last number of its address>.local`, for example `multipotato-34.local`. Joining by address is a little faster.

`wifi-bench` needs the update key too, and so does running all tests at once with `cargo test`.

Git ignores both files. **Compiled firmware contains your Wi-Fi password and the update key, so don't share it.**

## Layout

| Folder | Contents |
|---|---|
| `rust/core` | Protocol, terrain, building, storage and connections, independent of the hardware |
| `rust/firmware` | The ESP32 programs: `server`, and `chunk_bench` and `wifi_bench` for measurements |
| `rust/desktop` | The same server for a PC |
| `rust/bench` | `wifi-bench`: Wi-Fi tests, and firmware updates over Wi-Fi |
| `rust/codegen` | Makes the ID lists, recipes and login data from the official server's reports |
| `main` | The ESP-IDF web server the project started with |

## Licence

[MIT](LICENSE). The libraries it uses have licences of their own, all of them permissive.

The lists in `rust/core/src/generated` hold names and numbers from the reports of the official Minecraft server. They are only there so that the client understands this server, and the MIT licence does not cover anything in them that belongs to Mojang. This repository contains no code, textures or sounds from Minecraft.

**This is not an official Minecraft product. It is not approved by or associated with Mojang or Microsoft.**
