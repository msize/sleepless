# sleepless

Keeps a Windows laptop awake when power settings are locked by policy.

- Calls `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)`
  so the system and display do not go to sleep while the program runs.
- Every 4m55s moves the mouse by 1px, alternating left and right, to reset the user idle
  timer (covers idle screen lock and "away" status).

No admin rights are required.

## Usage

Every launch is a toggle:

- no instance running: starts a background daemon, shows a tray icon and the
  `Sleepless ON` notification
- instance running: stops it and shows the `Sleepless OFF` notification

```sh
cargo build --release
./target/release/sleepless.exe        # toggle, default interval 295s
./target/release/sleepless.exe 60     # toggle, custom interval in seconds
```

The launcher returns immediately, the daemon runs detached without a console window.
The running state is a named event `Local\sleepless-stop` in the user session, so the
check does not depend on process names and two daemons cannot run at once.

Force stop, if ever needed:

```sh
taskkill //f //im sleepless.exe    # from Git Bash
```

## Autostart on logon

Copy the exe into the user Startup folder (no admin needed):

```sh
cp target/release/sleepless.exe "$APPDATA/Microsoft/Windows/Start Menu/Programs/Startup/"
```

For a custom interval, put a shortcut there instead, with the interval as an argument.
