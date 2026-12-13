use super::*;
use zbus::Variant;
pub fn device() -> Device {
    Device {
        name: "Pixel".into(),
        address: "AA:BB:CC:DD:EE:FF".into(),
        paired: true,
        opp: true,
        icon: "phone".into(),
        source: "12:34:56:78:90:AB".into(),
    }
}
fn text(s: &str) -> OwnedVariant {
    OwnedVariant::try_from(Variant::from(s)).unwrap()
}
#[test]
fn available_phones_survive_incomplete_service_discovery() {
    let mut all = Objects::new();
    for (i, icon, paired, resolved, opp) in [
        (0, "phone", false, false, false),
        (1, "audio-headset", true, false, false),
        (2, "input-gaming", false, true, false),
        (3, "computer", true, true, true),
        (4, "phone", true, true, false),
    ] {
        let path = OwnedObjectPath::try_from(format!("/org/bluez/hci0/dev_{i}")).unwrap();
        let mut p = Props::from([
            ("Address".into(), text(&format!("device{i}"))),
            ("Icon".into(), text(icon)),
            ("Paired".into(), paired.into()),
            ("ServicesResolved".into(), resolved.into()),
        ]);
        if opp {
            p.insert(
                "UUIDs".into(),
                OwnedVariant::try_from(Variant::from(vec![OPP])).unwrap(),
            );
        }
        all.insert(path, HashMap::from([(DEVICE.into(), p)]));
    }
    let list = recipients(all, "/org/bluez/hci0", "local");
    assert_eq!(list.len(), 2);
    assert!(list[0].paired && list[0].opp);
    assert_eq!(list[1].address, "device0");
}
