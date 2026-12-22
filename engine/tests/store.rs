use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use win_wsl_manager_engine::store::{sha256_hex, Journal, Store};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("wwm-store-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn sha256_matches_published_vectors() {
    let million = vec![b'a'; 1_000_000];
    let cases: [(&[u8], &str); 4] = [
        (b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        (b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (&million, "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"),
    ];
    for (input, expected) in cases {
        assert_eq!(sha256_hex(input), expected);
    }
}

#[test]
fn lock_excludes_a_second_holder_and_is_released_on_drop() {
    let temp = Temp::new();
    let store = Store::open(&temp.0.join("state")).unwrap();
    let other = Store::open(&temp.0.join("state")).unwrap();
    let held = store.lock().unwrap();
    assert_eq!(other.lock().unwrap_err().code, "locked");
    drop(held);
    other.lock().unwrap();
}

#[cfg(unix)]
#[test]
fn state_directory_must_be_private() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new();
    let dir = temp.0.join("state");
    Store::open(&dir).unwrap();
    assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();
    assert_eq!(Store::open(&dir).unwrap_err().code, "state-not-private");
    assert_eq!(Store::open("relative".as_ref()).unwrap_err().code, "invalid-path");
}

#[test]
fn journal_round_trips_and_drops_only_an_unfinished_tail() {
    let temp = Temp::new();
    let path = temp.0.join("journal");
    let odd = ["plan", "tab\there", "line\nbreak", "back\\slash\\t", "", "eñe"];
    let mut journal = Journal::create(&path).unwrap();
    journal.append(&["begin"]).unwrap();
    journal.append(&odd).unwrap();
    drop(journal);
    assert_eq!(Journal::read(&path).unwrap(), vec![vec!["begin".to_string()], odd.map(String::from).to_vec()]);

    let complete = fs::read(&path).unwrap();
    OpenOptions::new().append(true).open(&path).unwrap().write_all(b"applied\t0").unwrap();
    assert_eq!(Journal::read(&path).unwrap().len(), 2);
    let mut journal = Journal::reopen(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), complete);
    journal.append(&["end"]).unwrap();
    assert_eq!(Journal::read(&path).unwrap()[2], ["end"]);
}

#[test]
fn journal_damage_before_the_tail_is_an_error() {
    let temp = Temp::new();
    let path = temp.0.join("journal");
    let mut journal = Journal::create(&path).unwrap();
    journal.append(&["begin", "1"]).unwrap();
    journal.append(&["end", "done"]).unwrap();
    let damaged = fs::read_to_string(&path).unwrap().replacen("begin", "bogus", 1);
    fs::write(&path, &damaged).unwrap();
    assert_eq!(Journal::read(&path).unwrap_err().code, "journal-corrupt");
    assert_eq!(Journal::reopen(&path).unwrap_err().code, "journal-corrupt");
    assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
}

/// A process being spawned shares our descriptors for a moment; that must not keep the lock.
#[test]
fn lock_is_released_while_other_threads_spawn_processes() {
    let temp = Temp::new();
    let store = Store::open(&temp.0.join("state")).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let failures = std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::process::Command::new(std::env::current_exe().unwrap()).arg("--list").output();
                }
            });
        }
        let failures = (0..20_000).filter(|_| store.lock().is_err()).count();
        stop.store(true, Ordering::Relaxed);
        failures
    });
    assert_eq!(failures, 0);
}
