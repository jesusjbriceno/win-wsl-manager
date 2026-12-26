//! Private, durable state: hashing, one lock per state directory and an append-only journal.

use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Stable error code plus the affected step. Messages never include file contents or paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError {
    pub code: &'static str,
    pub step: Option<String>,
    pub detail: String,
}

impl StoreError {
    pub(crate) fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self { code, step: None, detail: detail.into() }
    }

    pub(crate) fn at(mut self, step: &str) -> Self {
        self.step = Some(step.to_string());
        self
    }
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        // `kind` only: the full error text may carry a path.
        Self::new("io", error.kind().to_string())
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.step {
            Some(step) => write!(f, "{} ({step}): {}", self.code, self.detail),
            None => write!(f, "{}: {}", self.code, self.detail),
        }
    }
}

impl std::error::Error for StoreError {}

pub type Result<T> = std::result::Result<T, StoreError>;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Streaming SHA-256 sharing the compression of [`sha256_hex`], for files too large to hold
/// in memory (B5). Checked against the whole-slice hash by the tests below.
pub struct Sha256 {
    h: [u32; 8],
    len: u64,
    buf: [u8; 64],
    filled: usize,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            h: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            len: 0,
            buf: [0; 64],
            filled: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        self.absorb(&mut data);
    }

    /// Absorbs bytes without touching the counted length, so padding can reuse it.
    fn absorb(&mut self, data: &mut &[u8]) {
        if self.filled > 0 {
            let take = (64 - self.filled).min(data.len());
            self.buf[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            *data = &data[take..];
            if self.filled == 64 {
                let block = self.buf;
                compress(&mut self.h, &block);
                self.filled = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            compress(&mut self.h, &block);
            *data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[self.filled..self.filled + data.len()].copy_from_slice(data);
            self.filled += data.len();
        }
    }

    /// Pads, compresses the final block and returns the lowercase hex digest.
    pub fn finish_hex(mut self) -> String {
        let bits = self.len.wrapping_mul(8);
        let mut tail = vec![0x80u8];
        while (self.filled + tail.len()) % 64 != 56 {
            tail.push(0);
        }
        tail.extend_from_slice(&bits.to_be_bytes());
        self.absorb(&mut tail.as_slice());
        debug_assert_eq!(self.filled, 0);
        self.h.iter().map(|word| format!("{word:08x}")).collect()
    }
}

fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(s1).wrapping_add(w[i - 7]);
    }
    let mut v = *h;
    for i in 0..64 {
        let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
        let choice = (v[4] & v[5]) ^ (!v[4] & v[6]);
        let t1 = v[7].wrapping_add(s1).wrapping_add(choice).wrapping_add(K[i]).wrapping_add(w[i]);
        let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
        let majority = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
        v = [t1.wrapping_add(s0.wrapping_add(majority)), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
    }
    for (total, part) in h.iter_mut().zip(v) {
        *total = total.wrapping_add(part);
    }
}

/// SHA-256 (FIPS 180-4), used to detect changes and corruption, not to authenticate anything.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finish_hex()
}

pub(crate) fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

#[cfg(unix)]
pub(crate) fn mode_of(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
pub(crate) fn mode_of(_meta: &fs::Metadata) -> u32 {
    0
}

#[cfg(unix)]
pub(crate) fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
pub(crate) fn set_mode(_file: &File, _mode: u32) -> io::Result<()> {
    Ok(())
}

/// Makes a created, renamed or removed directory entry survive a crash.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) { sync_opened(&File::open(dir)?) } else { Ok(()) }
}

pub(crate) fn sync_opened(dir: &File) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_DIR_SYNC.get() {
        return Err(io::Error::other("injected directory sync failure"));
    }
    #[cfg(all(test, unix))]
    SYNCED_DIRS.with_borrow_mut(|dirs| dirs.push(std::os::unix::fs::MetadataExt::ino(&dir.metadata().unwrap())));
    dir.sync_all()
}

#[cfg(test)]
thread_local! {
    /// Inodes of the directories this thread has synced.
    #[cfg(unix)]
    pub(crate) static SYNCED_DIRS: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Makes every directory sync of this thread fail, like a disk error.
    pub(crate) static FAIL_DIR_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Creates a directory, private to this user on Unix.
pub(crate) fn private_dir(path: &Path, recursive: bool) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Creates a file only this user can read. Fails if anything already exists at `path`.
pub(crate) fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Directory holding the lock and one folder per execution. Must be private to the user.
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
}

/// Held while an operation runs. The kernel releases it if the process dies.
#[derive(Debug)]
pub struct StoreLock {
    file: File,
}

impl Drop for StoreLock {
    /// Closing is not enough: a child process being spawned by another thread briefly shares the
    /// descriptor, which would keep the lock held.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        if !dir.is_absolute() {
            return Err(StoreError::new("invalid-path", "state directory must be absolute"));
        }
        let missing = dir.ancestors().take_while(|path| !path.exists()).count();
        private_dir(dir, true)?;
        // All of them: an earlier attempt may have created directories without syncing them.
        for (index, parent) in dir.ancestors().skip(1).enumerate() {
            match sync_dir(parent) {
                // Such as a `/home` that users cannot list; nothing was created in it now.
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied && index >= missing => {}
                result => result?,
            }
        }
        let dir = fs::canonicalize(dir)?;
        if mode_of(&fs::metadata(&dir)?) & 0o077 != 0 {
            return Err(StoreError::new("state-not-private", "state directory is accessible to other users"));
        }
        private_dir(&dir.join("runs"), true)?;
        sync_dir(&dir)?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Fails at once when another operation holds the lock; never waits or kills its owner.
    pub fn lock(&self) -> Result<StoreLock> {
        let path = self.dir.join("files.lock");
        let file = match create_private(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                OpenOptions::new().write(true).open(&path)?
            }
            other => other?,
        };
        match file.try_lock() {
            Ok(()) => Ok(StoreLock { file }),
            Err(TryLockError::WouldBlock) => {
                Err(StoreError::new("locked", "another operation is running"))
            }
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Creates a new execution folder whose name sorts after all others, even if the clock went back.
    pub(crate) fn create_run(&self) -> Result<String> {
        let time_of = |id: &String| id.split('-').nth(1)?.parse::<u128>().ok();
        let last = self.run_ids()?.iter().filter_map(time_of).max().unwrap_or(0);
        let time = now_ms().max(last + 1);
        for attempt in 0..100 {
            let id = format!("run-{time:013}-{}-{attempt}", std::process::id());
            match private_dir(&self.run_dir(&id), false) {
                Ok(()) => {
                    sync_dir(&self.dir.join("runs"))?;
                    return Ok(id);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(StoreError::new("io", "could not create an execution folder"))
    }

    pub(crate) fn run_dir(&self, id: &str) -> PathBuf {
        self.dir.join("runs").join(id)
    }

    /// Execution identifiers, oldest first.
    pub(crate) fn run_ids(&self) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        for entry in fs::read_dir(self.dir.join("runs"))? {
            if let Ok(name) = entry?.file_name().into_string() {
                ids.push(name);
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub(crate) fn write_blob(&self, run: &str, name: &str, data: &[u8]) -> Result<()> {
        let dir = self.run_dir(run);
        let mut file = create_private(&dir.join(name))?;
        file.write_all(data)?;
        file.sync_all()?;
        Ok(sync_dir(&dir)?)
    }

    /// Reads a stored copy and rejects it when it no longer matches its recorded hash.
    pub(crate) fn read_blob(&self, run: &str, name: &str, hash: &str) -> Result<Vec<u8>> {
        let data = fs::read(self.run_dir(run).join(name))?;
        if sha256_hex(&data) != hash {
            return Err(StoreError::new("backup-corrupt", "stored copy does not match its hash"));
        }
        Ok(data)
    }
}

/// Append-only record file. Every line carries a checksum and is synced before returning.
#[derive(Debug)]
pub struct Journal {
    file: File,
    /// A failed append may leave half a line; writing after it would damage the journal.
    broken: bool,
}

impl Journal {
    pub fn create(path: &Path) -> Result<Self> {
        let file = create_private(path)?;
        if let Some(parent) = path.parent() {
            sync_dir(parent)?;
        }
        Ok(Self { file, broken: false })
    }

    /// Reads all records. An unfinished last line is what a crash leaves behind, so it is
    /// ignored; damage anywhere else is an error.
    pub fn read(path: &Path) -> Result<Vec<Vec<String>>> {
        Ok(Self::parse(path)?.0)
    }

    /// Reopens a journal for appending, first dropping an unfinished last line.
    pub fn reopen(path: &Path) -> Result<Self> {
        let (_, valid) = Self::parse(path)?;
        let file = OpenOptions::new().append(true).open(path)?;
        file.set_len(valid)?;
        file.sync_all()?;
        Ok(Self { file, broken: false })
    }

    pub fn append(&mut self, fields: &[&str]) -> Result<()> {
        let body = fields.iter().map(|field| escape(field)).collect::<Vec<_>>().join("\t");
        let line = format!("{body}\t{}\n", &sha256_hex(body.as_bytes())[..16]);
        if self.broken {
            return Err(StoreError::new("journal-unwritable", "an earlier journal write failed"));
        }
        self.broken = true;
        self.file.write_all(line.as_bytes())?;
        self.file.sync_all()?;
        self.broken = false;
        Ok(())
    }

    fn parse(path: &Path) -> Result<(Vec<Vec<String>>, u64)> {
        let corrupt = || StoreError::new("journal-corrupt", "journal record failed its checksum");
        let mut data = Vec::new();
        File::open(path)?.read_to_end(&mut data)?;
        let valid = data.iter().rposition(|b| *b == b'\n').map_or(0, |at| at + 1);
        let text = std::str::from_utf8(&data[..valid]).map_err(|_| corrupt())?;
        let mut records = Vec::new();
        for line in text.split_terminator('\n') {
            let (body, sum) = line.rsplit_once('\t').ok_or_else(corrupt)?;
            if sha256_hex(body.as_bytes())[..16] != *sum {
                return Err(corrupt());
            }
            records.push(body.split('\t').map(unescape).collect());
        }
        Ok((records, valid as u64))
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            (_, Some('t')) => out.push('\t'),
            (_, Some('n')) => out.push('\n'),
            (_, Some(other)) => out.push(other),
            (other, None) => out.push(other),
        }
    }
    out
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_appended_after_a_failed_write() {
        let mut journal = Journal { file: File::open("/dev/null").unwrap(), broken: false };
        assert_eq!(journal.append(&["a"]).unwrap_err().code, "io");
        journal.file = OpenOptions::new().write(true).open("/dev/null").unwrap();
        assert_eq!(journal.append(&["b"]).unwrap_err().code, "journal-unwritable");
    }
}

/// The streaming hasher must agree with the whole-slice hash it shares its code with.
#[cfg(test)]
mod streaming {
    use super::*;

    #[test]
    fn streaming_sha256_matches_the_one_shot_hash() {
        assert_eq!(Sha256::new().finish_hex(), sha256_hex(b""));
        assert_eq!(
            Sha256::new().finish_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let mut hasher = Sha256::new();
        hasher.update(b"abc");
        assert_eq!(hasher.finish_hex(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // Every length around the block boundaries, fed in odd-sized pieces.
        let data: Vec<u8> = (0..300u32).map(|step| (step * 37 % 251) as u8).collect();
        for len in 0..=300 {
            for chunk in [1usize, 7, 31, 64, 65, 128, 300] {
                let mut hasher = Sha256::new();
                for piece in data[..len].chunks(chunk) {
                    hasher.update(piece);
                }
                assert_eq!(hasher.finish_hex(), sha256_hex(&data[..len]), "len {len} chunk {chunk}");
            }
        }
    }
}
