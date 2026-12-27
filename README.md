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
