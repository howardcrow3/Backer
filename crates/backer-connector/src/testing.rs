//! Test helpers for other crates' tests: a connector whose copies hang until the test lets them go
//! (the stall watchdog's end-to-end test, issue 62). Not used by the app.
use crate::{Connector, DirEntry, Eraser, PutResult, Reader, RemoteStat, Setup, TempCleaner};
use backer_core::Result;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Open = copies go through. Closed = `put_file` waits. Counts the copies that reached it.
#[derive(Default)]
pub struct Gate {
    state: Mutex<(bool, u32)>,
    cv: Condvar,
}

impl Gate {
    pub fn pass(&self) {
        let mut s = self.state.lock().unwrap();
        s.1 += 1;
        self.cv.notify_all();
        while !s.0 {
            s = self.cv.wait(s).unwrap();
        }
    }
    pub fn open(&self) {
        self.state.lock().unwrap().0 = true;
        self.cv.notify_all();
    }
    pub fn wait_for_stuck(&self, n: u32) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut s = self.state.lock().unwrap();
        while s.1 < n {
            assert!(Instant::now() < deadline, "no copy reached the gate");
            s = self.cv.wait_timeout(s, Duration::from_millis(100)).unwrap().0;
        }
    }
}

/// Wraps a connector so its copies wait at a [`Gate`].
pub struct Gated<C> {
    pub inner: C,
    pub gate: Arc<Gate>,
}

impl<C: Connector> Connector for Gated<C> {
    fn check_ready(&self) -> Result<()> {
        self.inner.check_ready()
    }
    fn stat(&self, rel: &str) -> Result<Option<RemoteStat>> {
        self.inner.stat(rel)
    }
    fn put_file(&self, src: &Path, rel: &str, run: i64, seq: u64) -> Result<PutResult> {
        self.gate.pass();
        self.inner.put_file(src, rel, run, seq)
    }
    fn hash(&self, rel: &str) -> Result<String> {
        self.inner.hash(rel)
    }
    fn list_temp_files(&self, rel_dir: &str) -> Result<Vec<String>> {
        self.inner.list_temp_files(rel_dir)
    }
}
impl<C: TempCleaner> TempCleaner for Gated<C> {
    fn remove_temp(&self, rel: &str) -> Result<()> {
        self.inner.remove_temp(rel)
    }
}
impl<C: Eraser> Eraser for Gated<C> {
    fn erase(&self, rel: &str) -> Result<()> {
        self.inner.erase(rel)
    }
}
impl<C: Reader> Reader for Gated<C> {
    fn list_dir(&self, rel_dir: &str) -> Result<Vec<DirEntry>> {
        self.inner.list_dir(rel_dir)
    }
    fn read_file(&self, rel: &str, out: &mut dyn Write) -> Result<u64> {
        self.inner.read_file(rel, out)
    }
}
impl<C: Setup> Setup for Gated<C> {
    fn reachable(&self) -> Result<()> {
        self.inner.reachable()
    }
    fn check_writable(&self) -> Result<()> {
        self.inner.check_writable()
    }
    fn init_marker(&self) -> Result<()> {
        self.inner.init_marker()
    }
    fn create_dir(&self, rel: &str) -> Result<()> {
        self.inner.create_dir(rel)
    }
}

