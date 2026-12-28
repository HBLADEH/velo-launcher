//! R1 in-memory catalog microbenchmark. Pass a new CSV path as the only argument.
//! Excludes disk discovery, UI, rendering, startup, old snapshot disposal and CSV I/O.
use std::fmt::Write as _;
use std::hint::black_box;
use std::io::Write;
use std::time::Instant;
use velo_slint::core::{
    catalog::Catalog,
    config::Config,
    data::{ApplicationLibrary, History},
    model::AppItem,
};

const NAMES: [&str; 10] = [
    "Visual Studio Code",
    "微信",
    "Photo Studio",
    "腾讯会议",
    "Terminal",
    "重庆银行",
    "Calendar",
    "文件管理器",
    "Music Player",
    "办公助手",
];
const QUERIES: [&str; 12] = [
    "code",
    "studio",
    "visual studio code 00000",
    "wx",
    "微信",
    "wemeet",
    "chongqing",
    "文件",
    "terminal",
    "topic7",
    "00042",
    "zznomatch",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("missing output CSV path")?;
    let mut output = std::fs::File::create_new(path)?;
    let mut csv = String::from("size,phase,round,query,elapsed_ns,count,result_ids\n");
    let now = "2026-12-20T12:00:00Z".parse()?;
    let history = History::default();
    let mut config = Config::default();
    config.max_results = 8;
    config.search.fuzzy = true;
    config.search.history_weight = 1.0;

    for size in [1_000, 10_000] {
        let apps: Vec<_> = (0..size)
            .map(|i| AppItem {
                id: format!("app{i:05}"),
                name: format!("{} {i:05}", NAMES[i % NAMES.len()]),
                path: format!(r"C:\Synthetic\App{i:05}.exe"),
                source: "StartMenu".into(),
                keywords: Some(vec![format!("topic{}", i % 17)]),
                ..AppItem::default()
            })
            .collect();
        let mut library = ApplicationLibrary::empty();
        library.pinned = Some(apps[..4].to_vec());
        let build = || Catalog::new(black_box(&apps), &library, &[]);
        for round in 1..=30 {
            let start = Instant::now();
            let first = black_box(build());
            let initial_ns = start.elapsed().as_nanos();
            let start = Instant::now();
            let replacement = black_box(build());
            let rebuild_ns = start.elapsed().as_nanos();
            // Keep the previous snapshot live throughout replacement construction.
            assert_eq!(black_box(&first).len(), size);
            assert_eq!(replacement.len(), size);
            writeln!(csv, "{size},initial,{round},,{initial_ns},{size},")?;
            writeln!(csv, "{size},rebuild,{round},,{rebuild_ns},{size},")?;
        }

        let catalog = build();
        let search = |query: &str| catalog.search(black_box(query), &config, &history, now);
        for query in QUERIES {
            black_box(search(query)?);
        }
        for round in 1..=100 {
            for query in QUERIES {
                let start = Instant::now();
                let hits = black_box(search(query)?);
                let elapsed_ns = start.elapsed().as_nanos();
                // Only synthetic strings without CSV delimiters enter these columns.
                let ids: Vec<_> = hits.iter().map(|r| r.item.id.as_str()).collect();
                writeln!(
                    csv,
                    "{size},query,{round},{query},{elapsed_ns},{},{}",
                    ids.len(),
                    ids.join("|")
                )?;
            }
        }
    }
    output.write_all(csv.as_bytes())?;
    Ok(())
}
