<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/confey-logo-horizontal-on-dark.svg">
    <img src="assets/brand/confey-logo-horizontal-on-light.svg" alt="Confey" width="360">
  </picture>
</h1>

Turn your Android phone into a virtual Xbox 360 gamepad for your Windows PC, over the local network.

> **Status:** early development. Pairing and gamepad input work end to end on Windows and Android.

## How it works

1. The host (`confey-host-gui` window, or the `confey-host` command line) runs on the PC and exposes a virtual Xbox 360 controller.
2. The Android app discovers the PC on the same network and pairs with it.
3. Touches on the on-screen layout are sent to the PC as full gamepad state, encrypted.
4. The host answers with short encrypted acks, so the phone notices when the PC stops answering.

## Scope (v1)

- Host: Windows only.
- Client: Android only.
- Gamepad only: no mouse, keyboard, or video streaming.

## Requirements

- Windows PC with the [ViGEmBus](https://github.com/nefarius/ViGEmBus) driver installed. Note that ViGEmBus was archived in November 2023: it still works, but receives no further updates.
- Android phone on the same network.

## Building

```sh
cargo build --workspace
cargo test --workspace
```

## Building the Android app

Requirements: JDK 17 or newer, the Android SDK with NDK 28.2 and platform 37.1, Rust with the Android targets, and `cargo-ndk`.

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk --locked
export ANDROID_HOME=~/android-sdk ANDROID_NDK_HOME=$ANDROID_HOME/ndk/28.2.13676358
cd android && ./gradlew :app:assembleDebug
```

Gradle builds the Rust core for every ABI and generates the Kotlin bindings itself. The APK ends up in `android/app/build/outputs/apk/debug/`. Install it with `adb install -r`.

If Wi-Fi drops or the host app restarts mid-game, the phone shows **Reconnecting…** over the pad and reconnects on its own for up to 30 seconds. Held buttons are sent again as soon as the PC is back. If the PC got a new address, the phone finds it again over mDNS. Quick detection needs a host from this release. An older host still works, but the phone notices that it is gone only when sending fails on the phone itself.

## Running the host (Windows)

### Window

`confey-host-gui` is the host with a window, built with Slint. Start it, press **Pair new phone**, and scan the QR code with the Confey app. The window shows the host status, the connected phone and the paired phones, where you can give each one a nickname or unpair it.

- Closing the window hides it in the system tray. Quit from the tray menu, which also removes the virtual gamepad.
- If the ViGEmBus driver is missing, the window explains how to install it and offers a Retry button.
- On first run Windows Defender Firewall asks whether to allow Confey on private networks. Allow it, or phones cannot reach the PC.
- Build it for Windows with `cargo build -p confey-host-gui --release`. It is left out of the default workspace members so that `cargo` on Linux still works without Slint's system libraries. Cross-compiling from Linux or WSL works with `--target x86_64-pc-windows-gnu`.
- Releases are built with `--features skia`, which draws much sharper text. It needs the MSVC toolchain, so leave it off when cross-compiling with mingw.

### Command line

```sh
confey-host run --pair     # shows a QR code that lets one new phone pair
confey-host run            # later runs: only paired phones can connect
confey-host devices        # list paired phones
confey-host unpair <key>   # forget a phone
```

- Install ViGEmBus first. The host exits with a clear error if the driver is missing.
- On first run Windows Defender Firewall asks whether to allow the host on private networks. Allow it, or phones cannot reach the PC.
- Keys and paired devices live in your user data directory (`confey-host --help` for `--data-dir`).
- Use `--backend log` to try the host on any OS without creating a pad.

## Testing the link

`confey-probe` exercises the network layer without a phone or a gamepad driver.

```sh
# terminal 1: a host that logs received input and prints its key
cargo run -p confey-probe -- serve

# terminal 2: a synthetic phone that finds the host over mDNS
cargo run -p confey-probe -- send --host-key <key printed by serve>
```

### Measuring latency

`serve` echoes every packet back, and `send` times each echo with its own clock. That is the round trip time (RTT): phone to host and back. Phone and PC clocks are never compared, so the numbers hold over a real network. `send` prints loss, RTT min/mean/p50/p95/p99/max and jitter. `--csv rtt.csv` saves `seq,rtt_us` per echo.

```sh
cargo run --release -p confey-probe -- send --host-key <key> --addr <host ip>:<port> --seconds 30 --csv rtt.csv
```

The one-way figure it prints is only `RTT p50 / 2`. It assumes both directions take equally long. It is an estimate, not a measurement.

For Wi-Fi numbers, run `send` on a device that is on Wi-Fi and keep the host PC on its normal connection.

To test a bad network without root, put `lag` between the two and point `send` at its `--listen` address. Delay, jitter and loss apply in each direction, so `--loss 5` loses about 9.75% of round trips.

```sh
cargo run --release -p confey-probe -- lag --listen 0.0.0.0:47002 --to <host ip>:<port> --delay-ms 20 --jitter-ms 5 --loss 5
```

Jitter reorders datagrams, and the host and phone both drop a datagram older than the newest one they have seen. Heavy jitter therefore shows up as extra loss.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

The bundled Inter and Nunito fonts are under the SIL Open Font License 1.1. See [OFL-Inter.txt](assets/brand/fonts/OFL-Inter.txt) and [OFL-Nunito.txt](assets/brand/fonts/OFL-Nunito.txt).

The `confey-host-gui` binary links Slint under its GPL-3.0-only option, so that binary is distributed under GPLv3.
