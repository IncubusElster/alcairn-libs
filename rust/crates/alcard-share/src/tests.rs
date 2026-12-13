use super::*;
use std::{fs, io::Read, os::unix::fs::symlink};
fn peer() -> Device {
    Device {
        name: "Pixel".into(),
        address: "AA:BB:CC:DD:EE:FF".into(),
        paired: true,
        opp: true,
        icon: "phone".into(),
        source: "12:34:56:78:90:AB".into(),
    }
}
#[test]
fn directories_are_private_temporary_archives_with_relative_names() {
    let work = tempfile::tempdir().unwrap();
    let dir = work.path().join("Фотографии");
    fs::create_dir_all(dir.join("empty")).unwrap();
    fs::write(dir.join("test.txt"), "contents").unwrap();
    let batch = prepare(vec![dir.clone()], work.path(), &AtomicBool::new(false)).unwrap();
    let file = batch.items[0].path.clone();
    assert_eq!(batch.names().next(), Some("Фотографии.zip"));
    let mut zip = zip::ZipArchive::new(fs::File::open(&file).unwrap()).unwrap();
    assert!(zip.by_name("Фотографии/empty/").unwrap().is_dir());
    let mut data = String::new();
    zip.by_name("Фотографии/test.txt")
        .unwrap()
        .read_to_string(&mut data)
        .unwrap();
    assert_eq!(data, "contents");
    drop(batch);
    assert!(!file.exists() && dir.join("test.txt").exists());
    symlink(dir.join("test.txt"), dir.join("link")).unwrap();
    assert!(matches!(
        prepare(vec![dir.clone()], work.path(), &AtomicBool::new(false)),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        prepare(vec![dir], work.path(), &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    assert_eq!(fs::read_dir(work.path()).unwrap().count(), 1);
}
struct Mock;
impl Session for Mock {
    fn open(_: &Device) -> Result<Self, Error> {
        Ok(Self)
    }
    fn send(
        &self,
        file: &Path,
        _: &AtomicBool,
        mut progress: impl FnMut(u64),
    ) -> Result<(), Error> {
        if file.ends_with("bad") {
            return Err(Error::Io);
        }
        progress(5);
        Ok(())
    }
}
#[test]
fn retry_and_skip_never_resend_a_completed_item() {
    let work = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let paths = ["first", "bad", "last"].map(|s| work.path().join(s));
    for p in &paths {
        fs::write(p, "hello").unwrap();
    }
    let batch = prepare(paths.to_vec(), work.path(), &cancel).unwrap();
    let mut names = vec![];
    let mut summary = None;
    run::<Mock>(batch, &peer(), &cancel, |event| match event {
        Event::File { name, .. } => names.push(name),
        Event::Failed(_, reply) => reply
            .send(if names.len() == 2 {
                Decision::Retry
            } else {
                Decision::Skip
            })
            .unwrap(),
        Event::Finished {
            sent,
            skipped,
            cancelled,
        } => summary = Some((sent, skipped, cancelled)),
        _ => {}
    });
    assert_eq!(names, ["first", "bad", "bad", "last"]);
    assert_eq!(summary, Some((2, 1, false)));
    assert!(paths.iter().all(|p| p.exists()));
}
#[test]
fn never_send_a_replaced_file_after_confirmation() {
    let work = tempfile::tempdir().unwrap();
    let path = work.path().join("name");
    fs::write(&path, "hello").unwrap();
    let cancel = AtomicBool::new(false);
    let batch = prepare(vec![path.clone()], work.path(), &cancel).unwrap();
    fs::write(&path, "changed").unwrap();
    let mut failed = false;
    run::<Mock>(batch, &peer(), &cancel, |event| match event {
        Event::File { .. } => {}
        Event::Failed(Error::Changed, _) => failed = true,
        Event::Finished {
            sent, cancelled, ..
        } => assert!(cancelled && sent == 0),
        _ => panic!(),
    });
    assert!(failed);
}
