//! What the plug-in costs the PC, by what it does: the processor time of each of its threads' work, summed by name and
//! written to log.txt once a minute with how long the map was following, covered or lost, the pictures asked of
//! aLogs, and the memory held. Reading a thread's own time is a system call of well under a microsecond.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

/// By kind of work: the cycles it had, and how many times it was done.
static SPENT: Mutex<BTreeMap<&'static str, (u64, u64)>> = Mutex::new(BTreeMap::new());
/// Things counted (pictures got and missed), and how long the follower was in each state.
static COUNTED: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());
static STATES: Mutex<BTreeMap<&'static str, Duration>> = Mutex::new(BTreeMap::new());

/// One more of `what`.
pub fn count(what: &'static str) {
    *COUNTED.lock().unwrap().entry(what).or_default() += 1;
}

/// The follower was in this state for `time` more.
pub fn state(what: &'static str, time: Duration) {
    *STATES.lock().unwrap().entry(what).or_default() += time;
}

/// The counts and the states' times since the last call, as words: "following 41 s, covered 12 s; minimaps 1764, ...".
pub fn take_counted() -> String {
    let states = std::mem::take(&mut *STATES.lock().unwrap());
    let counted = std::mem::take(&mut *COUNTED.lock().unwrap());
    let mut s: Vec<(&str, Duration)> = states.into_iter().filter(|(_, t)| t.as_secs_f64() >= 0.5).collect();
    s.sort_by(|a, b| b.1.cmp(&a.1));
    let s: Vec<String> = s.iter().map(|(k, t)| format!("{k} {:.0} s", t.as_secs_f64())).collect();
    let c: Vec<String> = counted.iter().map(|(k, n)| format!("{k} {n}")).collect();
    format!("{}; {}", s.join(", "), c.join(", "))
}

/// The processor cycles this thread has had so far. (Its time as Windows gives it moves only every 15.6 ms, too
/// coarse for a look of 2 ms; the cycles are exact, and a minute's worth is turned into time by the process's own:
/// its time over its cycles.)
pub fn thread_time() -> u64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::GetCurrentThread;
        use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;
        let mut cycles = 0u64;
        if QueryThreadCycleTime(GetCurrentThread(), &mut cycles) != 0 {
            return cycles;
        }
    }
    0
}

/// The whole process's processor time and cycles so far, and the memory it holds now (bytes).
pub fn process() -> (Duration, u64, u64) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        use windows_sys::Win32::System::WindowsProgramming::QueryProcessCycleTime;
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut made, mut ended, mut kernel, mut user) = (zero, zero, zero, zero);
        let hundred_ns = |t: &FILETIME| Duration::from_nanos(((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) * 100);
        let time = if GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user) != 0 { hundred_ns(&kernel) + hundred_ns(&user) } else { Duration::ZERO };
        let mut cycles = 0u64;
        QueryProcessCycleTime(GetCurrentProcess(), &mut cycles);
        let mut m: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        m.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let held = if GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb) != 0 { m.WorkingSetSize as u64 } else { 0 };
        return (time, cycles, held);
    }
    #[cfg(not(windows))]
    (Duration::ZERO, 0, 0)
}

/// A thread that works beside the others: what it did that nothing named is counted under `what` as it ends.
struct Worker {
    what: std::cell::Cell<&'static str>,
    named: std::cell::Cell<u64>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        if !self.what.get().is_empty() {
            let (cycles, mut s) = (thread_time().saturating_sub(self.named.get()), SPENT.lock().unwrap());
            let e = s.entry(self.what.get()).or_default();
            (e.0, e.1) = (e.0 + cycles, e.1 + 1);
        }
    }
}

thread_local! {
    static WORKER: Worker = const { Worker { what: std::cell::Cell::new(""), named: std::cell::Cell::new(0) } };
}

/// This thread is a worker at `what` (`Worker`).
pub fn worker(what: &'static str) {
    WORKER.with(|w| w.what.set(what));
}

/// `cycles` more of this kind of work, `times` more times.
pub fn add(what: &'static str, cycles: u64, times: u64) {
    let _ = WORKER.try_with(|w| w.named.set(w.named.get() + cycles));
    let mut s = SPENT.lock().unwrap();
    let e = s.entry(what).or_default();
    (e.0, e.1) = (e.0 + cycles, e.1 + times);
}

/// Work done on this thread, counted under `what`.
pub fn spent<T>(what: &'static str, work: impl FnOnce() -> T) -> T {
    let before = thread_time();
    let out = work();
    add(what, thread_time().saturating_sub(before), 1);
    out
}

/// A thread's work counted when it ends, however it ends: the kind, and the thread's time when it began.
pub struct Counted(pub &'static str, pub u64);

impl Counted {
    pub fn begin(kind: &'static str) -> Counted {
        Counted(kind, thread_time())
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        add(self.0, thread_time().saturating_sub(self.1), 1);
    }
}

/// A thread that goes round and round: each turn's processor cycles counted under what the turn did.
#[derive(Default)]
pub struct Turns {
    last: Option<u64>,
}

impl Turns {
    /// This thread's cycles since the last call (or since its first), counted under `what`.
    pub fn turn(&mut self, what: &'static str) {
        let now = thread_time();
        if let Some(last) = self.last {
            add(what, now.saturating_sub(last), 1);
        }
        self.last = Some(now);
    }
}

/// What was counted since the last call, taken out: each kind's cycles and times.
pub fn take() -> BTreeMap<&'static str, (u64, u64)> {
    std::mem::take(&mut *SPENT.lock().unwrap())
}

/// One line for the log: each kind's share of one processor core over `over`, the largest first, those under a
/// hundredth of a percent left out; then all of the process (its `time` and `cycles` over that while) and its memory.
pub fn line(spent: &BTreeMap<&'static str, (u64, u64)>, over: Duration, time: Duration, cycles: u64, held: u64) -> String {
    let all = 100.0 * time.as_secs_f64() / over.as_secs_f64().max(0.001);
    let share = |c: u64| if cycles == 0 { 0.0 } else { all * c as f64 / cycles as f64 };
    let mut kinds: Vec<(&&str, &(u64, u64))> = spent.iter().filter(|(_, v)| share(v.0) >= 0.01).collect();
    kinds.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    let named: u64 = spent.values().map(|v| v.0).sum();
    let parts: Vec<String> = kinds.iter().map(|(k, (c, n))| format!("{k} {:.2}% ({n})", share(*c))).collect();
    format!("all {all:.2}% of one core ({}; other {:.2}%), {} MB held", parts.join(", "), share(cycles.saturating_sub(named)), held / 1_048_576)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_counted_by_name_and_said_as_a_share_of_a_core() {
        let before = thread_time();
        let mut x = 0u64;
        let done = spent("cost-test", || { (0..3_000_000u64).for_each(|i| x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(i))); x });
        assert!(done != 1);
        let mine = thread_time().saturating_sub(before);
        let (c, n) = take()["cost-test"];
        assert!(n == 1 && c <= mine, "{c} of {mine}");
        if cfg!(windows) {
            assert!(c > 1_000_000, "the thread's cycles are read: {c}");
            let (_, cycles, held) = process();
            assert!(cycles >= c && held > 1_000_000, "{cycles} {held}");
        }
        // a minute in which the process had 1.8 s of a core, 3 thousand million cycles a second
        let mut made = BTreeMap::new();
        made.insert("looks", (3_600_000_000u64, 1800u64));
        made.insert("searches", (900_000_000, 4));
        made.insert("nothing", (9_000, 1));
        let l = line(&made, Duration::from_secs(60), Duration::from_millis(1800), 5_400_000_000, 190 * 1_048_576);
        assert_eq!(l, "all 3.00% of one core (looks 2.00% (1800), searches 0.50% (4); other 0.50%), 190 MB held");
    }
}
