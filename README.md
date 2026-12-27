# confey

Turn your Android phone into a virtual Xbox 360 gamepad for your Windows PC, over the local network.

> **Status:** early development. Nothing is usable yet.

## How it works

1. `confey-host` runs on the PC and exposes a virtual Xbox 360 controller.
2. The Android app discovers the PC on the same network and pairs with it.
3. Touches on the on-screen layout are sent to the PC as full gamepad state, encrypted.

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

## Running the host (Windows)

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

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
