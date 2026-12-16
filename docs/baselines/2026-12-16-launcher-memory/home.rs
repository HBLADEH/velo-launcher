use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::Instant,
};
use velo_slint::core::{
    catalog::Catalog,
    config::Config,
    data::{ApplicationLibrary, History, HistoryEntry},
    model::AppItem,
};
struct Counter;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static ALLOC: Counter = Counter;
fn add(n: usize) {
    let old = LIVE.fetch_add(n, Relaxed);
    PEAK.fetch_max(old + n, Relaxed);
}
// SAFETY: every block and layout is forwarded to the same system allocator.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            add(l.size())
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, n) };
        if !q.is_null() {
            LIVE.fetch_sub(l.size(), Relaxed);
            add(n)
        }
        q
    }
}
fn main() {
    let now = "2026-12-16T00:00:00Z".parse().unwrap();
    let config = Config::default();
    let names = [
        "文档编辑器",
        "Image Viewer",
        "重庆银行",
        "Calculator",
        "音乐播放器",
        "Code Editor",
        "画图",
        "Test App",
    ];
    let sources = [
        "Start Menu",
        "Manual",
        "Desktop",
        "Windows Apps",
        "Program Files",
    ];
    for n in [1000usize, 10000] {
        let items: Vec<_> = (0..n)
            .map(|i| AppItem {
                id: format!("{:032x}", i * 5381 % n),
                name: format!("{} {:03}", names[i % 8], i % 139),
                path: format!("C:/Synthetic/{i}/app.exe"),
                source: sources[i % 5].to_owned(),
                ..Default::default()
            })
            .collect();
        let mut library = ApplicationLibrary::empty();
        library.pinned = Some(items[..8].to_vec());
        for a in items.iter().skip(10).step_by(97) {
            library.frequent_dismissals.insert(a.id.clone(), 0);
        }
        let mem = LIVE.load(Relaxed);
        let t = Instant::now();
        let c = Catalog::new(&items, &library, &[]);
        let build = t.elapsed().as_nanos();
        let live = LIVE.load(Relaxed) - mem;
        println!("catalog,{n},0,0,{build},{live},-");
        for step in [0, 11] {
            let mut h = History::default();
            if step > 0 {
                for (i, x) in items.iter().enumerate().step_by(step) {
                    h.0.insert(
                        x.id.clone(),
                        HistoryEntry {
                            launch_count: (i % 19 + 1) as i64,
                            last_launch_time: format!("2026-12-{:02}T00:00:00Z", i % 15 + 1),
                            ..Default::default()
                        },
                    );
                }
            }
            for (k, limit) in [0, 1, 8, 12, 16, 32, 200, 16, 16, 16]
                .into_iter()
                .enumerate()
            {
                let home = c.home_with_frequent_limit(&h, now, limit).unwrap();
                assert_eq!(home.frequent.len(), limit);
                let ids = home
                    .frequent
                    .iter()
                    .map(|v| v.id.as_str())
                    .collect::<Vec<_>>()
                    .join("|");
                println!("order,{n},{step},{k},0,0,{ids}");
            }
            let qs = [
                "文档", "editor", "重庆", "cqy", "jsq", "viewer", "calc", "音乐", "tesx", "zzzzzzz",
            ];
            for i in 0..110 {
                let start = LIVE.load(Relaxed);
                PEAK.store(start, Relaxed);
                let t = Instant::now();
                let r = black_box(c.home_with_frequent_limit(&h, now, 16).unwrap());
                let ns = t.elapsed().as_nanos();
                let extra = PEAK.load(Relaxed) - start;
                assert_eq!(r.frequent.len(), 16);
                if i >= 10 {
                    println!("home,{n},{step},{i},{ns},{extra},-");
                }
                let start = LIVE.load(Relaxed);
                PEAK.store(start, Relaxed);
                let t = Instant::now();
                let hits = black_box(c.search(qs[i % 10], &config, &h, now).unwrap());
                let ns = t.elapsed().as_nanos();
                let extra = PEAK.load(Relaxed) - start;
                let ids = hits
                    .iter()
                    .map(|r| format!("{}@{:x}", r.item.id, r.score.to_bits()))
                    .collect::<Vec<_>>()
                    .join("|");
                if i >= 10 {
                    println!("query,{n},{step},{i},{ns},{extra},{ids}");
                }
            }
        }
    }
}
