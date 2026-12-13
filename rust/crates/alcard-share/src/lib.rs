// SPDX-License-Identifier: GPL-3.0-or-later
//! Outgoing shares. The caller owns cancellation and user decisions.
mod archive;
use alcard_bluetooth::{Device, Push};
pub use archive::{prepare, Batch};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Io,
    Space,
    Changed,
    Cancelled,
    Bluetooth(alcard_bluetooth::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::StorageFull {
            Self::Space
        } else {
            Self::Io
        }
    }
}
fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
pub enum Decision {
    Retry,
    Skip,
}
pub enum Event {
    Connecting,
    Waiting,
    File {
        index: usize,
        name: String,
        bytes: u64,
        base: u64,
    },
    Progress(u64),
    Failed(Error, mpsc::Sender<Decision>),
    Finished {
        sent: usize,
        skipped: usize,
        cancelled: bool,
    },
}

trait Session: Sized {
    fn open(device: &Device) -> Result<Self, Error>;
    fn send(
        &self,
        file: &Path,
        cancel: &AtomicBool,
        progress: impl FnMut(u64),
    ) -> Result<(), Error>;
}
impl Session for Push {
    fn open(device: &Device) -> Result<Self, Error> {
        Push::open(device).map_err(Error::Bluetooth)
    }
    fn send(
        &self,
        file: &Path,
        cancel: &AtomicBool,
        progress: impl FnMut(u64),
    ) -> Result<(), Error> {
        Push::send(self, file, cancel, progress).map_err(Error::Bluetooth)
    }
}
pub fn send(batch: Batch, device: &Device, cancel: &AtomicBool, notify: impl FnMut(Event)) {
    run::<Push>(batch, device, cancel, notify)
}
fn run<S: Session>(
    batch: Batch,
    device: &Device,
    cancel: &AtomicBool,
    mut notify: impl FnMut(Event),
) {
    let mut session = None;
    let (mut sent, mut skipped, mut base) = (0, 0, 0);
    'files: for (i, item) in batch.items.iter().enumerate() {
        loop {
            if check(cancel).is_err() {
                break 'files;
            }
            notify(Event::File {
                index: i,
                name: item.name().into(),
                bytes: item.len,
                base,
            });
            let result = (|| {
                item.check()?;
                if session.is_none() {
                    notify(Event::Connecting);
                    session = Some(S::open(device)?);
                }
                check(cancel)?;
                item.check()?;
                notify(Event::Waiting);
                session.as_ref().unwrap().send(&item.path, cancel, |n| {
                    notify(Event::Progress(n.min(item.len)))
                })
            })();
            match result {
                Ok(()) => {
                    sent += 1;
                    base += item.len;
                    break;
                }
                Err(e) => {
                    session = None;
                    if check(cancel).is_err() {
                        break 'files;
                    }
                    let (tx, rx) = mpsc::channel();
                    notify(Event::Failed(e, tx));
                    loop {
                        if check(cancel).is_err() {
                            break 'files;
                        }
                        match rx.recv_timeout(Duration::from_millis(100)) {
                            Ok(Decision::Retry) => break,
                            Ok(Decision::Skip) => {
                                skipped += 1;
                                continue 'files;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break 'files,
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                    }
                }
            }
        }
    }
    drop(session);
    let cancelled = sent + skipped < batch.items.len();
    drop(batch);
    notify(Event::Finished {
        sent,
        skipped,
        cancelled,
    });
}
#[cfg(test)]
mod tests;
