Snapflare icons

A brushed-metal "S" on a clear background, from the logo Brandon approved on
2026-11-20 (a 1254 px transparent PNG kept with the design boards).

Everything here is made by tools/make_snapflare_icons.py from that PNG
(python icons/tools/make_snapflare_icons.py <logo.png>; needs Pillow, numpy
and potracer):

- 97 px and up: the mark itself, resized with Lanczos on premultiplied
  alpha, so its clear edge never turns grey.
- 33 to 96 px: the same plus a 0.5 px dark edge, so it holds on a light
  taskbar.
- 16 to 32 px (taskbar, tray, title bar): a vector trace of the mark filled
  with the metal's three tones (#F4F4F6, #B9BAC2, #8E8F98 at 135 degrees)
  and a 1 px dark edge (#1A1A1E at 55 %); a resized photo is mush there.

Files:
- snapflare.svg: the traced mark with the metal gradient.
- snapflare-small.svg: the same with its dark edge, for small use.
- snapflare-icon-master.png: 1024x1024 render of the mark.
- Snapflare.ico: Windows ICO with 16, 20, 24, 32, 40, 48, 64, 96, 128, 256 px.
  snapflare-rs/wix/Snapflare.ico is a copy for the MSI.
- windows_png/: the same sizes as separate PNGs.
- linux_hicolor/: freedesktop hicolor sizes. The app embeds three of them:
  256x256 for its windows and toasts, 32x32 for the tray icon, 16x16 for the
  title bar.
- Snapflare.icns: the macOS app icon (16 to 1024 px), written by Pillow, so
  no Mac is needed.
- macos_iconset/Snapflare.iconset/: the same as loose PNGs, for
  iconutil -c icns Snapflare.iconset if a Mac build prefers it.
- macos_menubar_template/: black alpha templates of the traced mark for the
  macOS menu bar.
- snapflare-rs/crates/snapflare-app/assets/logo-22.png, -64, -84: the marks
  the app draws in its own windows (title strip, About, Welcome).
