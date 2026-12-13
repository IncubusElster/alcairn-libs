// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{atomic::AtomicUsize, Arc},
};
use zbus::{interface, Variant};
const SESSION: &str = "/org/bluez/obex/client/session0";
const FILE: &str = "/org/bluez/obex/client/session0/transfer0";
struct Bus(Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Manager(Arc<AtomicUsize>);
#[interface(name = "org.bluez.obex.Client1")]
impl Manager {
    fn create_session(&self, destination: String, options: Props) -> OwnedObjectPath {
        assert_eq!(destination, crate::tests::device().address);
        assert_eq!(string(&options, "Target"), Some("opp"));
        assert_eq!(
            string(&options, "Source"),
            Some(crate::tests::device().source.as_str())
        );
        SESSION.try_into().unwrap()
    }
    fn remove_session(&self, path: OwnedObjectPath) {
        assert_eq!(path.as_str(), SESSION);
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
struct ObjectPush;
#[interface(name = "org.bluez.obex.ObjectPush1")]
impl ObjectPush {
    async fn send_file(
        &self,
        file: String,
        #[zbus(connection)] c: &Connection,
    ) -> (OwnedObjectPath, Props) {
        if file != "/wait" {
            let status = if file == "/ok" { "complete" } else { "error" };
            let p = Props::from([
                (
                    "Status".into(),
                    OwnedVariant::try_from(Variant::from(status)).unwrap(),
                ),
                ("Transferred".into(), 7u64.into()),
            ]);
            c.emit_signal(
                None::<&str>,
                FILE,
                PROPS,
                "PropertiesChanged",
                &(TRANSFER, p, Vec::<String>::new()),
            )
            .await
            .unwrap();
        }
        (
            FILE.try_into().unwrap(),
            Props::from([("Transferred".into(), 1u64.into())]),
        )
    }
}
struct Transfer(Arc<AtomicUsize>);
#[interface(name = "org.bluez.obex.Transfer1")]
impl Transfer {
    fn cancel(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
#[test]
#[ignore = "requires a private dbus-daemon"]
fn object_push_tracks_early_completion_failure_cancel_and_cleanup() {
    let mut bus = Bus(Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap());
    let mut addr = String::new();
    BufReader::new(bus.0.stdout.take().unwrap())
        .read_line(&mut addr)
        .unwrap();
    let builder =
        || zbus::connection::Builder::address(addr.trim()).method_timeout(Duration::from_secs(3));
    let calls = Arc::new(AtomicUsize::new(0));
    let _peer = zbus::block_on(
        builder()
            .name("org.bluez.obex")
            .serve_at(ROOT, Manager(calls.clone()))
            .serve_at(SESSION, ObjectPush)
            .serve_at(FILE, Transfer(calls.clone()))
            .build(),
    )
    .unwrap();
    let push = zbus::block_on(async {
        Push::on_bus(builder().build().await.unwrap(), &crate::tests::device()).await
    })
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut progress = vec![];
    push.send(Path::new("/ok"), &cancel, |n| progress.push(n))
        .unwrap();
    assert_eq!(progress, [1, 7]);
    assert_eq!(
        push.send(Path::new("/error"), &cancel, |_| {}),
        Err(Error::Transfer)
    );
    assert_eq!(
        push.send(Path::new("/wait"), &cancel, |_| cancel
            .store(true, Ordering::Release)),
        Err(Error::Cancelled)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    drop(push);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}
