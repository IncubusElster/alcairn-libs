// SPDX-License-Identifier: GPL-3.0-or-later
//! Synchronous entry points for application workers. Never call from a render loop.
mod obex;
pub mod pairing;
pub use obex::Push;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use zbus::{Connection, OwnedObjectPath, OwnedVariant};

const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const PROPS: &str = "org.freedesktop.DBus.Properties";
const OPP: &str = "00001105-0000-1000-8000-00805f9b34fb";
type Props = HashMap<String, OwnedVariant>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub address: String,
    pub paired: bool,
    pub opp: bool,
    pub icon: String,
    pub source: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Unavailable,
    NoAdapter,
    PoweredOff,
    Discovery,
    Connect,
    Transfer,
    Timeout,
    Cancelled,
    InvalidFile,
}
pub type Result<T> = std::result::Result<T, Error>;

async fn owner(conn: &Connection, name: &str) -> zbus::Result<String> {
    let bus = "org.freedesktop.DBus";
    let path = "/org/freedesktop/DBus";
    // An already running service need not have an activation file.
    let args = (name,);
    let lookup = || conn.call_method(Some(bus), path, Some(bus), "GetNameOwner", &args);
    let reply = match lookup().await {
        Ok(r) => r,
        Err(_) => {
            conn.call_method(
                Some(bus),
                path,
                Some(bus),
                "StartServiceByName",
                &(name, 0u32),
            )
            .await?;
            lookup().await?
        }
    };
    reply.body().deserialize()
}
fn string<'a>(p: &'a Props, k: &str) -> Option<&'a str> {
    <&str>::try_from(p.get(k)?).ok()
}
fn flag(p: &Props, k: &str) -> bool {
    p.get(k).is_some_and(|v| bool::try_from(v).unwrap_or(false))
}
async fn objects(conn: &Connection, peer: &str) -> zbus::Result<Objects> {
    conn.call_method(
        Some(peer),
        "/",
        Some("org.freedesktop.DBus.ObjectManager"),
        "GetManagedObjects",
        &(),
    )
    .await?
    .body()
    .deserialize()
}
fn recipients(all: Objects, adapter: &str, source: &str) -> Vec<Device> {
    let mut list = vec![];
    for (path, mut interfaces) in all {
        if !path
            .as_str()
            .strip_prefix(adapter)
            .is_some_and(|s| s.starts_with("/dev_"))
        {
            continue;
        }
        let Some(mut p) = interfaces.remove(DEVICE) else {
            continue;
        };
        let Some(address) = string(&p, "Address").map(str::to_owned) else {
            continue;
        };
        let services = p
            .remove("UUIDs")
            .and_then(|x| Vec::<String>::try_from(x).ok())
            .unwrap_or_default();
        let opp = services.iter().any(|x| x.eq_ignore_ascii_case(OPP));
        let icon = string(&p, "Icon").unwrap_or_default();
        // Bluetooth Class of Device major classes 4/5 are audio/video
        // and peripherals. An explicit OPP service takes precedence.
        let accessory = p
            .get("Class")
            .and_then(|v| u32::try_from(v).ok())
            .is_some_and(|class| matches!((class >> 8) & 0x1f, 4 | 5));
        if flag(&p, "Blocked")
            || (!opp
                && (accessory
                    || flag(&p, "ServicesResolved")
                    || icon.starts_with("audio-")
                    || icon.starts_with("input-")
                    || icon == "video-display"
                    || icon == "headset"))
        {
            continue;
        }
        let name = string(&p, "Alias")
            .or_else(|| string(&p, "Name"))
            .unwrap_or(&address)
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>();
        list.push(Device {
            name: if name.is_empty() {
                address.clone()
            } else {
                name
            },
            address,
            paired: flag(&p, "Paired"),
            opp,
            icon: icon.into(),
            source: source.into(),
        });
    }
    list.sort_by_cached_key(|d| (!d.paired, d.name.to_lowercase(), d.address.clone()));
    list
}
/// The discovery lease belongs to this private connection only.
pub fn discover(
    power: bool,
    cancel: &AtomicBool,
    mut update: impl FnMut(Vec<Device>),
) -> Result<()> {
    zbus::block_on(async {
        let conn = zbus::connection::Builder::system()
            .method_timeout(Duration::from_secs(8))
            .build()
            .await
            .map_err(|_| Error::Unavailable)?;
        let peer = owner(&conn, "org.bluez")
            .await
            .map_err(|_| Error::Unavailable)?;
        let initial = objects(&conn, &peer)
            .await
            .map_err(|_| Error::Unavailable)?;
        let (path, p) = initial
            .iter()
            .filter_map(|(k, v)| Some((k.as_str(), v.get(ADAPTER)?)))
            .min_by_key(|(k, p)| (!flag(p, "Powered"), *k))
            .ok_or(Error::NoAdapter)?;
        let source = string(p, "Address").ok_or(Error::NoAdapter)?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if !flag(p, "Powered") {
            if !power {
                return Err(Error::PoweredOff);
            }
            conn.call_method(
                Some(peer.as_str()),
                path,
                Some(PROPS),
                "Set",
                &(ADAPTER, "Powered", zbus::Variant::from(true)),
            )
            .await
            .map_err(|_| Error::Unavailable)?;
        }
        let query = || async {
            let all = objects(&conn, &peer).await.map_err(|_| Error::Discovery)?;
            Ok::<_, Error>(recipients(all, path, source))
        };
        update(query().await?);
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        conn.call_method(
            Some(peer.as_str()),
            path,
            Some(ADAPTER),
            "StartDiscovery",
            &(),
        )
        .await
        .map_err(|_| Error::Discovery)?;
        let result = async {
            for i in 1..=80 {
                if cancel.load(Ordering::Acquire) {
                    return Err(Error::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(100));
                if i % 10 == 0 {
                    update(query().await?);
                }
            }
            Ok(())
        }
        .await;
        let _ = conn
            .call_method(
                Some(peer.as_str()),
                path,
                Some(ADAPTER),
                "StopDiscovery",
                &(),
            )
            .await;
        result
    })
}
#[cfg(test)]
mod tests;
