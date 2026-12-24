//! Event wake channel for the decide loop. Tests drive this without a live tap.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::event::{ActivityEvent, HidSample, Wake};

struct WakeBus {
    tx: Sender<Wake>,
    rx: Mutex<Receiver<Wake>>,
    live: Mutex<Vec<ActivityEvent>>,
}

static INPUT_PAUSED: AtomicBool = AtomicBool::new(false);

pub fn set_input_paused(paused: bool) {
    INPUT_PAUSED.store(paused, Ordering::Relaxed);
}

pub fn input_paused() -> bool {
    INPUT_PAUSED.load(Ordering::Relaxed)
}

fn bus() -> &'static WakeBus {
    static BUS: OnceLock<WakeBus> = OnceLock::new();
    BUS.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        WakeBus {
            tx,
            rx: Mutex::new(rx),
            live: Mutex::new(Vec::new()),
        }
    })
}

/// Queue a sanitized live event and wake the decide loop.
pub fn push_live(event: ActivityEvent, wake: Wake) {
    if let Ok(mut q) = bus().live.lock() {
        q.push(event);
    }
    notify(wake);
}

pub fn push_hid(sample: HidSample) {
    if input_paused() {
        return;
    }
    push_live(ActivityEvent::Hid(sample), Wake::Hid);
}

/// Drop HID/AX queued while paused so unpause cannot persist the pause window.
pub fn discard_queued_live() {
    let _ = drain_live();
}

pub fn drain_live() -> Vec<ActivityEvent> {
    bus()
        .live
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

pub fn notify(wake: Wake) {
    let _ = bus().tx.send(wake);
}

pub fn notify_control() {
    notify(Wake::Control);
}

/// Block until an event arrives or `timeout` elapses. Never busy-polls.
pub fn wait(timeout: Duration) -> Wake {
    let rx = bus().rx.lock().unwrap_or_else(|e| e.into_inner());
    wait_on(&rx, timeout)
}

pub fn wait_on(rx: &Receiver<Wake>, timeout: Duration) -> Wake {
    match rx.recv_timeout(timeout) {
        Ok(wake) => {
            while rx.try_recv().is_ok() {}
            wake
        }
        Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => Wake::Deadline,
    }
}
