# sleepless

Keeps a Windows laptop awake when power settings are locked by policy.

- Calls `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)`
  so the system and display do not go to sleep while the program runs.
- Every 4m55s moves the mouse by 1px, alternating left and right, to reset the user idle
  timer (covers idle screen lock and "away" status).

No admin rights and no dependencies are required.

## Usage

```sh
cargo build --release
./target/release/sleepless.exe        # default interval 295s
./target/release/sleepless.exe 60     # custom interval in seconds
```

The release build has no console window and runs in the background. The debug build
(`cargo run`) keeps the console and stops with Ctrl+C. The execution state is released
automatically when the process exits.

Stop the background instance:

```sh
taskkill //f //im sleepless.exe    # from Git Bash
```

## Autostart on logon

Copy the exe into the user Startup folder (no admin needed):

```sh
cp target/release/sleepless.exe "$APPDATA/Microsoft/Windows/Start Menu/Programs/Startup/"
```

For a custom interval, put a shortcut there instead, with the interval as an argument.
