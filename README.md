<!-- markdownlint-disable MD013 MD033 MD041 -->
<!-- Centered HTML header and wide table rows are deliberate on GitHub. -->

<p align="center">
  <img src=".github/assets/social-preview.png" alt="Snapflare: capture, annotate and record your screen" width="820">
</p>

<p align="center">
  <a href="https://github.com/winters27/snapflare/releases/latest"><img src="https://img.shields.io/github/v/release/winters27/snapflare?color=2E2E33&label=release" alt="Latest release"></a>
  <a href="https://github.com/winters27/snapflare/releases"><img src="https://img.shields.io/github/downloads/winters27/snapflare/total?color=2E2E33&label=downloads" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/platform-Windows-2E2E33" alt="Windows">
  <img src="https://img.shields.io/badge/built%20with-Rust-2E2E33?logo=rust" alt="Built with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-2E2E33" alt="Apache 2.0 license"></a>
</p>

<h3 align="center">A snappy screenshot, annotation and screen recording tool, built in pure Rust.</h3>

<p align="center">
  Press a key, drag over what you want, paste it anywhere. Or record it.
</p>

<p align="center">
  <a href="#download">Download</a> &nbsp;·&nbsp;
  <a href="#screenshots">Screenshots</a> &nbsp;·&nbsp;
  <a href="#screen-recording">Recording</a> &nbsp;·&nbsp;
  <a href="#keyboard-shortcuts">Shortcuts</a> &nbsp;·&nbsp;
  <a href="#faq">FAQ</a> &nbsp;·&nbsp;
  <a href="#building-from-source">Build</a>
</p>

## Highlights

Snapflare sits quietly in the tray until you press its key. A screenshot
takes about as long as dragging a box.

- **Instant freeze.** The screen freezes the moment you press the key, so
  open menus and tooltips stay in the shot.
- **Copy only, or edit.** Send the region straight to the clipboard, or open
  the editor. Hold Shift for the other.
- **Edit in place.** The editor opens right where the picture was, with the
  rest of your desktop live around it.
- **Record without fuss.** MP4, MKV or GIF, with your microphone and the PC's
  sound, and a recording survives a crash.
- **Private.** Nothing is uploaded. It only goes online to check for updates.

<p align="center">
  <img src=".github/assets/editor-showcase.png" alt="Snapflare in-place editor with floating glass tool column, step style flyout, OCR text highlight, numbered steps and pixelate redaction" width="880">
  <br>
  <sub>In-place editor over a live desktop: floating glass tool column, step style flyout, OCR-snapped text highlight, numbered steps and pixelate redaction.</sub>
</p>

## Download

Grab it from the [latest release](https://github.com/winters27/snapflare/releases/latest).
Snapflare is for Windows for now: Windows 10 version 1809 or later, or
Windows 11.

| File | What it is |
| --- | --- |
| **`Snapflare.msi`** | The installer. Recommended: it puts Snapflare and its own FFmpeg in Program Files, with a Start menu entry. |
| **`Snapflare-portable.exe`** | The whole app in one file, to run without installing: screenshots, text and QR reading, recording and video conversion. Its FFmpeg is inside it and is unpacked to `%LOCALAPPDATA%\Snapflare\ffmpeg` the first time it is needed. |

Snapflare checks GitHub for a new version once a day (you can turn that off)
and updates itself from the tray menu, installed or portable.

> [!NOTE]
> Snapflare isn't code-signed, so Windows SmartScreen may warn the first time
> you run it. Click **More info**, then **Run anyway**. Each release lists the
> SHA-256 of every file in `SHA256SUMS`.

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <a href=".github/assets/capture-overlay.png"><img src=".github/assets/capture-overlay.png" alt="Snapflare instant-freeze capture overlay with resize handles, inline tools and mode dock"></a>
      <br>
      <sub><b>Capture overlay</b> · Instant freeze with live resize handles, inline tools and mode dock</sub>
    </td>
    <td align="center" width="50%">
      <a href=".github/assets/settings-showcase.png"><img src=".github/assets/settings-showcase.png" alt="Snapflare Settings window with six accent colors and smoked or OLED black glass themes"></a>
      <br>
      <sub><b>Settings</b> · Smoked glass or OLED black, six accents and custom hotkeys</sub>
    </td>
  </tr>
</table>

| Feature | What it does |
| --- | --- |
| **Region capture** | Drag over any part of any monitor, across mixed scaling and multiple screens. |
| **Window and screen capture** | Point at a window and it lights up; click to take just that window. The bar at the top switches to a whole screen or every screen. |
| **Full screen** | Bind a key and it saves every screen to your screenshots folder. |
| **Annotate** | Pen, line, arrow, box, circle, highlighter, text, numbered steps, pixelate or blur, spotlight and a magnifier lens. |
| **Highlight text** | Reads the words in the picture (offline) and snaps to them: drag from one word to another and every word between lights up, line by line. Six looks: marker, clean, swipe, underline, circle and glow. |
| **Numbered steps** | Nine looks (disc, ring, outline, square, halo, pin, hollow, pill and terminal), with the body, ring and digits colored separately and a shadow you can turn off. |
| **Crop** | Trim the picture in the editor; undo brings it back. |
| **Any color** | Palettes, a spectrum for any other color, and an eyedropper that takes one from the picture. |
| **Copy, save, pin** | Copy to the clipboard, save as PNG (or Save as PNG or JPEG), or pin the picture on top of other windows. |
| **Copy only** | Captures go straight to the clipboard, ready to paste into chat, email or docs. Or pick Copy and open the editor to get both. |
| **Capture last region** | Take the same rectangle again, from the tray or its own hotkey. |
| **Recent captures** | Your last 10 captures, copy-only ones too, wait in the tray menu. Click one to copy it again, Shift+click to edit it. Turn it off in Settings and they're deleted. |
| **Copy text from the screen** | Text mode reads the words in a region and copies them, offline, with Windows' own text recognition. Works on pictures, videos and anything you can't select. |
| **Read QR codes** | QR mode reads a code on screen, light or dark, and copies what it holds: a link, a Wi-Fi password, an email address, a phone number or plain text. Links can open in your browser instead (Settings), and holding Ctrl as you let go does the other one. |
| **Scrolling capture** | Scroll mode follows you as you scroll a page, a document or a chat, and stitches it into one tall picture. Sticky headers show once and the scrollbar is left out. A page taller than the screen opens in a scrolling editor with a page map beside it. |
| **File names** | Pick how saves are named (date, app, a counter), or write your own pattern. Two captures in one second never overwrite each other. |
| **Border or shadow** | Every saved or copied screenshot can get a thin border or a soft drop shadow. |
| **Converters** | Images (PNG, JPG, WEBP, BMP) and videos (MP4, MOV, WEBM, MKV, GIF), from the tray. |
| **Any hotkey** | Any key or chord, including Print Screen, F13 to F24, Pause and media keys. |
| **Your accent** | Mono, Pink, Green, Cyan, Yellow or Orange, on a soft charcoal or true black background. |

## Screen recording

| Feature | What it does |
| --- | --- |
| **Screen or region** | Record the screen under the pointer, every screen, or a region you drag. Start and stop from the tray or the Record screen hotkey. |
| **MP4, MKV or GIF** | 30 or 60 fps, three quality steps, and a size cap (Source, 1440p, 1080p or 720p). |
| **Mic and PC sound** | None, Mic, PC or Both, with the microphone of your choice, and each source on its own track if you want it. |
| **Graphics card or processor** | Encode on the graphics card or the processor, or leave it on Auto. |
| **Countdown and clicks** | An optional 3 or 5 second countdown that stays out of the clip, rings where you click, and the mouse pointer in or out. |
| **Pauses, never breaks** | Locking the screen or putting the PC to sleep pauses the recording instead of ending it. |
| **Crash-safe** | If Snapflare crashes or the PC shuts down mid-recording, what was recorded so far is kept, and Snapflare finishes the file the next time it starts. |
| **Annotate a recording** | **Annotate last recording** opens the clip in the editor; what you draw goes into an `_annotated` copy beside it. |

> [!NOTE]
> Recording and video conversion use Snapflare's own trimmed FFmpeg, which
> the installer puts beside the app and the portable exe carries inside it.
> Snapflare checks it before each use and runs only that FFmpeg, never one
> on `PATH`.

## Keyboard shortcuts

Only region capture has a key out of the box (Print Screen). Bind the rest
in Settings, page **Shortcuts**: Capture full screen, Record screen, Capture
last region, Copy screen text, Read QR code and Scrolling capture.

> [!TIP]
> On Windows 11, Print Screen opens the Snipping Tool by default. Snapflare's
> Settings page **Shortcuts** shows the exact switch to turn off, with a
> button that opens it. Or bind any other key you like.

### Capturing

| Key | Does |
| --- | --- |
| Capture key | Capture a region |
| Click | Take the lit window (or screen) |
| `Tab` | Next mode: Region, Screen, All screens, Text, QR, Scroll |
| `Ctrl+A` | Take the screen under the pointer; press again for every screen |
| Hold `Shift` | Flip between the editor and copy only, once (the key can be changed in Settings) |
| Hold `Ctrl` in QR mode | Open a link instead of copying it, or the other way round (the key can be changed in Settings) |
| `Esc` | Cancel |

### In the editor

| Key | Does |
| --- | --- |
| `P` `L` `A` `R` `E` | Pen, line, arrow, box, circle |
| `M` `H` `T` `N` `B` | Highlighter, highlight text, text, numbered step, pixelate or blur |
| `F` `Z` | Spotlight (dim everything else), magnify (a 2x to 4x lens) |
| `C` | Crop: drag a new rectangle or the crop's edges |
| `S` | Select and move what you drew (`Delete` removes it) |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo (`Ctrl+Shift+Z` redoes too) |
| `Ctrl+C` | Copy to the clipboard |
| `Ctrl+Shift+C` | Copy the picture's text (or Shift with the Copy button) |
| `Ctrl+S` or `Enter` | Save |
| `Ctrl+Shift+S` | Save as, with a name and PNG or JPEG |
| `Ctrl+P` | Pin on top of other windows |
| `Esc` | Put the tool down, then close |

## Coming from another tool?

Snapflare covers the everyday loop of the **Windows Snipping Tool**,
**Snip & Sketch**, **ShareX**, **Greenshot**, **Lightshot** and
**Flameshot**: capture a region or record the screen, mark it up, copy or
save it. It keeps to that loop and does it quickly, with no uploaders,
accounts or workflows to set up.

## FAQ

<details>
<summary><b>On Windows 11, how do I make Print Screen open Snapflare?</b></summary>

Open Snapflare's Settings, page **Shortcuts**. While Print Screen is your
capture key, it shows the system switch to turn off (Bluetooth & devices >
Keyboard) and an **Open Windows Settings** button that goes straight there.

</details>

<details>
<summary><b>Can I take a screenshot without the editor opening?</b></summary>

Yes. In Settings, page **General**, set **After a capture** to **Copy
only**. The region goes to your clipboard as soon as you let go. Hold your
switch key (Shift unless you change it) when you want the editor for that one
capture.

</details>

<details>
<summary><b>Where are screenshots and recordings saved?</b></summary>

Screenshots go to your Pictures folder and recordings to your Videos folder,
unless you pick other folders in Settings, page **Files**, where you also
choose how screenshots are named. Copy-only captures go to the clipboard and
are not saved to disk. `Ctrl+Shift+S` (or Shift with the Save button) lets
you pick the name, folder and format.

</details>

<details>
<summary><b>Can I write my own file-name pattern?</b></summary>

Yes. Pick **Custom** under **File names**: settings.json opens with
`FileNamePattern`, which takes `{yyyy}` `{MM}` `{dd}` `{HH}` `{mm}` `{ss}`,
`{date}`, `{time}`, `{app}`, `{title}`, `{w}`, `{h}` and `{n}` (the first free
number). For example `{app} {date} {n}` saves `Chrome 2026-11-19 1.png`.

</details>

<details>
<summary><b>How do I copy text out of a picture or video?</b></summary>

Capture as usual, press `Tab` until the bar says **Text**, and drag over the
words. They are on your clipboard a moment later. Bind **Copy screen text** in
Settings, page **Shortcuts**, to open straight in Text mode. The reading
happens on your computer and nothing is uploaded. Windows reads in the
languages installed for your account.

</details>

<details>
<summary><b>What happens to a recording if Snapflare or the PC crashes?</b></summary>

It is kept. Snapflare writes the recording to a work file as it goes and keeps
a small journal of where it got to. The next time Snapflare starts, it picks
up from that journal and finishes the file in your recordings folder.

</details>

<details>
<summary><b>Does it work with multiple monitors and high-DPI screens?</b></summary>

Yes. The capture spans every monitor and maps your selection back to real
pixels on scaled displays.

</details>

## Building from source

Needs Rust 1.80 or later, on Windows.

```powershell
cd snapflare-rs
cargo test --workspace
cargo build --release -p snapflare
```

The app lands in `snapflare-rs/target/release/`. A local build copies the
`ffmpeg` that `SNAPFLARE_FFMPEG` names (or else the one on `PATH`) next to it
and stamps its size and SHA-256 into the binary; that copy is the only FFmpeg
the build runs. With neither at build time, the build records nothing and
says so.

Releases are built by GitHub Actions when a `v*` tag is pushed: the MSI and
the portable exe, with the trimmed FFmpeg that the FFmpeg workflow builds
(`--features embed-ffmpeg` makes the single-file portable exe, its FFmpeg
inside it).

## License

[Apache License 2.0](LICENSE). See [NOTICE](NOTICE) for the attribution that
goes with it. Bundled components and their licenses are listed in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
