# nr-b65j: can the desktop UI be TypeScript in a wry webview beside the native game window?

Spike bead nr-b65j. Spike code lives on the unmerged branch `nr-b65j-wry-spike` (last commit
`a6a68ed5`); it is never merged. This file is the only thing that reaches main.

## What was tried

One real surface, the toast overlay (`web/src/ui/toast_overlay.ts`, `createToastOverlay`), bundled
into one inline page and shown in a wry webview next to the live winit + GL game window. The game
stays native. Only UI state crosses the bridge: `AppContext::take_toasts()` strings, sent as JSON
through `evaluate_script`. Frames never cross. A spike-only timer raised "Hello from TypeScript in
a webview (N)" every few seconds.

Checked on macOS (WKWebView) and on Linux, GNOME Wayland (WebKitGTK, Ubuntu VM with no GPU, run
with `LIBGL_ALWAYS_SOFTWARE=1`, so any speed observation there is llvmpipe, not wry).

## Verdict

**Go on macOS. No-go on Linux Wayland for the form the spike asked about** (a TypeScript UI inside,
or overlaid on, the game window). **Overall: no-go for replacing egui in a single window on every
OS; go only if the navigator accepts that on Linux Wayland the TypeScript UI is a separate window.**

The bridge idea itself is sound: toast strings crossed in both environments, the game kept full
speed and audio, and the existing web TypeScript ran unchanged. What fails is embedding on Wayland.

## Problems found, per OS

### macOS (WKWebView)

Works: `toast_overlay.ts` renders as a transparent child webview over the live game window, with
only toast JSON crossing the bridge.

- The toast page needs an explicit transparent background, or the child covers the game.
- Keyboard focus with the child webview over the game was not tested.
- Not checked: a webview that has to accept clicks while the game stays visible beneath it, and
  fullscreen interplay. Only the passive toast overlay was shown.

### Linux, GNOME Wayland (WebKitGTK)

- **Embedding is impossible.** wry's `build_as_child` is X11-only on Linux, and a Wayland client
  cannot place a surface inside another toplevel. The spike therefore opens a separate GTK window,
  "NESER UI (wry spike)", beside the game. Confirmed on the VM: it can be switched to, moved and
  closed independently of the game window.
- **It does not follow the game.** When the game window is moved, or goes fullscreen, the UI window
  stays where it is and ends up hidden behind the game. A toast shown in it during fullscreen play
  is invisible, so an in-game overlay (toasts, a menu over the picture) cannot be done this way.
- **The webview and the game's GL share a thread and fight over the current GL context.** With the
  webview, the first run panicked at start in egui_glow (`painter.rs:514`, "Unable to create
  Texture object"): `gtk::init` and the WebKitGTK webview, and each `ui.pump()`, leave another (or
  no) GL context current. Fixed in the spike by re-binding the game's context
  (`GlBackend::make_current`) after creating the webview and after every pump. Any real
  integration must keep that rule on every tick, or move the game's GL off that thread. macOS does
  not hit it (WKWebView renders out of process).
- **GTK has to be pumped from winit's loop** (`about_to_wait`), a hand-made integration of two
  event loops that needs care in a real build.
- Build needs system packages (`libgtk-3-dev`, `libwebkit2gtk-4.1-dev`, `libxdo-dev`) and adds a
  long first build; the `gtk` crate is a Linux-only dependency alongside wry.
- Everything else checked came out clean: both windows appear, toasts show in the UI window within
  seconds, game and audio run at full speed with it open, game keys work with the game window
  focused, focus never jumped to the UI window, and no Gdk, xdg or WebKit warnings appeared.

### Not checked (out of scope)

Windows, Linux X11 (where `build_as_child` should work), input focus routing beyond the notes above,
and any surface that needs input from the webview back to the game (the bridge was one-way).

## What this means for the migration

- A single-window TypeScript UI cannot be the same code path on macOS and Linux Wayland. Either
  Linux Wayland gets a separate UI window (fine for a settings or debugger panel, wrong for toasts
  and anything drawn over the picture), or those in-picture elements stay native (egui or a small
  renderer in the GL pass) while panel-style surfaces move to TypeScript.
- If the navigator wants to continue, the next bead should pick the split above, then prove one
  panel-style surface with input going back through the bridge, on Wayland first.

## Evidence

Run on the unmerged branch `nr-b65j-wry-spike`: macOS screenshots of the toast over the game
(`b423d7c1` and earlier), Linux run on the navigator's Ubuntu VM at `a6a68ed5`, results as above.
