# claudette-thing

Spotify Car Thing firmware that turns the device into a dedicated display and notification controller for [cmux](https://cmux.com). A Live2D model reacts to bridge/cmux state and surfaces the latest cmux notification in a speech bubble.

![claudette](./claudette.gif)

## Device UI

Four screens, each mapped to a Live2D motion:

| State           | Motion                   | Meaning                                      |
| --------------- | ------------------------ | -------------------------------------------- |
| `connecting`    | `Discharge_idle`         | waiting for the USB bridge                   |
| `waiting`       | `Calm`                   | bridge online, cmux offline                  |
| `connected`     | `Pleased`                | bridge + cmux online, no pending notifications |
| `notifications` | `Surprised` → `Flustered`| latest cmux notification showing             |

The speech bubble shows only the most recent notification, with procedural lip sync while visible. Tap the bubble (or press confirm/back on the device) to dismiss.

Input (evdev):
- knob scroll → (reserved for future navigation)
- confirm / back → clear current notification

## Build

Targets `armv7-unknown-linux-gnueabihf` for the device; the host binary is a normal `cargo build` on macOS.

Prerequisites:
- Rust 1.94.0 (pinned in [`rust-toolchain.toml`](rust-toolchain.toml))
- [Zig](https://ziglang.org) (used as a cross-linker via [`zig-armv7-linux-gnueabihf-cc`](zig-armv7-linux-gnueabihf-cc))
- `adb` on the host Mac
- A Car Thing sysroot unpacked at `.sysroot/armv7-carthing/` (see below)

### Sysroot

1. Dump your Car Thing's firmware with a community tool such as [`bishopdynamics/superbird-tool`](https://github.com/bishopdynamics/superbird-tool) (or terbium) and mount the `system` / `rootfs` partition image locally.
2. Copy the runtime and link-time bits needed by `clawd` out of the mount into `.sysroot/armv7-carthing/`:

   ```bash
   MNT=/path/to/mounted/rootfs
   DEST=.sysroot/armv7-carthing
   mkdir -p "$DEST"/{lib,usr/lib,usr/include}
   rsync -a "$MNT/lib/"         "$DEST/lib/"
   rsync -a "$MNT/usr/lib/"     "$DEST/usr/lib/"
   rsync -a "$MNT/usr/include/" "$DEST/usr/include/"
   ```

3. Verify `.sysroot/armv7-carthing/usr/lib/pkgconfig` exists — `.cargo/config.toml` points `PKG_CONFIG_SYSROOT_DIR` at this tree.

Keep the sysroot out of version control (it's already in `.gitignore`). Don't redistribute it — the Spotify/Amlogic binaries inside are not ours to share.

Device binary:

```bash
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER="$PWD/zig-armv7-linux-gnueabihf-cc" \
  cargo build -p clawd --release --target armv7-unknown-linux-gnueabihf
```

Host bridge:

```bash
cargo build -p clawd --release --bin clawd-bridge
```

Run the host bridge directly (useful for development):

```bash
cargo run -p clawd --bin clawd-bridge
```

By default it runs `adb forward tcp:47821 tcp:47821` and connects to `ws://127.0.0.1:47821/ws`. Override with `--device-url`, `--cmux-socket-path`, or `--cmux-socket-password` as needed.

## Persistent install (macOS LaunchAgent)

Installs `clawd-bridge` + the ARMv7 device binary and registers a LaunchAgent that keeps the USB session alive across logins and device reconnects:

```bash
export CLAWD_CMUX_SOCKET_PASSWORD='your-cmux-socket-password'   # only if external socket auth is enabled
./scripts/install-host-launch-agent.sh
```

This will:

- build and install `clawd-bridge` into `~/Library/Application Support/clawd/bin`
- build and install the ARMv7 device binary alongside it
- install `scripts/host-usb-session.sh` as `~/Library/LaunchAgents/com.claudette-thing.clawd-bridge.plist`
- push and start `clawd` on the Car Thing whenever the session comes up

Uninstall:

```bash
./scripts/uninstall-host-launch-agent.sh
```

## Verify

```bash
cargo test -p clawd
```

## cmux configuration

`clawd-bridge` talks to `cmux` over its local Unix socket, and this repo ships a Claude Code hook that forwards end-of-turn replies to `cmux notify`. Configure `cmux` as follows:

1. **Set socket control mode to full open access.** In `cmux` settings, allow non-child processes to connect to the local socket. If you prefer to keep auth on, set a socket password in `cmux` and export `CLAWD_CMUX_SOCKET_PASSWORD` before launching the bridge or installing the LaunchAgent.
2. **Disable cmux's built-in Claude Code integration** and use the hook in this repo instead: [`scripts/claude-hooks/cmux-notify.sh`](scripts/claude-hooks/cmux-notify.sh). Copy or symlink it into `~/.claude/hooks/` and point your `~/.claude/settings.json` `Stop`, `SubagentStop`, and `PostToolUse` (matcher `Task`) hooks at it. The script resolves the active cmux socket via `/tmp/cmux-last-socket-path`, waits for Claude Code's transcript to flush, and forwards the final assistant reply as the notification body.

For more information, refer to the cmux notification docs: <https://cmux.com/docs/notifications>.

## Credits

Inspired by:

- [itsmaleen/cmux-companion](https://github.com/itsmaleen/cmux-companion)
- [Arcelyth/live-ascii](https://github.com/Arcelyth/live-ascii)

Live2D Cubism Core (`cubismcore.min.js`) is redistributed under its own license from Live2D Inc. — see <https://www.live2d.com/en/download/cubism-sdk/> for terms.

## License

MIT
