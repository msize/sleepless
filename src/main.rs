//! Keeps a Windows machine awake when power settings are locked.
//!
//! Two mechanisms are combined:
//! 1. `SetThreadExecutionState` tells the power manager the system and display
//!    are in use (same API video players and PowerToys Awake use).
//! 2. A periodic 1px mouse nudge via `SendInput` resets the user idle timer,
//!    which covers idle-based screen lock and "away" presence status.

// Release builds run without a console window; debug builds keep it for output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{env, process, thread, time::Duration};

const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;

const INPUT_MOUSE: u32 = 0;
const MOUSEEVENTF_MOVE: u32 = 0x0001;

const DEFAULT_INTERVAL_SECS: u64 = 4 * 60 + 55;

#[repr(C)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

// MOUSEINPUT is the largest member of the INPUT union, so this layout matches.
#[repr(C)]
struct Input {
    kind: u32,
    mi: MouseInput,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
}

fn nudge_mouse(dx: i32) -> bool {
    let input = Input {
        kind: INPUT_MOUSE,
        mi: MouseInput {
            dx,
            dy: 0,
            mouse_data: 0,
            flags: MOUSEEVENTF_MOVE,
            time: 0,
            extra_info: 0,
        },
    };
    unsafe { SendInput(1, &input, size_of::<Input>() as i32) == 1 }
}

fn parse_interval() -> Duration {
    let Some(arg) = env::args().nth(1) else {
        return Duration::from_secs(DEFAULT_INTERVAL_SECS);
    };
    match arg.parse::<u64>() {
        Ok(secs) if secs > 0 => Duration::from_secs(secs),
        _ => {
            eprintln!("usage: sleepless [interval-seconds]  (default {DEFAULT_INTERVAL_SECS})");
            process::exit(2);
        }
    }
}

fn main() {
    let interval = parse_interval();

    // The flags stay in effect until the thread exits, so no cleanup is needed.
    if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) } == 0 {
        eprintln!("warning: SetThreadExecutionState failed, relying on mouse nudges only");
    }

    println!("sleepless: nudging mouse every {}s, press Ctrl+C to stop", interval.as_secs());

    let mut dx = -1;
    loop {
        thread::sleep(interval);
        if !nudge_mouse(dx) {
            eprintln!("warning: SendInput failed");
        }
        dx = -dx;
    }
}
