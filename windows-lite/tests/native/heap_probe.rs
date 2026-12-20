// Linked only into the diagnostic build. Counters are requested Rust bytes,
// not Windows working-set measurements. No allocation addresses or user data.
mod profile {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    struct Counter;
    #[global_allocator]
    static ALLOCATOR: Counter = Counter;
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static BIG: AtomicUsize = AtomicUsize::new(0);
    static MAX: AtomicUsize = AtomicUsize::new(0);
    static LARGE: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    static PRINTED: AtomicUsize = AtomicUsize::new(0);
    static TRACE: std::sync::Mutex<Vec<(usize, std::backtrace::Backtrace)>> =
        std::sync::Mutex::new(Vec::new());
    fn record(len: usize) {
        if let Some(item) = LARGE.get(COUNT.fetch_add(1, Relaxed)) {
            item.store(len, Relaxed);
        }
        if cfg!(trace_allocations) && len > 7_000_000
            && !len.is_power_of_two()
            && let Ok(mut traces) = TRACE.try_lock()
            && traces.len() < 6
            && !traces.iter().any(|(n, _)| *n == len)
        {
            traces.push((len, std::backtrace::Backtrace::force_capture()));
        }
    }

    unsafe impl GlobalAlloc for Counter {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let ptr = unsafe { System.alloc(layout) };
            if !ptr.is_null() {
                let len = layout.size();
                let n = LIVE.fetch_add(len, Relaxed) + len;
                MAX.fetch_max(n, Relaxed);
                if len >= 1 << 20 {
                    BIG.fetch_add(len, Relaxed);
                    record(len);
                }
            }
            ptr
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe {
                System.dealloc(ptr, layout);
            }
            LIVE.fetch_sub(layout.size(), Relaxed);
            if layout.size() >= 1 << 20 {
                BIG.fetch_sub(layout.size(), Relaxed);
            }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, len: usize) -> *mut u8 {
            let resized = unsafe { System.realloc(ptr, layout, len) };
            if !resized.is_null() {
                let old = layout.size();
                let prev = LIVE.fetch_add(len.wrapping_sub(old), Relaxed);
                MAX.fetch_max(prev - old + len, Relaxed);
                if old >= 1 << 20 {
                    BIG.fetch_sub(old, Relaxed);
                }
                if len >= 1 << 20 {
                    BIG.fetch_add(len, Relaxed);
                    record(len);
                }
            }
            resized
        }
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, info: *mut u8, size: u32) -> i32;
    }
    pub fn mark(stage: &str) {
        if let Ok(traces) = TRACE.try_lock()
            && stage == "live"
        {
            static LAST: AtomicUsize = AtomicUsize::new(0);
            let printed = LAST.swap(traces.len(), Relaxed);
            for (n, bt) in traces.iter().skip(printed) {
                eprintln!("ALLOCATION {n}");
                for line in bt.to_string().lines().take(24) {
                    if !line.trim_start().starts_with("at ") {
                        eprintln!("STACK {line}");
                    }
                }
            }
        }
        let end = COUNT.load(Relaxed).min(LARGE.len());
        let start = PRINTED.swap(end, Relaxed);
        if start < end {
            eprintln!(
                "PROFILE big sizes {:?}",
                LARGE[start..end]
                    .iter()
                    .map(|v| v.load(Relaxed))
                    .collect::<Vec<_>>()
            );
        }
        let mut data = [0u64; 11];
        let size = std::mem::size_of_val(&data) as u32;
        data[0] = size as u64;
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), data.as_mut_ptr().cast(), size) }
            == 0
        {
            return;
        }
        eprintln!(
            "PROFILE {stage} rust={} large={} peak={} commit={} ws={}",
            LIVE.load(Relaxed) / 1024,
            BIG.load(Relaxed) / 1024,
            MAX.load(Relaxed) / 1024,
            data[9] / 1024,
            data[2] / 1024
        );
    }
}
