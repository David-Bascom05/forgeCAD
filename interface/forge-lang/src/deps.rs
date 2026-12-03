//! The files a run read, each with a hash of what it held (or that it was not there): what a
//! result kept on disk is checked against before it is used. Recorded per thread; work done on
//! other threads hands its record back with `merge`.
//!
//! Only a file a loader let through (its fence, kind and size checks) is read here, and no more
//! than a loader would read; of any other path only whether something is there is kept.

use forge_math::hash::{Hash128, hash128};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a path held when it was read or looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Nothing there.
    Absent,
    /// Something there, not read: a refused path, or not a plain file.
    There,
    /// A plain file: the hash of its bytes.
    Bytes(u128),
    /// A plain file larger than any loader reads: its size and time.
    Big(u64, u64),
    /// A source explicitly opened by path, following links. The byte length bounds revalidation.
    Source {
        len: u64,
        hash: u128,
    },
    /// An explicitly named source did not resolve to a readable regular file.
    UnreadableSource,
    /// An admitted media path could not be opened, or its bounded stream failed.
    MediaOpenFailure,
    MediaReadFailure,
}

/// The most of a file that is read to hash it: what the loaders read at most.
pub const LIMIT: u64 = crate::asm::LIMIT;

/// What a loader checks before admitting a named path. A plain canonical lookup
/// is also used for the primary paths explicitly chosen by a document.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Lookup {
    Canonical,
    Assembly(Option<PathBuf>),
    Media {
        directory: PathBuf,
        fence: Option<PathBuf>,
        file: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Resolution {
    Missing,
    Found(PathBuf),
    Outside,
    WrongKind,
}

impl Resolution {
    fn path(p: Option<PathBuf>) -> Self {
        p.map_or(Self::Missing, Self::Found)
    }

    fn media(result: Result<&Path, &crate::feat_error::FileProblem>) -> Self {
        use crate::feat_error::FileProblem;
        match result {
            Ok(p) => Self::Found(p.to_owned()),
            Err(FileProblem::Outside) => Self::Outside,
            Err(FileProblem::WrongKind) => Self::WrongKind,
            Err(_) => Self::Missing,
        }
    }
}

impl Lookup {
    fn resolve(&self, path: &Path) -> Resolution {
        match self {
            Self::Canonical => Resolution::path(forge_dirs::fs::canonicalize(path).ok()),
            Self::Assembly(fence) => Resolution::path(crate::asm::locate_file(path, fence.as_deref())),
            Self::Media {
                directory,
                fence,
                file,
            } => Resolution::media(crate::media::locate(directory, fence.as_deref(), file).as_deref()),
        }
    }
}

/// The files read or looked at, and the names that resolved to them. Resolution
/// is separate from contents: two equal documents can name different children.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deps(
    pub BTreeMap<PathBuf, Seen>,
    BTreeMap<(PathBuf, Lookup), Resolution>,
    MediaReads,
);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct MediaReads {
    // A wrapper can read one solid twice in a build, including through another loader.
    bytes: BTreeMap<PathBuf, u128>,
    mixed: bool,
}

thread_local! {
    static WATCHING: RefCell<Vec<Deps>> = const { RefCell::new(Vec::new()) };
}

/// Records what is read on this thread until `done`.
pub struct Watch(usize);

pub fn watch() -> Watch {
    WATCHING.with(|w| {
        let mut w = w.borrow_mut();
        w.push(Deps::default());
        Watch(w.len())
    })
}

impl Watch {
    /// What was read; an enclosing watch gets it too.
    pub fn done(self) -> Deps {
        let d = WATCHING.with(|w| {
            let mut w = w.borrow_mut();
            w.truncate(self.0);
            w.pop().unwrap_or_default()
        });
        merge(&d);
        std::mem::forget(self);
        d
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        WATCHING.with(|w| w.borrow_mut().truncate(self.0 - 1));
    }
}

/// The vendor and material library files a run used (each with the hash of its bytes, `None`:
/// it did not read), recorded whether or not anything watches: a run declares them in
/// `Run::libraries`. Taken from what the libraries' loaders read already (their `sources`), so
/// no file is read for it; a run that uses no library pays a thread-local push and pop.
pub type Libraries = BTreeMap<PathBuf, Option<u128>>;

thread_local! {
    // the open record's token on this thread (0: none open); an enclosing one's waits in its
    // LibWatch. A Cell<u64> has no destructor, so this thread-local registers none (registering
    // one allocates); the records themselves are in RECORDS, and only once a file is recorded:
    // a run that uses no library leaves the heap as it was
    static OPEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Each open record that has recorded something: its token and what it recorded.
static RECORDS: std::sync::Mutex<Vec<(u64, Libraries)>> = std::sync::Mutex::new(Vec::new());
static TOKENS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn records() -> std::sync::MutexGuard<'static, Vec<(u64, Libraries)>> {
    RECORDS.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the record `token` holds, taken out (none: an empty map, no allocation).
fn take_record(token: u64) -> Libraries {
    let mut r = records();
    match r.iter().position(|x| x.0 == token) {
        Some(k) => r.swap_remove(k).1,
        None => Libraries::new(),
    }
}

/// Records the libraries used on this thread until `done`; an enclosing record waits in it.
pub struct LibWatch {
    mine: u64,
    outer: u64,
}

pub fn libraries() -> LibWatch {
    let mine = TOKENS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    LibWatch {
        mine,
        outer: OPEN.with(|o| o.replace(mine)),
    }
}

impl LibWatch {
    /// What was used; an enclosing record gets it too.
    pub fn done(self) -> Libraries {
        OPEN.with(|o| o.set(self.outer));
        let mine = take_record(self.mine);
        libraries_used(&mine);
        std::mem::forget(self);
        mine
    }
}

impl Drop for LibWatch {
    fn drop(&mut self) {
        OPEN.with(|o| o.set(self.outer));
        drop(take_record(self.mine));
    }
}

/// Whether a library record is open on this thread.
pub fn recording_libraries() -> bool {
    OPEN.with(|o| o.get() != 0)
}

/// Library files a loader read (`forge_material::Libraries::sources`,
/// `forge_vendor::Profiles::sources`), into this thread's record.
pub fn libraries_used<'a>(files: impl IntoIterator<Item = (&'a PathBuf, &'a Option<u128>)>) {
    let mut files = files.into_iter().peekable();
    if files.peek().is_none() {
        return;
    }
    let token = OPEN.with(|o| o.get());
    if token == 0 {
        return;
    }
    let mut r = records();
    let k = match r.iter().position(|x| x.0 == token) {
        Some(k) => k,
        None => {
            r.push((token, Libraries::new()));
            r.len() - 1
        }
    };
    for (p, h) in files {
        r[k].1.insert(p.clone(), *h);
    }
}

/// What this thread's watch has recorded so far (None: nothing is recording).
pub fn so_far() -> Option<Deps> {
    WATCHING.with(|w| w.borrow().last().cloned())
}

/// Whether anything is recording on this thread (so a caller can skip the hashing).
pub fn watching() -> bool {
    WATCHING.with(|w| !w.borrow().is_empty())
}

/// Adds another thread's record to this thread's watch.
pub fn merge(d: &Deps) {
    WATCHING.with(|w| {
        if let Some(top) = w.borrow_mut().last_mut() {
            top.merge_files(d, false);
            top.merge_inputs(d);
        }
    });
}

/// Replay an earlier lookup into the active watch, preserving any newer reads.
/// A repeated occurrence usually already has both entries, so it allocates no
/// dependency keys and never rereads the file.
pub(crate) fn replay(d: &Deps) {
    WATCHING.with(|w| {
        if let Some(top) = w.borrow_mut().last_mut() {
            top.merge_files(d, true);
            top.merge_inputs(d);
        }
    });
}

fn note(path: &Path, h: Seen) {
    WATCHING.with(|w| {
        if let Some(top) = w.borrow_mut().last_mut() {
            top.0.insert(path.to_path_buf(), h);
        }
    });
}

/// A file's bytes as a loader read them (`bytes`), or that it could not (None).
pub fn read(path: &Path, bytes: Option<&[u8]>) {
    if watching() {
        note(
            path,
            bytes.map_or_else(|| presence(path), |b| Seen::Bytes(hash128(b))),
        );
    }
}

/// The bytes used to decode a solid or font. Keep each distinct asset's
/// expectation even if another kind of read shares its path.
pub(crate) fn media(path: &Path, data: &[u8]) {
    WATCHING.with(|w| {
        if let Some(top) = w.borrow_mut().last_mut() {
            let hash = hash128(data);
            // Other loaders' stamps must survive in either observation order.
            top.0.entry(path.to_owned()).or_insert(Seen::Bytes(hash));
            top.remember_media(path, hash);
        }
    });
}

/// A file a loader let through: its bytes now (hashed each time it is looked at, at most `LIMIT`
/// of them, and only of a plain file).
pub fn file(path: &Path) {
    if watching() {
        note(path, contents(path, LIMIT));
    }
}

/// The bounded reader refused this length. Keep metadata only, so a smaller
/// replacement is retried without opening an oversized file to validate it.
pub(crate) fn oversized(path: &Path, len: u64) {
    if watching() {
        let stamp = forge_dirs::fs::symlink_metadata(path)
            .ok()
            .map_or(0, |m| modified_nanos(&m));
        note(path, Seen::Big(len, stamp));
    }
}

/// A path a loader looked for and refused or did not find: only whether something is there.
pub fn looked(path: &Path) {
    if watching() {
        note(path, presence(path));
    }
}

fn binding(name: &Path, lookup: Lookup, target: Resolution) {
    WATCHING.with(|w| {
        if let Some(top) = w.borrow_mut().last_mut() {
            top.record_binding((name.to_owned(), lookup), target);
        }
    });
}

pub(crate) fn media_lookup(
    directory: &Path,
    fence: Option<&Path>,
    file: &str,
    target: Result<&Path, &crate::feat_error::FileProblem>,
) {
    if !watching() {
        return;
    }
    let name = directory.join(file);
    binding(
        &name,
        Lookup::Media {
            directory: directory.into(),
            fence: fence.map(Path::to_owned),
            file: file.into(),
        },
        Resolution::media(target),
    );
    if target.is_err() {
        looked(&name);
    }
}

/// Canonicalize an explicitly chosen document path and retain its binding
/// (including failure) without opening or hashing its contents.
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    let result = forge_dirs::fs::canonicalize(path);
    if watching() {
        binding(
            path,
            Lookup::Canonical,
            Resolution::path(result.as_ref().ok().cloned()),
        );
    }
    result
}

/// Record a normal assembly lookup. Refused paths retain only their presence
/// and their refusal by this locator; no outside file contents are read.
pub(crate) fn assembly_lookup(name: &Path, fence: Option<&Path>, target: Option<&Path>) {
    if !watching() {
        return;
    }
    binding(
        name,
        Lookup::Assembly(fence.map(Path::to_owned)),
        Resolution::path(target.map(Path::to_owned)),
    );
    if let Some(path) = target {
        file(path);
    } else {
        looked(name);
    }
}

fn presence(path: &Path) -> Seen {
    if forge_dirs::fs::symlink_metadata(path).is_ok() {
        Seen::There
    } else {
        Seen::Absent
    }
}

/// The material libraries a document in `doc_dir` sees: its project's and the user's.
pub fn materials(doc_dir: Option<&Path>) {
    materials_fenced(doc_dir, None);
}

/// `materials` in a session kept to `fence`: its project's only (the user's is outside it, and
/// never read; `forge_material::library_files`).
pub fn materials_fenced(doc_dir: Option<&Path>, fence: Option<&Path>) {
    if !watching() {
        return;
    }
    if let Some(d) = doc_dir {
        tomls(&forge_material::project_dir(d));
    }
    if fence.is_none()
        && let Some(u) = forge_material::user_dir()
    {
        tomls(&u);
    }
}

/// A folder's `.toml` files (a material library): which there are, and each one's bytes.
pub fn tomls(dir: &Path) {
    if !watching() {
        return;
    }
    note(&listing_key(dir), Seen::Bytes(listing(dir)));
    for f in tomls_in(dir) {
        file(&f);
    }
}

fn listing_key(dir: &Path) -> PathBuf {
    dir.join("*.toml")
}

fn tomls_in(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = forge_dirs::fs::read_dir(dir)
        .map(|r| {
            r.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "toml"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn listing(dir: &Path) -> u128 {
    let mut h = Hash128::new();
    for f in tomls_in(dir) {
        h.str(&f.to_string_lossy());
    }
    h.finish()
}

/// Why `read_plain` read nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not there, or not a regular file by this name: a link, a folder, a device, or a file
    /// swapped in between the look and the open.
    NotPlain,
    /// Longer than allowed: at least this many bytes.
    TooBig(u64),
    /// The read failed.
    Io(String),
}

/// O_NOFOLLOW and O_NONBLOCK (the values differ by platform): a name that is a link is not
/// opened, and a pipe swapped in after the look does not hold the open.
#[cfg(unix)]
const NOFOLLOW: i32 = if cfg!(any(target_os = "macos", target_os = "ios", target_os = "freebsd")) {
    0x100 | 0x4
} else if cfg!(any(target_arch = "aarch64", target_arch = "arm")) {
    0o100000 | 0o4000
} else {
    0o400000 | 0o4000
};

/// A regular file's bytes, at most `max` of them, the one way every loader reads a file: looked
/// at without following a link, opened without following one, the file opened the one looked
/// at (device and inode), and read no further than `max` (a file grown since is refused).
pub fn read_plain(p: &Path, max: u64) -> Result<Vec<u8>, Refused> {
    use std::io::Read;
    let f = open_plain(p, max)?;
    let mut data = Vec::new();
    f.take(max.saturating_add(1))
        .read_to_end(&mut data)
        .map_err(|e| Refused::Io(e.to_string()))?;
    if data.len() as u64 > max {
        return Err(Refused::TooBig(data.len() as u64));
    }
    Ok(data)
}

fn open_plain(p: &Path, max: u64) -> Result<forge_dirs::fs::File, Refused> {
    let checked = forge_dirs::fs::symlink_metadata(p).map_err(|_| Refused::NotPlain)?;
    if !checked.is_file() {
        return Err(Refused::NotPlain);
    }
    if checked.len() > max {
        return Err(Refused::TooBig(checked.len()));
    }
    let mut o = forge_dirs::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, NOFOLLOW);
    let f = o.open(p).map_err(|_| Refused::NotPlain)?;
    let held = f.metadata().map_err(|_| Refused::NotPlain)?;
    if !held.is_file() {
        return Err(Refused::NotPlain);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (held.dev(), held.ino()) != (checked.dev(), checked.ino()) {
            return Err(Refused::NotPlain);
        }
    }
    Ok(f)
}

const SOURCE_BLOCK: usize = 64 * 1024;

/// A primary source chosen by the document. Follow its alias on each check and
/// hash fixed-size blocks, including for inputs above the dependency loader cap.
pub fn read_source(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let read = (|| {
        let (real, _, mut file) = open_source(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok((real, bytes))
    })();
    if watching() {
        let stamp = read.as_ref().map_or(Seen::UnreadableSource, |(real, bytes)| {
            let mut h = source_key(real);
            for chunk in bytes.chunks(SOURCE_BLOCK) {
                h.bytes(chunk);
            }
            Seen::Source {
                len: bytes.len() as u64,
                hash: h.finish(),
            }
        });
        note(path, stamp);
    }
    read.map(|(_, bytes)| bytes)
}

fn open_source(path: &Path) -> std::io::Result<(PathBuf, u64, impl std::io::Read)> {
    let real = forge_dirs::fs::canonicalize(path)?;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let file = open_plain(&real, u64::MAX)
            .map_err(|_| std::io::Error::other("source is not a readable regular file"))?;
        Ok((real, file.metadata()?.len(), file))
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        // Virtual file handles normally own a mutable buffer. For a read-only
        // fingerprint use the exact immutable buffer and keep its Arc alive.
        struct Bytes(std::sync::Arc<Vec<u8>>);
        impl AsRef<[u8]> for Bytes {
            fn as_ref(&self) -> &[u8] {
                self.0.as_slice()
            }
        }
        let bytes = forge_dirs::fs::read_shared(&real)?;
        Ok((real, bytes.len() as u64, std::io::Cursor::new(Bytes(bytes))))
    }
}

// Equal bytes in a newly selected directory can resolve relative CAD inputs differently.
fn source_key(real: &Path) -> Hash128 {
    let mut h = Hash128::new();
    h.bytes(real.as_os_str().as_encoded_bytes());
    h
}

fn source_now(path: &Path, expected_len: Option<u64>) -> Option<Seen> {
    use std::io::Read;
    let (real, len, mut f) = open_source(path).ok()?;
    if expected_len.is_some_and(|expected| len != expected) {
        return None;
    }
    let mut h = source_key(&real);
    let mut remaining = len;
    let mut buf = vec![0; len.min(SOURCE_BLOCK as u64) as usize];
    while remaining > 0 {
        let n = remaining.min(SOURCE_BLOCK as u64) as usize;
        f.read_exact(&mut buf[..n]).ok()?;
        h.bytes(&buf[..n]);
        remaining -= n as u64;
    }
    if f.read(&mut [0]).ok()? != 0 {
        return None;
    }
    Some(Seen::Source {
        len,
        hash: h.finish(),
    })
}

/// What a plain file holds now: its hash, read no further than `limit`. Read every time: a file is
/// known by its bytes, never by its size and time (a file replaced with its time put back).
fn contents(path: &Path, limit: u64) -> Seen {
    if path.file_name().is_some_and(|n| n == "*.toml") {
        return path.parent().map_or(Seen::Absent, |d| Seen::Bytes(listing(d)));
    }
    let Ok(meta) = forge_dirs::fs::symlink_metadata(path) else {
        return presence(path);
    };
    if !meta.is_file() {
        return Seen::There;
    }
    match read_plain(path, limit) {
        Ok(data) => Seen::Bytes(hash128(&data)),
        Err(Refused::TooBig(n)) => Seen::Big(n, modified_nanos(&meta)),
        Err(_) => Seen::There,
    }
}

pub(crate) fn media_read_failure(path: &Path, why: &Refused) {
    if !watching() {
        return;
    }
    match why {
        Refused::TooBig(n) => oversized(path, *n),
        Refused::NotPlain => note(path, Seen::MediaOpenFailure),
        Refused::Io(_) => note(path, Seen::MediaReadFailure),
    }
}

fn modified_nanos(meta: &forge_dirs::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(forge_math::clock::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

/// What a path holds now, looked at as it was when recorded.
fn now(path: &Path, was: Seen, limit: u64) -> Seen {
    match was {
        Seen::Source { len, .. } => source_now(path, Some(len)).unwrap_or(Seen::UnreadableSource),
        Seen::UnreadableSource => source_now(path, None).unwrap_or(Seen::UnreadableSource),
        Seen::Absent | Seen::There => presence(path),
        Seen::Bytes(_) => contents(path, limit),
        Seen::MediaOpenFailure => {
            if matches!(open_plain(path, limit), Err(Refused::NotPlain)) {
                was
            } else {
                Seen::There
            }
        }
        Seen::MediaReadFailure => {
            use std::io::Read;
            let failed = open_plain(path, limit)
                .is_ok_and(|f| std::io::copy(&mut f.take(limit + 1), &mut std::io::sink()).is_err());
            if failed { was } else { Seen::There }
        }
        Seen::Big(..) => match forge_dirs::fs::symlink_metadata(path) {
            Ok(m) if m.is_file() && m.len() > limit => Seen::Big(m.len(), modified_nanos(&m)),
            _ => presence(path),
        },
    }
}

impl Deps {
    fn remember_media(&mut self, path: &Path, hash: u128) {
        if let Some(&old) = self.2.bytes.get(path) {
            self.2.mixed |= old != hash;
        } else {
            self.2.bytes.insert(path.to_owned(), hash);
        }
    }

    fn record_binding(&mut self, key: (PathBuf, Lookup), target: Resolution) {
        if let Some(old) = self.1.get(&key) {
            self.2.mixed |= *old != target;
        } else {
            self.1.insert(key, target);
        }
    }

    fn is_media_stamp(&self, path: &Path, stamp: Seen) -> bool {
        matches!(stamp, Seen::Bytes(hash) if self.2.bytes.get(path) == Some(&hash))
    }

    fn merge_files(&mut self, other: &Self, replay: bool) {
        for (path, &seen) in &other.0 {
            // Media always has its own exact witness. Keep the other reader's
            // proof in the ordinary row when the two kinds share a name.
            let accept = match self.0.get(path) {
                None => true,
                Some(_) if other.is_media_stamp(path, seen) => false,
                Some(&held) => !replay || self.is_media_stamp(path, held),
            };
            if accept {
                self.0.insert(path.clone(), seen);
            }
        }
    }

    fn merge_inputs(&mut self, other: &Self) {
        self.2.mixed |= other.2.mixed;
        for (path, &hash) in &other.2.bytes {
            self.remember_media(path, hash);
        }
        for (key, target) in &other.1 {
            if let Some(held) = self.1.get(key) {
                self.2.mixed |= held != target;
            } else {
                self.1.insert(key.clone(), target.clone());
            }
        }
    }

    // Normally .0 already contains the exact media bytes. An explicit source
    // or presence lookup can replace that row with a different kind of stamp.
    fn displaced_media(&self) -> impl Iterator<Item = (&PathBuf, Seen)> {
        self.2.bytes.iter().filter_map(|(path, &hash)| {
            let expected = Seen::Bytes(hash);
            (self.0.get(path) != Some(&expected)).then_some((path, expected))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty() && self.1.is_empty()
    }

    /// Authored names and observed content paths. The same path may appear twice.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.0
            .keys()
            .map(PathBuf::as_path)
            .chain(self.1.keys().map(|(name, _)| name.as_path()))
    }

    /// Whether every file still holds what it held (and every missing one is still missing).
    pub fn current(&self) -> bool {
        self.current_with_limits(|_| LIMIT)
    }

    /// Check each dependency with the same byte limit its loader used.
    pub(crate) fn current_with_limits(&self, limit: impl Fn(&Path) -> u64) -> bool {
        // Recheck the original fence before reading any previously admitted
        // target, including when an intermediate directory is now a symlink.
        !self.2.mixed
            && self
                .1
                .iter()
                .all(|((name, lookup), was)| lookup.resolve(name) == *was)
            && self.0.iter().all(|(p, h)| now(p, *h, limit(p)) == *h)
            && self.displaced_media().all(|(p, h)| {
                !matches!(
                    self.0.get(p),
                    Some(Seen::Bytes(_) | Seen::Big(..) | Seen::MediaOpenFailure | Seen::MediaReadFailure)
                ) && now(p, h, limit(p)) == h
            })
    }

    /// Check independent observations without letting a later read erase an
    /// earlier expectation. Inconsistent histories are rejected before looking
    /// at disk, so a concurrent write cannot make both expectations appear true.
    pub fn current_many<'a>(observations: impl IntoIterator<Item = &'a Self>) -> bool {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum Read {
            Presence,
            Contents,
            Source,
        }

        let mut bindings = BTreeMap::new();
        let mut files = BTreeMap::new();
        for observation in observations {
            if observation.2.mixed {
                return false;
            }
            for (binding, target) in &observation.1 {
                if bindings.insert(binding, target).is_some_and(|old| old != target) {
                    return false;
                }
            }
            for (path, seen) in observation
                .0
                .iter()
                .map(|(p, h)| (p, *h))
                .chain(observation.displaced_media())
            {
                let read = match seen {
                    Seen::There | Seen::Absent => Read::Presence,
                    Seen::Bytes(_) | Seen::Big(..) | Seen::MediaOpenFailure | Seen::MediaReadFailure => {
                        Read::Contents
                    }
                    Seen::Source { .. } | Seen::UnreadableSource => Read::Source,
                };
                if files.insert((path, read), seen).is_some_and(|old| old != seen) {
                    return false;
                }
            }
        }
        bindings
            .into_iter()
            .all(|((path, lookup), target)| lookup.resolve(path) == *target)
            && files
                .into_iter()
                .all(|((path, _), seen)| now(path, seen, LIMIT) == seen)
    }

    /// One hash of all of it.
    pub fn digest(&self) -> u128 {
        let mut h = Hash128::new();
        for (p, x) in &self.0 {
            h.str(&p.to_string_lossy());
            match x {
                Seen::Source { len, hash } => {
                    h.word(4);
                    h.word(*len);
                    h.u128(*hash);
                }
                Seen::UnreadableSource => h.word(5),
                Seen::MediaOpenFailure => h.word(6),
                Seen::MediaReadFailure => h.word(7),
                Seen::Absent => h.word(0),
                Seen::There => h.word(1),
                Seen::Bytes(b) => {
                    h.word(2);
                    h.u128(*b);
                }
                Seen::Big(l, t) => {
                    h.word(3);
                    h.word(*l);
                    h.word(*t);
                }
            }
        }
        if !self.1.is_empty() {
            let mut bindings = crate::store::Out::default();
            self.write_bindings(&mut bindings);
            h.bytes(&bindings.0);
        }
        if self.2.mixed {
            h.str("contradictory inputs");
        }
        for (p, expected) in self.displaced_media() {
            let Seen::Bytes(hash) = expected else {
                unreachable!()
            };
            h.str("decoded media");
            h.str(&p.to_string_lossy());
            h.u128(hash);
        }
        h.finish()
    }

    pub fn write(&self, o: &mut crate::store::Out) {
        // Older cache entries do not prove the names still resolve to the same
        // admitted inputs. They must be regenerated on the first lookup.
        o.u64(Self::FORMAT);
        o.u64(self.0.len() as u64);
        for (p, h) in &self.0 {
            o.str(&p.to_string_lossy());
            let (tag, a, b) = match h {
                Seen::Source { hash, .. } => (4, *hash as u64, (*hash >> 64) as u64),
                Seen::UnreadableSource => (5, 0, 0),
                Seen::MediaOpenFailure => (6, 0, 0),
                Seen::MediaReadFailure => (7, 0, 0),
                Seen::Absent => (0, 0, 0),
                Seen::There => (1, 0, 0),
                Seen::Bytes(x) => (2, *x as u64, (*x >> 64) as u64),
                Seen::Big(l, t) => (3, *l, *t),
            };
            o.u64(tag);
            o.u64(a);
            o.u64(b);
            if let Seen::Source { len, .. } = h {
                o.u64(*len);
            }
        }
        self.write_bindings(o);
        o.bool(self.2.mixed);
        o.u64(self.2.bytes.len() as u64);
        for (p, h) in &self.2.bytes {
            o.str(&p.to_string_lossy());
            o.u64(*h as u64);
            o.u64((*h >> 64) as u64);
        }
    }

    const FORMAT: u64 = u64::from_le_bytes(*b"FGDEPS03");

    fn write_bindings(&self, o: &mut crate::store::Out) {
        o.u64(self.1.len() as u64);
        for ((name, lookup), target) in &self.1 {
            o.str(&name.to_string_lossy());
            match lookup {
                Lookup::Canonical => o.bool(false),
                Lookup::Assembly(fence) => {
                    o.bool(true);
                    Self::write_path(o, fence.as_deref());
                }
                Lookup::Media {
                    directory,
                    fence,
                    file,
                } => {
                    o.0.push(2);
                    o.str(&directory.to_string_lossy());
                    Self::write_path(o, fence.as_deref());
                    o.str(file);
                }
            }
            match target {
                Resolution::Missing => o.bool(false),
                Resolution::Found(p) => Self::write_path(o, Some(p)),
                Resolution::Outside => o.0.push(2),
                Resolution::WrongKind => o.0.push(3),
            }
        }
    }

    fn write_path(o: &mut crate::store::Out, path: Option<&Path>) {
        o.bool(path.is_some());
        if let Some(path) = path {
            o.str(&path.to_string_lossy());
        }
    }

    fn read_path(i: &mut crate::store::In) -> Option<Option<PathBuf>> {
        Some(if i.bool()? {
            Some(PathBuf::from(i.str()?))
        } else {
            None
        })
    }

    pub fn read(i: &mut crate::store::In) -> Option<Deps> {
        if i.u64()? != Self::FORMAT {
            return None;
        }
        let n = i.count(32)?;
        let mut d = Deps::default();
        for _ in 0..n {
            let p = PathBuf::from(i.str()?);
            let (tag, a, b) = (i.u64()?, i.u64()?, i.u64()?);
            let seen = match tag {
                0 => Seen::Absent,
                1 => Seen::There,
                2 => Seen::Bytes(a as u128 | (b as u128) << 64),
                3 => Seen::Big(a, b),
                4 => Seen::Source {
                    len: i.u64()?,
                    hash: a as u128 | (b as u128) << 64,
                },
                5 => Seen::UnreadableSource,
                6 => Seen::MediaOpenFailure,
                7 => Seen::MediaReadFailure,
                _ => return None,
            };
            d.0.insert(p, seen);
        }
        for _ in 0..i.count(10)? {
            let name = PathBuf::from(i.str()?);
            let (&tag, rest) = i.0.split_first()?;
            i.0 = rest;
            let lookup = match tag {
                0 => Lookup::Canonical,
                1 => Lookup::Assembly(Self::read_path(i)?),
                2 => Lookup::Media {
                    directory: i.str()?.into(),
                    fence: Self::read_path(i)?,
                    file: i.str()?.into(),
                },
                _ => return None,
            };
            let (&tag, rest) = i.0.split_first()?;
            i.0 = rest;
            let target = match tag {
                0 => Resolution::Missing,
                1 => Resolution::Found(i.str()?.into()),
                2 => Resolution::Outside,
                3 => Resolution::WrongKind,
                _ => return None,
            };
            d.1.insert((name, lookup), target);
        }
        d.2.mixed = i.bool()?;
        for _ in 0..i.count(24)? {
            let path = PathBuf::from(i.str()?);
            let h = i.u64()? as u128 | ((i.u64()? as u128) << 64);
            d.remember_media(&path, h);
        }
        Some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watch_sees_reads_and_its_parent_gets_them() {
        let d = forge_dirs::temp_dir().join(format!("forge-deps-{}", forge_dirs::process_id()));
        forge_dirs::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a.fg"), d.join("b.fg"));
        forge_dirs::fs::write(&a, "one").unwrap();
        let _ = forge_dirs::fs::remove_file(&b);
        let outer = watch();
        let inner = watch();
        file(&a);
        file(&b);
        let got = inner.done();
        assert_eq!(got.0.len(), 2);
        assert!(got.current());
        let all = outer.done();
        assert_eq!(all, got);
        forge_dirs::fs::write(&b, "now here").unwrap();
        assert!(!all.current(), "a file that came is a change");
        forge_dirs::fs::remove_file(&b).unwrap();
        assert!(all.current());
        forge_dirs::fs::write(&a, "two").unwrap();
        assert!(!all.current(), "new bytes are a change");
        let _ = forge_dirs::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_replaced_with_its_time_put_back_is_a_change() {
        let d = forge_dirs::temp_dir().join(format!("forge-deps-stamp-{}", forge_dirs::process_id()));
        forge_dirs::fs::create_dir_all(&d).unwrap();
        let a = d.join("a.ttf");
        let when = forge_math::clock::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let put = |bytes: &[u8]| {
            forge_dirs::fs::write(&a, bytes).unwrap();
            forge_dirs::fs::File::options()
                .write(true)
                .open(&a)
                .unwrap()
                .set_modified(when)
                .unwrap();
        };
        put(b"one");
        let w = watch();
        file(&a);
        let seen = w.done();
        assert!(seen.current());
        put(b"two");
        assert!(!seen.current(), "same length and time, new bytes");
        let w = watch();
        file(&a);
        let revised = w.done();
        assert!(Deps::current_many([&revised, &revised]));
        assert!(!Deps::current_many([&revised, &seen, &revised]));
        let _ = forge_dirs::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn the_checked_reader_reads_only_a_plain_file_by_its_own_name() {
        let d = forge_dirs::temp_dir().join(format!("forge-deps-plain-{}", forge_dirs::process_id()));
        let _ = forge_dirs::fs::remove_dir_all(&d);
        forge_dirs::fs::create_dir_all(&d).unwrap();
        let (a, link, pipe) = (d.join("a.ttf"), d.join("l.ttf"), d.join("p.ttf"));
        forge_dirs::fs::write(&a, b"12345").unwrap();
        std::os::unix::fs::symlink(&a, &link).unwrap();
        assert_eq!(read_plain(&a, 5), Ok(b"12345".to_vec()));
        assert_eq!(read_plain(&a, 4), Err(Refused::TooBig(5)));
        assert_eq!(
            read_plain(&link, 100),
            Err(Refused::NotPlain),
            "a link is not followed"
        );
        assert_eq!(read_plain(&d, 100), Err(Refused::NotPlain));
        assert_eq!(read_plain(&d.join("none"), 100), Err(Refused::NotPlain));
        assert_eq!(read_plain(Path::new("/dev/zero"), 100), Err(Refused::NotPlain));
        // a pipe: refused at the look, and never a read that waits for a writer
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        if made.is_ok_and(|s| s.success()) {
            assert_eq!(read_plain(&pipe, 100), Err(Refused::NotPlain));
        }
        let _ = forge_dirs::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_special_file_is_never_read() {
        let w = watch();
        file(Path::new("/dev/zero"));
        let d = w.done();
        assert_eq!(d.0.get(Path::new("/dev/zero")), Some(&Seen::There));
        assert!(d.current());
    }

    #[test]
    fn a_large_file_is_not_read_past_the_limit() {
        let d = forge_dirs::temp_dir().join(format!("forge-deps-big-{}", forge_dirs::process_id()));
        forge_dirs::fs::create_dir_all(&d).unwrap();
        let f = d.join("big.fg");
        forge_dirs::fs::write(&f, vec![b'x'; 100]).unwrap();
        assert!(matches!(contents(&f, 10), Seen::Big(100, _)));
        assert!(matches!(contents(&f, 1000), Seen::Bytes(_)));
    }

    /// A root with a part in it, a file outside it, and a link inside it to that file.
    fn fenced(tag: &str) -> (PathBuf, PathBuf) {
        let base =
            forge_dirs::temp_dir().join(format!("forge-deps-fence-{tag}-{}", forge_dirs::process_id()));
        let (root, out) = (base.join("root"), base.join("outside"));
        forge_dirs::fs::create_dir_all(&root).unwrap();
        forge_dirs::fs::create_dir_all(&out).unwrap();
        forge_dirs::fs::write(out.join("secret.fg"), "shared s = 1\n").unwrap();
        let link = root.join("link.fg");
        // a link where the system makes one (unix); elsewhere (wasm, Windows without the right)
        // there is none, and a name with nothing there must be refused all the same
        #[cfg(unix)]
        if forge_dirs::fs::symlink_metadata(&link).is_err() {
            std::os::unix::fs::symlink(out.join("secret.fg"), &link).unwrap();
        }
        #[cfg(not(unix))]
        let _ = &link;
        (root, out)
    }

    fn located(root: &Path, file: &str) -> (Option<PathBuf>, Deps) {
        let w = watch();
        let fence = Some(forge_dirs::fs::canonicalize(root).unwrap());
        let got = crate::asm::locate(&Some(root.to_path_buf()), &fence, file);
        (got, w.done())
    }

    fn read_any(d: &Deps) -> bool {
        d.0.values().any(|s| matches!(s, Seen::Bytes(_) | Seen::Big(..)))
    }

    #[test]
    fn a_path_out_of_the_root_is_not_read() {
        let (root, _) = fenced("out");
        let (got, d) = located(&root, "../outside/secret.fg");
        assert_eq!(got, None);
        assert!(!read_any(&d), "{d:?}");
        let (got, d) = located(&root, "../../../../../../dev/zero");
        assert_eq!(got, None);
        assert!(!read_any(&d), "{d:?}");
    }

    #[test]
    fn a_link_out_of_the_root_is_not_read() {
        let (root, _) = fenced("link");
        let (got, d) = located(&root, "link.fg");
        assert_eq!(got, None);
        assert!(!read_any(&d), "{d:?}");
        // the link was seen, as there, not followed
        #[cfg(unix)]
        assert_eq!(d.0.get(&root.join("link.fg")), Some(&Seen::There));
    }

    #[cfg(unix)]
    #[test]
    fn assembly_aliases_revalidate_the_named_file_and_the_original_fence() {
        use std::os::unix::fs::symlink;
        let (root, outside) = fenced("assembly-bindings");
        let real = forge_dirs::fs::canonicalize(&root).unwrap();
        for dir in ["a", "b"] {
            let d = real.join(dir);
            forge_dirs::fs::create_dir_all(&d).unwrap();
            // Identical child text can resolve its relative parts differently.
            forge_dirs::fs::write(d.join("kit.fg"), "assembly\n").unwrap();
        }
        let link = real.join("child");
        let rebind = |target: &Path| {
            let _ = forge_dirs::fs::remove_file(&link);
            symlink(target, &link).unwrap();
        };
        rebind(&real.join("a"));
        let (path, first) = located(&real, "child/kit.fg");
        assert_eq!(path, Some(real.join("a/kit.fg")));
        let mut bytes = crate::store::Out::default();
        first.write(&mut bytes);
        let saved = Deps::read(&mut crate::store::In(&bytes.0)).unwrap();
        assert_eq!(saved, first);
        assert!(saved.current());

        rebind(&real.join("b"));
        assert!(!saved.current());
        let (_, changed) = located(&real, "child/kit.fg");
        assert!(changed.current());
        assert!(Deps::current_many([&changed, &changed]));
        assert!(!Deps::current_many([&changed, &saved, &changed]));
        rebind(&outside);
        forge_dirs::fs::write(outside.join("kit.fg"), "outside").unwrap();
        let (denied, blocked) = located(&real, "child/kit.fg");
        assert!(denied.is_none() && blocked.current() && !read_any(&blocked));
        assert!(!changed.current());
        rebind(&real.join("a"));
        assert!(!blocked.current());

        let future = real.join("future.fg");
        let _ = forge_dirs::fs::remove_file(&future);
        let dangling = real.join("dangling.fg");
        let _ = forge_dirs::fs::remove_file(&dangling);
        symlink(&future, &dangling).unwrap();
        let (none, pending) = located(&real, "dangling.fg");
        assert!(none.is_none() && pending.current());
        forge_dirs::fs::write(&future, "assembly\n").unwrap();
        assert!(!pending.current());
        let _ = forge_dirs::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn nothing_is_kept_unwatched() {
        file(Path::new("/nonexistent/x.fg"));
        let w = watch();
        assert!(w.done().0.is_empty());
    }
}
