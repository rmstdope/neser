# nr-b65j: Linux (GNOME Wayland) check of the wry webview spike

Throwaway branch `nr-b65j-wry-spike`; never merge it. Question: can the desktop UI be TypeScript in a
wry webview beside the native winit+GL game window?

## What the spike does
`web/src/ui/toast_overlay.ts` (transpiled to `src/frontends/native/wry_ui/toast_overlay.js`) runs in a wry webview.
Rust drains `AppContext::take_toasts()` in `about_to_wait` and sends the strings as JSON through
`evaluate_script`. Nothing else crosses; frames never do. A spike-only timer raises
"Hello from TypeScript in a webview (N)" about every 5 s (every 600 loop ticks, first at tick 300).
- macOS: transparent child webview over the game window (done: works, toast shows over the live game).
- Linux: wry's `build_as_child` is X11-only, so Linux opens a **separate GTK window** ("NESER UI (wry spike)")
  beside the game window, and GTK events are pumped from winit's `about_to_wait`. **This path has not been compiled
  or run by me (no Linux machine): expect to fix small compile errors.**

## Run it (GNOME on Wayland, Ubuntu/Debian names)
```bash
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libxdo-dev \
  libssl-dev libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev libegl1-mesa-dev cmake git curl
curl https://sh.rustup.rs -sSf | sh            # then restart the shell
git clone https://github.com/rmstdope/neser.git && cd neser
git checkout nr-b65j-wry-spike
git submodule update --init --recursive
echo "$XDG_SESSION_TYPE"                        # must print: wayland
cargo build --features wry-ui                   # slow first build (~15 min); `cargo` picks the rust-toolchain.toml
WAYLAND_DISPLAY=$WAYLAND_DISPLAY ./target/debug/neser roms/nes/rainwarrior/palette.nes
```
(`gst`/other webkit packages may be asked for; `libwebkit2gtk-4.1-dev` is what wry 0.57 needs.)
If the build fails, paste the error: the likely spots are `src/frontends/native/wry_ui/mod.rs` (the
`#[cfg(target_os = "linux")]` block) and the `gtk` dependency in Cargo.toml.

## Please report, per item: works / broken / n/a, plus what you saw
1. Does it build and start; do both windows appear (game window and the "NESER UI" window)? Copy any stderr.
2. Does the toast text "Hello from TypeScript in a webview (N)" appear in the UI window within ~10 s?
3. Does the game keep running at full speed (no stutter) while the UI window is open? Does audio keep playing?
4. Keyboard: with the game window focused, do the game keys (arrows, Z, X, Enter) still work? Does focus ever jump to the UI window?
5. Moving/resizing/fullscreening the game window (Ctrl+F): does the UI window follow, stay on top, or get lost?
6. Any Wayland warnings (`Gdk-WARNING`, `xdg_`, `WebKit`) in the terminal; anything blank, black or flickering?
7. Same run with `GDK_BACKEND=x11 WAYLAND_DISPLAY= ./target/debug/neser ...` is *not* required (X11 is out of scope), only if it explains a failure.
