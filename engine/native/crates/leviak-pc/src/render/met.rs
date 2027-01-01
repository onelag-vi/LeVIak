//! What the engine creates on this PC that no list has (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! The renderer comes with a list of the pipelines the game was ever seen to create, and with the PC programs they are made of. An update of the
//! game, or a corner of it nobody has been to, may bring others. Pipelines are then written into a list of this PC's own, which the step that
//! compiles before play reads too ([`super::prepare`]); a program the pack lacks (a mod's, as a rule) is kept as the engine has it: the
//! next start of `leviak.exe` converts it.
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::ahead::name_of;
use super::compiled::Name;
use super::created;
use super::desc::Pipeline;
use super::pack::Pack;

/// This PC's own list, and the programs: behind a tag of eight bytes each one behind its length.
pub(super) const PIPELINES: &str = "created.bin";
const PROGRAMS: &str = "programs-wanted.bin";
const PROGRAMS_TAG: &[u8; 8] = b"VICPSHD1";
/// How often what is new is looked through. (Often: a draw may want it soon.)
const OFTEN: Duration = Duration::from_millis(100);
/// The same where nothing is made at once.
const SELDOM: Duration = Duration::from_secs(2);
/// So many that no list has are made at once in a run. (After an update of the game there may be thousands: those are for the step before play.)
const AT_ONCE: u64 = 256;

/// A program's stage, by its number ([`created`]), its hash and its code as the engine has it.
type Wanted = (u8, u64, Vec<u8>);

/// What the end of the game asks of the thread that writes ([`Met::written`]).
#[derive(Default)]
struct Asked {
    /// Looks that were asked for, and up to which of them one has begun and is done.
    wishes: u64,
    begun: u64,
    done: u64,
    /// The last look has written all there was.
    all: bool,
    /// Nobody will: there is no file to write into.
    never: bool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct Met {
    pack: Arc<Pack>,
    new: Mutex<Vec<Arc<[u8]>>>,
    /// Programs the pack does not have: which, and those not written down yet.
    without: Mutex<(HashSet<(u8, u64)>, Vec<Wanted>)>,
    /// Pipelines the engine created; those no list had.
    created: AtomicU64,
    unheard: AtomicU64,
    asked: Mutex<Asked>,
    moved: Condvar,
}

impl Met {
    pub(super) fn new(pack: Arc<Pack>) -> Met {
        let (created, unheard) = (AtomicU64::new(0), AtomicU64::new(0));
        Met { pack, new: Mutex::default(), without: Mutex::default(), created, unheard, asked: Mutex::default(), moved: Condvar::new() }
    }

    /// The engine created a pipeline. `words`: as it is written down ([`created`]).
    pub(super) fn pipeline(&self, words: &Arc<[u8]>) {
        self.created.fetch_add(1, Relaxed);
        self.new.lock().unwrap_or_else(PoisonError::into_inner).push(words.clone());
    }

    /// One with this program.
    pub(super) fn program(&self, stage: u8, hash: u64, code: &[u8]) {
        if created::stage(stage).is_some_and(|s| self.pack.has(hash, s)) {
            return;
        }
        let mut w = self.without.lock().unwrap_or_else(PoisonError::into_inner);
        if w.0.insert((stage, hash)) {
            tracing::info!("PC renderer: the pack does not have program {hash:016x} (stage {stage}), which the engine makes a pipeline of");
            w.1.push((stage, hash, code.to_vec()));
        }
    }

    /// `LEVIAK_PC_RENDER_MET_AHEAD=0`: what no list has is only written down, and compiled when a draw wants it.
    pub(super) fn makes_at_once() -> bool {
        let on = std::env::var("LEVIAK_PC_RENDER_MET_AHEAD").map_or(true, |v| v.trim() != "0");
        if !on {
            tracing::info!("PC renderer: a pipeline that no list has is compiled when a draw wants it (LEVIAK_PC_RENDER_MET_AHEAD=0)");
        }
        on
    }

    /// Writes down what is new, into `folder`, until the process ends. `lists`: those there are, with this PC's own. `make` has the pipeline of one that no
    /// list had made beside the game (`None`: nobody does): nothing has compiled it, and a draw that comes first waits for all of that (442 ms for one in play).
    pub(super) fn work(&self, folder: &Path, lists: &[PathBuf], make: Option<&dyn Fn(&Pipeline)>) {
        // SAFETY: a plain call on the thread itself.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        match Book::open(folder, lists) {
            Ok(mut book) => loop {
                let begun = {
                    let mut asked = lock(&self.asked);
                    asked.begun = asked.wishes;
                    asked.begun
                };
                let all = self.look(&mut book, make.unwrap_or(&|_| ()));
                let mut asked = lock(&self.asked);
                (asked.done, asked.all) = (begun, all);
                self.moved.notify_all();
                drop(self.moved.wait_timeout_while(asked, if make.is_some() { OFTEN } else { SELDOM }, |asked| asked.wishes == asked.begun));
            },
            Err(why) => {
                tracing::warn!(why, "PC renderer: pipelines of this PC's own are not written down");
                lock(&self.asked).never = true;
                self.moved.notify_all();
                loop {
                    self.new.lock().unwrap_or_else(PoisonError::into_inner).clear();
                    std::thread::sleep(OFTEN);
                }
            }
        }
    }

    /// Before the process ends: has what was met until now written down, by the thread that does it anyway, and waits so long for that at the most.
    /// Whether all of it is. (Who comes before that look has begun waits for the same one.)
    pub(super) fn written(&self, at_most: Duration) -> bool {
        let mut asked = lock(&self.asked);
        if asked.wishes == asked.begun {
            asked.wishes += 1;
        }
        let mine = asked.wishes;
        self.moved.notify_all();
        let (asked, _) = self.moved.wait_timeout_while(asked, at_most, |asked| !asked.never && asked.done < mine).unwrap_or_else(PoisonError::into_inner);
        asked.done >= mine && asked.all
    }

    /// Whether all that is new could be written. What could not waits for the next look, before what comes meanwhile: the engine creates it only once.
    fn look(&self, book: &mut Book, make: &dyn Fn(&Pipeline)) -> bool {
        let mut new = std::mem::take(&mut *lock(&self.new));
        let (_, pipelines) = write_down(&mut new, |words| {
            let of = book.pipeline(words)?;
            if let Some(of) = &of
                && self.unheard.fetch_add(1, Relaxed) < AT_ONCE
            {
                make(of);
            }
            Ok(of.is_some())
        });
        put_back(new, &mut lock(&self.new));
        let mut new = std::mem::take(&mut lock(&self.without).1);
        let (_, programs) = write_down(&mut new, |(_, hash, code)| book.program(*hash, code));
        put_back(new, &mut lock(&self.without).1);
        let why = pipelines.or(programs);
        // (Once, not every two seconds for as long as the disk is full.)
        if let Some(why) = &why
            && !book.failed
        {
            tracing::warn!("PC renderer: pipelines or programs the engine came with cannot be written down for now: {why}");
        }
        book.failed = why.is_some();
        !book.failed
    }

    pub(super) fn line(&self) -> String {
        let without = self.without.lock().unwrap_or_else(PoisonError::into_inner).0.len();
        format!("{} pipelines created, {} of them in no list so far, {without} programs not in the pack", self.created.load(Relaxed), self.unheard.load(Relaxed))
    }
}

/// Writes one after the other, until one cannot be: how many the file did not have, and why it ended there. Those that are done go out of `all`.
fn write_down<T>(all: &mut Vec<T>, mut write: impl FnMut(&T) -> std::io::Result<bool>) -> (u64, Option<std::io::Error>) {
    let (mut done, mut new, mut why) = (0, 0, None);
    for one in &*all {
        match write(one) {
            Ok(was_new) => new += u64::from(was_new),
            Err(e) => {
                why = Some(e);
                break;
            }
        }
        done += 1;
    }
    all.drain(..done);
    (new, why)
}

/// `left` stands before what came since it was taken out.
fn put_back<T>(mut left: Vec<T>, waiting: &mut Vec<T>) {
    left.append(waiting);
    *waiting = left;
}

/// The files, and what stands in them.
struct Book {
    /// The last look could not write all of it.
    failed: bool,
    pipelines: File,
    known: HashSet<Name>,
    /// (There is none before there is a program to write.)
    programs: (PathBuf, Option<(File, HashSet<u64>)>),
}

impl Book {
    fn open(folder: &Path, lists: &[PathBuf]) -> Result<Book, String> {
        let path = folder.join(PIPELINES);
        let of = |e: std::io::Error| format!("{}: {e}", path.display());
        std::fs::create_dir_all(folder).map_err(of)?;
        let mut known = HashSet::new();
        for list in lists.iter().filter(|l| **l != path && l.exists()) {
            known.extend(created::pipelines(list)?.iter().map(|p| name_of(p, false)));
        }
        let mut pipelines = OpenOptions::new().write(true).create(true).truncate(false).open(&path).map_err(of)?;
        let have = std::fs::read(&path).map_err(of)?;
        // (A list that is none, or the last of it cut short, is written over.)
        let whole = created::list(&have).map_or(0, |(all, whole)| {
            known.extend(all.iter().map(|p| name_of(p, false)));
            whole
        });
        pipelines.set_len(whole as u64).and_then(|()| pipelines.seek(SeekFrom::End(0))).map_err(of)?;
        if whole == 0 {
            pipelines.write_all(created::TAG).map_err(of)?;
        }
        Ok(Book { failed: false, pipelines, known, programs: (folder.join(PROGRAMS), None) })
    }

    /// The pipeline, if it is in no list. Then it is in this one from now on.
    fn pipeline(&mut self, words: &[u8]) -> std::io::Result<Option<Pipeline>> {
        let Ok(of) = created::pipeline(words) else { return Ok(None) };
        let name = name_of(&of, false);
        if self.known.contains(&name) {
            return Ok(None);
        }
        let mut record = (words.len() as u32).to_le_bytes().to_vec();
        record.extend(words);
        // (Not written: it is in no list, and is tried again.)
        add(&mut self.pipelines, &record)?;
        self.known.insert(name);
        Ok(Some(of))
    }

    /// The same for a program: whether the file did not have it.
    fn program(&mut self, hash: u64, code: &[u8]) -> std::io::Result<bool> {
        let (path, open) = &mut self.programs;
        let (file, known) = match open {
            Some(open) => open,
            None => {
                let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
                let mut have = Vec::new();
                file.read_to_end(&mut have)?;
                // (As above: what is behind the last whole one is written over. Whoever reads the file would find nothing behind it.)
                let (all, whole) = programs(&have);
                file.set_len(whole as u64)?;
                file.seek(SeekFrom::Start(whole as u64))?;
                if whole == 0 {
                    add(&mut file, PROGRAMS_TAG)?;
                }
                open.insert((file, all.iter().map(|code| created::hash(code)).collect()))
            }
        };
        if known.contains(&hash) {
            return Ok(false);
        }
        let mut record = (code.len() as u32).to_le_bytes().to_vec();
        record.extend(code);
        add(file, &record)?;
        known.insert(hash);
        Ok(true)
    }
}

/// Puts it behind the rest, all of it or nothing: behind half a record nobody would find the next one.
fn add(file: &mut File, record: &[u8]) -> std::io::Result<()> {
    let whole = file.stream_position()?;
    file.write_all(record).inspect_err(|_| {
        let _ = file.seek(SeekFrom::Start(whole)).and_then(|_| file.set_len(whole));
    })
}

/// The programs in what a file has, and how many of its bytes are whole.
fn programs(have: &[u8]) -> (Vec<Vec<u8>>, usize) {
    let Some(mut rest) = have.strip_prefix(PROGRAMS_TAG) else { return (Vec::new(), 0) };
    let mut all = Vec::new();
    while let Some((len, behind)) = rest.split_first_chunk::<4>()
        && let Some((code, more)) = behind.split_at_checked(u32::from_le_bytes(*len) as usize)
    {
        all.push(code.to_vec());
        rest = more;
    }
    (all, have.len() - rest.len())
}

#[cfg(test)]
mod tests {
    use super::super::compiled::tests::folder;
    use super::super::pack::tests::pack;
    use super::*;
    use std::time::Instant;

    impl Met {
        fn looks_for_an_end(&self) -> u64 {
            lock(&self.asked).begun
        }
    }
    fn look(met: &Met, book: &mut Book) -> bool {
        met.look(book, &|_| ())
    }
    fn kept(folder: &Path) -> Vec<Vec<u8>> {
        programs(&std::fs::read(folder.join(PROGRAMS)).unwrap()).0
    }

    fn compute(hash: u64) -> Arc<[u8]> {
        let mut words = vec![1, 5];
        words.extend(hash.to_le_bytes());
        words.push(0);
        words.into()
    }

    #[test]
    fn only_what_no_list_has_is_written_down() {
        let folder = folder("met");
        std::fs::create_dir_all(&folder).unwrap();
        // One the renderer came with.
        let came = folder.join("came.pipelines");
        let mut list = created::TAG.to_vec();
        list.extend((compute(1).len() as u32).to_le_bytes());
        list.extend(&*compute(1));
        std::fs::write(&came, &list).unwrap();
        let own = folder.join(PIPELINES);
        let lists = [came, own.clone(), folder.join("there is none")];
        let hashes = || created::pipelines(&own).unwrap().iter().map(|p| p.compute.unwrap()).collect::<Vec<_>>();
        let made = std::cell::RefCell::new(Vec::new());
        let there = Arc::new(pack("met", &[(7, 3, 0, Vec::new(), Vec::new())]));
        let run = |of: &[u64], code: &[(u8, u64, &[u8])]| {
            let met = Met::new(there.clone());
            let mut book = Book::open(&folder, &lists).unwrap();
            made.borrow_mut().clear();
            let make = |of: &Pipeline| made.borrow_mut().push(of.compute.unwrap());
            for &hash in of {
                met.pipeline(&compute(hash));
                met.look(&mut book, &make);
            }
            code.iter().for_each(|(stage, hash, code)| met.program(*stage, *hash, code));
            met.look(&mut book, &make);
            met.line()
        };
        let line = run(&[1, 2, 3, 2], &[]);
        assert!(line.starts_with("4 pipelines created, 2 of them in no list so far, 0 programs"), "{line}");
        assert_eq!(hashes(), [2, 3]);
        // Those are made at once, each of them once.
        assert_eq!(*made.borrow(), [2, 3]);
        // The next run ended in the middle of a record.
        let have = std::fs::read(&own).unwrap();
        std::fs::write(&own, &have[..have.len() - 1]).unwrap();
        // The pack has compute program 7, and none like these: each is kept once, in all runs.
        let (a, b) = (created::hash(b"one"), created::hash(b"another"));
        let line = run(&[2, 3, 4], &[(5, 7, b"has it"), (5, a, b"one"), (5, a, b"one"), (0, b, b"another")]);
        assert!(line.starts_with("3 pipelines created, 2 of them in no list so far, 2 programs"), "{line}");
        assert_eq!(hashes(), [2, 3, 4]);
        assert_eq!(*made.borrow(), [3, 4]);
        run(&[], &[(5, a, b"one")]);
        assert_eq!(kept(&folder), [b"one".to_vec(), b"another".to_vec()]);
        // Something else under its name.
        std::fs::write(&own, b"something else").unwrap();
        run(&[5], &[]);
        assert_eq!(hashes(), [5]);
        // After an update of the game there are too many for that.
        run(&(100..100 + 2 * AT_ONCE).collect::<Vec<_>>(), &[]);
        assert_eq!((made.borrow().len() as u64, hashes().len() as u64), (AT_ONCE, 1 + 2 * AT_ONCE));
    }

    /// What a list of the PC's own has, by the programs' hashes.
    fn hashes(folder: &Path) -> Vec<u64> {
        created::pipelines(&folder.join(PIPELINES)).unwrap().iter().map(|p| p.compute.unwrap()).collect()
    }

    /// One that writes on a thread of its own, as in the game, and has looked once already: by itself it looks again only after [`SELDOM`].
    fn at_work(name: &str) -> (Arc<Met>, PathBuf) {
        let folder = folder(name);
        let met = Arc::new(Met::new(Arc::new(pack(name, &[(7, 3, 0, Vec::new(), Vec::new())]))));
        let (theirs, there) = (met.clone(), folder.clone());
        std::thread::spawn(move || theirs.work(&there, &[], None));
        let began = Instant::now();
        while !folder.join(PIPELINES).exists() {
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(200));
        (met, folder)
    }

    #[test]
    fn what_was_just_met_is_there_before_the_end() {
        let (met, folder) = at_work("met at the end");
        let began = Instant::now();
        met.pipeline(&compute(2));
        met.program(5, created::hash(b"one"), b"one");
        assert!(met.written(Duration::from_secs(20)));
        assert!(began.elapsed() < SELDOM - Duration::from_millis(500), "it was only waited for: {:?}", began.elapsed());
        assert_eq!((hashes(&folder), kept(&folder)), (vec![2], vec![b"one".to_vec()]));
        // Once more, with something new and with nothing.
        met.pipeline(&compute(3));
        assert!(met.written(Duration::from_secs(20)) && met.written(Duration::from_secs(20)));
        assert_eq!(hashes(&folder), [2, 3]);
    }

    #[test]
    fn the_end_does_not_wait_for_one_who_cannot_write() {
        // Nobody is there; then one who has no folder.
        let met = Arc::new(Met::new(Arc::new(pack("met by nobody", &[(7, 3, 0, Vec::new(), Vec::new())]))));
        met.pipeline(&compute(2));
        let began = Instant::now();
        assert!(!met.written(Duration::from_millis(60)));
        let file = folder("met no folder").with_extension("file");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"").unwrap();
        let theirs = met.clone();
        std::thread::spawn(move || theirs.work(&file, &[], None));
        assert!(!met.written(Duration::from_secs(20)));
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    }

    #[test]
    fn two_ends_at_once_are_one_look() {
        let folder = folder("met twice");
        let met = Arc::new(Met::new(Arc::new(pack("met twice", &[(7, 3, 0, Vec::new(), Vec::new())]))));
        met.pipeline(&compute(2));
        let ends = [(); 2].map(|()| {
            let met = met.clone();
            std::thread::spawn(move || met.written(Duration::from_secs(20)))
        });
        std::thread::sleep(Duration::from_millis(300));
        let (theirs, there) = (met.clone(), folder.clone());
        std::thread::spawn(move || theirs.work(&there, &[], None));
        assert!(ends.into_iter().all(|end| end.join().unwrap()));
        assert_eq!((hashes(&folder), met.looks_for_an_end()), (vec![2], 1));
    }

    #[test]
    fn what_could_not_be_written_is_said_and_harms_nothing_behind_it() {
        let folder = folder("met a full disk");
        let there = Arc::new(pack("met a full disk", &[(7, 3, 0, Vec::new(), Vec::new())]));
        let met = Met::new(there);
        let mut book = Book::open(&folder, &[]).unwrap();
        met.pipeline(&compute(2));
        met.program(5, created::hash(b"one"), b"one");
        assert!(look(&met, &mut book));
        // (Windows takes nothing into a file somebody else has locked, as it takes nothing onto a full disk.)
        let locks = [PIPELINES, PROGRAMS].map(|name| {
            let file = OpenOptions::new().read(true).write(true).open(folder.join(name)).unwrap();
            file.lock().unwrap();
            file
        });
        [3, 4].iter().for_each(|&hash| met.pipeline(&compute(hash)));
        met.program(5, created::hash(b"another"), b"another");
        assert!(!look(&met, &mut book), "it is said");
        assert!(!look(&met, &mut book), "nothing new came, and those are still not written");
        // What comes meanwhile, one of them once more, waits behind them.
        [5, 3].iter().for_each(|&hash| met.pipeline(&compute(hash)));
        met.program(5, created::hash(b"a third"), b"a third");
        assert!(!look(&met, &mut book));
        drop(locks);
        assert!(look(&met, &mut book));
        assert_eq!((hashes(&folder), kept(&folder)), (vec![2, 3, 4, 5], vec![b"one".to_vec(), b"another".to_vec(), b"a third".to_vec()]));
        assert!(met.line().starts_with("5 pipelines created, 4 of them in no list so far, 3 programs"), "{}", met.line());
    }

    /// The engine creates each only once: nobody hands in again what could not be written.
    #[test]
    fn what_a_file_did_not_take_for_a_while_is_there_at_the_end() {
        let (met, folder) = at_work("met locked for a while");
        met.program(5, created::hash(b"one"), b"one");
        assert!(met.written(Duration::from_secs(20)));
        let locks = [PIPELINES, PROGRAMS].map(|name| {
            let file = OpenOptions::new().read(true).write(true).open(folder.join(name)).unwrap();
            file.lock().unwrap();
            file
        });
        met.pipeline(&compute(2));
        met.program(5, created::hash(b"another"), b"another");
        assert!(!met.written(Duration::from_secs(20)));
        assert!(!met.written(Duration::from_secs(20)), "it is lost, and the end is told that all is well");
        drop(locks);
        assert!(met.written(Duration::from_secs(20)));
        assert_eq!((hashes(&folder), kept(&folder)), (vec![2], vec![b"one".to_vec(), b"another".to_vec()]));
    }

    #[test]
    fn a_program_behind_one_cut_short_is_not_lost() {
        let folder = folder("met cut short");
        let there = Arc::new(pack("met cut short", &[(7, 3, 0, Vec::new(), Vec::new())]));
        let run = |code: &[u8]| {
            let met = Met::new(there.clone());
            met.program(5, created::hash(code), code);
            met.look(&mut Book::open(&folder, &[]).unwrap(), &|_| ());
        };
        run(b"one");
        run(b"cut short");
        // The PC went off in the middle of the last one: in its code, then in its length.
        for left in [5, 11] {
            let have = std::fs::read(folder.join(PROGRAMS)).unwrap();
            std::fs::write(folder.join(PROGRAMS), &have[..have.len() - left]).unwrap();
            run(b"another");
            assert_eq!(kept(&folder), [b"one".to_vec(), b"another".to_vec()], "{left}");
            std::fs::write(folder.join(PROGRAMS), &have).unwrap();
        }
        // Something else under its name, and a file that has only its tag.
        for bytes in [&b"something else"[..], PROGRAMS_TAG] {
            std::fs::write(folder.join(PROGRAMS), bytes).unwrap();
            run(b"another");
            assert_eq!(kept(&folder), [b"another".to_vec()]);
        }
    }

    /// The process really ends, as when the player closes the window, right after something was met.
    #[test]
    fn a_game_that_ends_has_written_down_what_it_met() {
        const CHILD: &str = "LEVIAK_TEST_MET_ENDS";
        if let Some(folder) = std::env::var_os(CHILD) {
            let met = Arc::new(Met::new(Arc::new(pack("met by the child", &[(7, 3, 0, Vec::new(), Vec::new())]))));
            super::super::start::writes(&met);
            let (theirs, there) = (met.clone(), PathBuf::from(folder));
            std::thread::spawn(move || theirs.work(&there, &[], None));
            std::thread::sleep(Duration::from_millis(500));
            met.pipeline(&compute(2));
            met.program(5, created::hash(b"one"), b"one");
            crate::system::end("a test");
            std::thread::sleep(Duration::from_secs(30));
            unreachable!("the process has ended");
        }
        let folder = folder("met by a game");
        std::fs::create_dir_all(&folder).unwrap();
        let name = concat!(module_path!(), "::a_game_that_ends_has_written_down_what_it_met").split_once("::").unwrap().1;
        let ended = std::process::Command::new(std::env::current_exe().unwrap()).args([name, "--exact", "--nocapture"]).env(CHILD, &folder).output().unwrap();
        assert!(ended.status.success(), "{ended:?}");
        assert_eq!((hashes(&folder), kept(&folder)), (vec![2], vec![b"one".to_vec()]));
    }
}
