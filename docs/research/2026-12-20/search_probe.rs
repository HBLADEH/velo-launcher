//! Synthetic, offline search probe for the competitive review. No app launches or disk data.
use chrono::DateTime;
use velo_slint::core::{
    catalog::Catalog,
    config::Config,
    data::{ApplicationLibrary, History},
    model::AppItem,
    search_aliases::SearchAliases,
};

const CASES: &[(&str, &str, &str)] = &[
    ("常规", "wx", "微信"),
    ("常规", "txhy", "腾讯会议"),
    ("常规", "qqyy", "QQ音乐"),
    ("常规", "wyyyy", "网易云音乐"),
    ("常规", "cqyh", "重庆银行"),
    ("常规", "cjzq", "长江证券"),
    ("常规", "code", "Visual Studio Code"),
    ("常规", "stema", "Steam"),
    ("短词竞争", "dy", "抖音"),
    ("短词竞争", "st", "Steam"),
    ("短词竞争", "jy", "剪映"),
    ("短词竞争", "yy", "网易云音乐"),
    ("短词竞争", "hy", "腾讯会议"),
    ("短词竞争", "qq", "QQ音乐"),
    ("短词竞争", "vs", "Visual Studio Code"),
    ("短词竞争", "obs", "OBS Studio"),
    ("混输与读音", "wyyyinyue", "网易云音乐"),
    ("混输与读音", "txhuiyi", "腾讯会议"),
    ("混输与读音", "weix", "微信"),
    ("混输与读音", "wangyi云", "网易云音乐"),
    ("混输与读音", "zhonghang", "中国银行"),
    ("混输与读音", "zhongguoyinhang", "中国银行"),
    ("混输与读音", "chongfu", "重复文件清理"),
    ("混输与读音", "changcheng", "长城证券"),
    ("非标准写法", "ow", "Overwatch"),
    ("非标准写法", "owerwachi", "Overwatch"),
    ("非标准写法", "swxf", "Overwatch"),
    ("非标准写法", "ps", "Adobe Photoshop"),
    ("非标准写法", "pr", "Adobe Premiere Pro"),
    ("非标准写法", "vsc", "Visual Studio Code"),
    ("非标准写法", "wemeet", "腾讯会议"),
    ("非标准写法", "wecaht", "WeChat"),
];

fn main() {
    let mut names: Vec<_> = CASES.iter().map(|case| case.2).collect();
    names.extend([
        "dymail",
        "Steam Support Center",
        "SteamVR",
        "Stardew Valley",
        "微信开发者工具",
        "企业微信",
        "腾讯文档",
        "金影",
        "剪映专业版",
        "YY语音",
        "音乐",
        "酷狗音乐",
        "会议助手",
        "QQ",
        "QQ浏览器",
        "QQ影音",
        "Visual Studio 2022",
        "VS Installer",
        "Obsidian",
        "OBS Virtual Camera",
        "PowerShell",
        "Process Explorer",
        "Everything",
        "Windows Terminal",
        "酷我音乐",
        "飞书",
        "钉钉",
        "Edge",
        "网银助手",
        "OneDrive",
        "WPS Office",
        "网易有道词典",
        "中国建设银行",
        "中国工商银行",
        "Google Chrome",
    ]);
    names.sort_unstable();
    names.dedup();
    let apps: Vec<_> = names
        .iter()
        .map(|name| AppItem {
            id: name.to_string(),
            name: name.to_string(),
            source: "Start Menu".into(),
            ..AppItem::default()
        })
        .collect();
    let config = Config::default();
    let now = DateTime::UNIX_EPOCH;
    let catalog = Catalog::new(&apps, &ApplicationLibrary::empty(), &[]);
    eprintln!(
        "{} apps, {} queries, top {}",
        apps.len(),
        CASES.len(),
        config.max_results
    );
    println!("category,query,target,first,second,third,cold_rank,after_1,after_3");
    for &(category, query, target) in CASES {
        let mut history = History::default();
        let search = |h: &History| catalog.search(query, &config, h, now).unwrap();
        let cold = search(&history);
        let name = |i: usize| cold.get(i).map_or("", |row| row.item.name.as_str());
        let rank = |h: &History| {
            search(h)
                .iter()
                .position(|row| row.item.name == target)
                .map_or(0, |i| i + 1)
        };
        let initial = rank(&history);
        print!(
            "{category},{query},{target},{},{},{},{initial}",
            name(0),
            name(1),
            name(2)
        );
        // A missing target cannot be selected. Do not train on impossible clicks.
        if initial == 0 {
            println!(",NA,NA");
            continue;
        }
        for count in 1..=3 {
            history = history.record(target, query, now.fixed_offset()).unwrap();
            if count == 1 || count == 3 {
                print!(",{}", rank(&history));
            }
        }
        println!();
    }

    // Separate check of the existing manual repair path, with no usage history.
    for (target, alias) in [
        ("Overwatch", "swxf"),
        ("Adobe Photoshop", "ps"),
        ("腾讯会议", "txhuiyi"),
    ] {
        let mut library = ApplicationLibrary::empty();
        let mut aliases = SearchAliases::default();
        aliases.by_id.insert(target.into(), vec![alias.into()]);
        aliases.write(&mut library).unwrap();
        let results = Catalog::new(&apps, &library, &[])
            .search(alias, &config, &History::default(), now)
            .unwrap();
        assert_eq!(results[0].item.name, target);
        eprintln!("manual alias {alias} -> {target} ranked first");
    }
}
