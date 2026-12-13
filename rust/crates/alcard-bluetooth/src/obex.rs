// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use futures_lite::{future::poll_once, StreamExt};
use std::{path::Path, time::Instant};
use zbus::{MatchRule, MessageStream};

const ROOT: &str = "/org/bluez/obex";
const CLIENT: &str = "org.bluez.obex.Client1";
const TRANSFER: &str = "org.bluez.obex.Transfer1";
const PUSH: &str = "org.bluez.obex.ObjectPush1";

pub struct Push {
    conn: Connection,
    owner: String,
    session: OwnedObjectPath,
}
impl Push {
    pub fn open(device: &Device) -> Result<Self> {
        zbus::block_on(async {
            let conn = zbus::connection::Builder::session()
                .method_timeout(Duration::from_secs(25))
                .build()
                .await
                .map_err(|_| Error::Unavailable)?;
            Self::on_bus(conn, device).await
        })
    }
    async fn on_bus(conn: Connection, device: &Device) -> Result<Self> {
        let owner = owner(&conn, "org.bluez.obex")
            .await
            .map_err(|_| Error::Unavailable)?;
        let options = HashMap::from([
            ("Target", zbus::Variant::from("opp")),
            ("Source", zbus::Variant::from(device.source.as_str())),
        ]);
        let session = conn
            .call_method(
                Some(owner.as_str()),
                ROOT,
                Some(CLIENT),
                "CreateSession",
                &(device.address.as_str(), options),
            )
            .await
            .and_then(|r| r.body().deserialize())
            .map_err(|_| Error::Connect)?;
        Ok(Self {
            conn,
            owner,
            session,
        })
    }
    pub fn send(
        &self,
        path: &Path,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64),
    ) -> Result<()> {
        let file = path
            .to_str()
            .filter(|_| path.is_absolute())
            .ok_or(Error::InvalidFile)?;
        zbus::block_on(async {
            let owner = self.owner.as_str();
            // Subscribe before SendFile: a tiny transfer may complete before its reply.
            let rule = MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender(owner)
                .interface(PROPS)
                .member("PropertiesChanged")
                .build()
                .map_err(|_| Error::Transfer)?;
            let mut signals = MessageStream::for_match_rule(rule, &self.conn, None)
                .await
                .map_err(|_| Error::Transfer)?;
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let (path, initial): (OwnedObjectPath, Props) = self
                .conn
                .call_method(Some(owner), &self.session, Some(PUSH), "SendFile", &(file,))
                .await
                .and_then(|r| r.body().deserialize())
                .map_err(|_| Error::Transfer)?;
            let result = self
                .monitor(&path, initial, &mut signals, cancel, &mut progress)
                .await;
            if matches!(result, Err(Error::Cancelled | Error::Timeout)) {
                let _ = self
                    .conn
                    .call_method(Some(owner), &path, Some(TRANSFER), "Cancel", &())
                    .await;
            }
            result
        })
    }
    async fn monitor(
        &self,
        path: &OwnedObjectPath,
        initial: Props,
        signals: &mut MessageStream,
        cancel: &AtomicBool,
        progress: &mut impl FnMut(u64),
    ) -> Result<()> {
        let mut bytes = 0;
        let mut activity = Instant::now();
        let mut check = Instant::now();
        let mut next = Some(initial);
        loop {
            if let Some(p) = next.take() {
                if let Some(n) = p
                    .get("Transferred")
                    .and_then(|x| u64::try_from(x).ok())
                    .filter(|n| *n > bytes)
                {
                    bytes = n;
                    progress(n);
                    activity = Instant::now();
                }
                match string(&p, "Status") {
                    Some("complete") => return Ok(()),
                    Some("error") => return Err(Error::Transfer),
                    _ => {}
                }
            }
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            if activity.elapsed() >= Duration::from_secs(120) {
                return Err(Error::Timeout);
            }
            if let Some(message) = poll_once(signals.next()).await {
                let msg = message
                    .ok_or(Error::Transfer)?
                    .map_err(|_| Error::Transfer)?;
                let header = msg.header();
                if header.sender().map(|s| s.as_str()) != Some(&self.owner)
                    || header.path().map(|p| p.as_str()) != Some(path.as_str())
                {
                    continue;
                }
                let (iface, properties, _): (String, Props, Vec<String>) =
                    msg.body().deserialize().map_err(|_| Error::Transfer)?;
                if iface == TRANSFER {
                    next = Some(properties);
                }
            } else if check.elapsed() >= Duration::from_secs(3) {
                // Also catch daemon loss and property invalidations. A vanished object
                // by itself never proves success.
                let read = self
                    .conn
                    .call_method(
                        Some(self.owner.as_str()),
                        path,
                        Some(PROPS),
                        "GetAll",
                        &(TRANSFER,),
                    )
                    .await
                    .and_then(|r| r.body().deserialize());
                match read {
                    Ok(p) => next = Some(p),
                    Err(_) => {
                        // The daemon can emit completion and remove the object while
                        // GetAll is in flight. Drain that signal before reporting loss.
                        while let Some(Some(Ok(msg))) = poll_once(signals.next()).await {
                            if msg.header().path().map(|p| p.as_str()) == Some(path.as_str())
                                && msg.header().sender().map(|s| s.as_str()) == Some(&self.owner)
                            {
                                let (iface, props, _): (String, Props, Vec<String>) =
                                    msg.body().deserialize().map_err(|_| Error::Transfer)?;
                                if iface == TRANSFER && string(&props, "Status") == Some("complete")
                                {
                                    return Ok(());
                                }
                            }
                        }
                        return Err(Error::Transfer);
                    }
                }
                check = Instant::now();
            } else {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}
impl Drop for Push {
    fn drop(&mut self) {
        let _ = zbus::block_on(self.conn.call_method(
            Some(self.owner.as_str()),
            ROOT,
            Some(CLIENT),
            "RemoveSession",
            &(&self.session,),
        ));
    }
}
#[cfg(test)]
#[path = "integration/obex.rs"]
mod integration;
