# Budget checks runbook (slice M, piece 12)

For the coordinator. These runs are live: they start a real Snapflare on
Brandon's PC, so they run only after Brandon has quit his own copy, and never
inside a build-slot job.

## Before any live run (PLAN 8.3)

1. Quit every Snapflare and the app it replaced (tray icon, Quit), and check
   in Task Manager that neither is left.
2. Back up the per-user keys and folders. The script prints the dated backup
   folder; keep that path for the restore.

   ```powershell
   $plan = "<the folder that holds live-backup>"
   & "$plan\live-backup\backup.ps1"
   ```

3. Run with autostart off: `$env:SNAPFLARE_NO_AUTOSTART = '1'` in the shell
   that starts the build.
4. Start builds from Brandon's shell or through `explorer.exe`, never from
   inside a packaged app.

## After every live run

1. Quit the Snapflare that ran.
2. Restore:

   ```powershell
   & "$plan\live-backup\restore.ps1" -Backup <the dated folder>
   ```

3. Remove the build folders below once their results are written down.

## The builds

Each build goes into its own target folder, never `target\release` (that is
Brandon's test copy). From `snapflare-rs`, through build-slot as usual:

- Probe, shipped code (`target\m-probe\release\snapflare.exe`):
  `cargo build --release --target-dir target/m-probe -p snapflare`
- Soak (`target\m-soak\release\snapflare.exe`):
  `cargo build --release --features soak --target-dir target/m-soak -p snapflare`
- P0 abort (`target\m-p0-abort\release\snapflare.exe`):
  `CARGO_PROFILE_RELEASE_PANIC=abort cargo build --release
  --target-dir target/m-p0-abort -p snapflare`

The probe needs no special build: it is in every build and turns on with
`SNAPFLARE_RESOURCE_LOG=1`. The probe build is also P0's unwind build.

## The probe

- On with `SNAPFLARE_RESOURCE_LOG=1` in the environment Snapflare starts with.
- It writes `%LOCALAPPDATA%\Snapflare\resource.log` (the state folder),
  rotating at 1 MB into `resource.log.1`.
- One line per sample: at each window close or capture end (`kind=event`),
  5 s and 11 s after it (`+5s`, `+11s`), and once a minute (`minute`). A mark
  adds `B1` and `B2`, 6 s apart.
- The fields: `private_ws` in bytes (`unsupported` fails a row, it never
  passes one), `private_usage`, `handles`, `gdi`, `user`,
  `threads=[name:count,...]`, `modules` and, after a mark,
  `vs_B=+n[...]-n[...]`, `cycles`, `wakes=init,events,timer,woken`,
  `signals_turns`, `top=[owner:bytes,...]`, and `self=` naming the probe's own
  thread, file and wake.
- A mark, from a second shell while the probed copy runs. Exit code 0 means
  taken; 1 means no Snapflare is running or it did not answer. The probe takes
  `B1` and `B2`, and the next close or capture end carries the label. Snapflare
  is a GUI exe, so `& $exe ...` returns at once and `$LASTEXITCODE` is stale;
  wait for the process and read its own exit code. A label with a space keeps
  its inner quotes, since `Start-Process` joins its arguments as they are:

  ```powershell
  $mark = @('--resource-mark', '"settings close"')
  (Start-Process $exe -ArgumentList $mark -Wait -PassThru).ExitCode
  ```

## M0b: the tray idle row (10 MB)

1. Backup (above). Start the probe build fresh:

   ```powershell
   # From snapflare-rs in the build's worktree.
   $exe = (Resolve-Path target\m-probe\release\snapflare.exe).Path
   $env:SNAPFLARE_NO_AUTOSTART = '1'
   $env:SNAPFLARE_RESOURCE_LOG = '1'
   Start-Process $exe
   ```

2. The named warm-up: open Settings from the tray menu and close it.
3. Send a mark and check it printed `0`, then touch nothing for 60 s:

   ```powershell
   $mark = @('--resource-mark', '"tray idle"')
   (Start-Process $exe -ArgumentList $mark -Wait -PassThru).ExitCode
   ```

4. Read the first `kind=minute` line at least 60 s after the mark in
   `%LOCALAPPDATA%\Snapflare\resource.log`.
5. Pass: `private_ws` at or under 10,485,760 bytes (10 MB); `wakes=` shows only
   the minute sample's own timer wake and no events; the thread list holds no
   thread beyond the listed ones (`signals`, `recent`, `probe-write`,
   `softbuffer_0.4.8_dc_allocator`, the main thread, and the OS's pool and
   loader threads).
6. Quit, restore.

Write the line, the verdict and the build's commit in `PROOF.md` under
"M0b tray idle", with the date.

## P0: unwind against abort

The size half was measured at the build (`BUILD-LOG.md`, piece 12). The idle
half:

1. Backup. Run M0b's steps 1 to 4 with the probe exe, write down `private_ws`,
   quit.
2. The same with the P0 abort exe.
3. Pass: the unwind reading is within `T(close)` of the abort reading. With the
   bootstrap cut, `T(close)` is its 1 MB ceiling.
4. Restore. Write both readings, both exe sizes and the verdict in `PROOF.md`
   under "P0".

## Soak 50 and cycles

The soak build never touches Brandon's settings, state, saves, recent
captures, clipboard or toasts:

- its instance lock is in `%TEMP%\snapflare-soak\lock`, taken before anything
  else: a second soak start while one runs exits 1 and writes nothing;
- every other folder is in the run's own fresh folder,
  `%TEMP%\snapflare-soak\run-<unix seconds>-<pid>`; old run folders are left
  for step 6;
- hotkeys and update checks are off, and notices go to `soak-run.log`;
- the clipboard is saved to `clipboard.bin` there before the run and put back
  after it, and both say so in `soak-run.log`;
- a soak exe started with no plan (`cycles` or `soak <n>`) exits 1.

The soak's copies do not write the clipboard history or cloud exclusion
formats, so a soak run would add its pictures to Windows' clipboard history.
History is off on this PC; turn it off first on any other.

Run it while Brandon is away. Do not lock the session (the display is kept
on): a unit that saw a lock or any input is void and runs again once 60 s pass
with no input. The screen must be at least 1380 x 820 with its top left at
(0, 0): the last region is 1280 x 720 at (100, 100).

1. Backup (the isolation is the guard; the backup is the safety net).
2. Start. The argument `cycles` in place of `'soak', '50'` runs 20 open and
   close cycles of Settings, Welcome, the tray menu and the editor instead. The
   run quits at its end.

   ```powershell
   $soak = (Resolve-Path target\m-soak\release\snapflare.exe).Path
   $env:SNAPFLARE_NO_AUTOSTART = '1'
   Start-Process $soak -ArgumentList 'soak', '50' -Wait
   ```

3. Results, in the run folder (the newest `%TEMP%\snapflare-soak\run-*`):
   `resource.log` (each unit's close stamped `soak i/50` or
   `cycle c <window>`, with its `+5s` and `+11s` lines) and `soak-run.log`
   (the clipboard save, seeding, pauses, void units, the end, the restore).
4. Soak 50: the highest `private_ws` of the `+11s` lines of iterations 41 to 50
   against the mean of iterations 6 to 15; the GDI and kernel handles of each
   `+11s` line equal iteration 2's. Cycles: GDI and kernel handles of each
   `+11s` line equal cycle 2's.
5. A killed run leaves its clipboard in its run folder's `clipboard.bin`; a
   later soak start leaves that folder alone.
6. Read the last lines of each run folder's `soak-run.log`. Delete
   `clipboard.bin` only once a line there says `the clipboard was restored`;
   any other restore line (or none, after a kill) means the clipboard is still
   only in that file. Then restore (above), then delete
   `%TEMP%\snapflare-soak`.

Write the readings and the verdict in `PROOF.md` under "Soak 50" (and
"Cycles").

## The editor's first frame after an idle trim

After 2 s idle the editor lets go of its glass and sprites, so its next first
frame builds them again. Time that frame against today's build (Brandon's test
copy, `target\release\snapflare.exe`; write down its commit).

1. Backup. Start the probe build with the frame log on:

   ```powershell
   $env:SNAPFLARE_NO_AUTOSTART = '1'
   $env:SNAPFLARE_FRAME_LOG = '1'
   Start-Process $exe
   ```

2. Take a region capture so the editor opens, then close it.
3. Touch nothing for 5 s (past the 2 s settle), then take the same capture
   again and close it.
4. In `%TEMP%\snapflare-frames.log`, the second session's first frame `total`
   (ms) is the reading.
5. Quit, and run steps 1 to 4 with today's build in place of `$exe`.
6. Restore. Write both readings, both commits and the difference in `PROOF.md`
   under "Editor first frame after idle".

## Not built

- The budget statistics (bootstrap slack, `rows <class> <n>`, `--plant-leak`,
  exact live bytes at 4K, M0a's first-use sets, `--gate control`, the counting
  allocator): cut by Brandon.
- `--gate threads`: the thread gate is not in slice M's pieces.
- `--audio-pump {"soak": "idle"}`: the pump is slice V's.

## Cleanup

Delete every `target\m-*` folder made for these runs once their results are in
`PROOF.md`.
