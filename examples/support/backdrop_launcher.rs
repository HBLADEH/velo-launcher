//! Read-only search workload. No config lookup, filesystem enumeration or shell execution.
use super::{Demo, EventResult, KeyCode, LauncherItem, Options, PhysicalKey, Probe, Recall};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{rc::Rc, sync::Arc};
use velo_slint::core::{model::AppItem, normalize::normalize, search::Index};

const APPS: [(&str, &str); 16] = [
    ("代码编辑器 Code", "code"),
    ("文件管理器 Files", "folder"),
    ("终端 Terminal", "terminal"),
    ("云端笔记 Notes", "document"),
    ("计算器 Calculator", "calculator"),
    ("画廊 Photos", "image"),
    ("项目看板 Board", "board"),
    ("系统设置 Settings", "settings"),
    ("性能监视器 Monitor", "monitor"),
    ("下载中心 Downloads", "download"),
    ("开发工具箱 DevTools", "apps"),
    ("文档编辑器 Writer", "edit"),
    ("便签 Notebook", "document"),
    ("网络诊断 Network", "monitor"),
    ("搜索中心 Search", "search"),
    ("安全中心 Security", "shield"),
];

fn entry(app: &AppItem) -> LauncherItem {
    LauncherItem {
        id: app.id.as_str().into(),
        name: app.name.as_str().into(),
        subtitle: app.path.as_str().into(),
        icon_key: app.icon_path.as_str().into(),
        pinned: app.pinned,
        system: app.source == "System",
        ..Default::default()
    }
}

fn model(rows: impl Iterator<Item = LauncherItem>) -> ModelRc<LauncherItem> {
    Rc::new(VecModel::from(rows.collect::<Vec<_>>())).into()
}

pub(super) fn setup(ui: &Probe, options: Options) {
    let apps = (0..10_000)
        .map(|i| {
            let (name, icon) = APPS[i % APPS.len()];
            let name = if i < APPS.len() {
                name.to_owned()
            } else {
                format!("{name} {i:04}")
            };
            Arc::new(AppItem {
                id: format!("demo-{i}"),
                path: format!(r"C:\VeloFixture\{name}\app.exe"),
                name,
                pinned: i < 8,
                icon_path: icon.into(),
                source: if (24..36).contains(&i) {
                    "System"
                } else {
                    "Demo"
                }
                .into(),
                ..Default::default()
            })
        })
        .collect::<Vec<_>>();
    let demo = ui.global::<Demo>();
    demo.set_trace(options.trace);
    demo.set_pinned(model(apps[..8].iter().map(|a| entry(a))));
    demo.set_frequent(model(apps[8..24].iter().map(|a| entry(a))));
    demo.set_tools(model(apps[24..36].iter().map(|a| entry(a))));
    let index = Index::for_applications(apps, &Default::default());
    let weak = ui.as_weak();
    demo.on_edit(move |text| {
        let begin = super::timestamp();
        let Some(ui) = weak.upgrade() else { return };
        let demo = ui.global::<Demo>();
        let home = normalize(&text).is_empty();
        let hits = if home {
            Vec::new()
        } else {
            index.query(&text, 8, true, &Default::default(), 0.)
        };
        let rows = model(hits.iter().map(|hit| entry(&hit.item)));
        demo.set_home(home);
        demo.set_selected(rows.row_data(0).map(|r| r.id).unwrap_or_default());
        demo.set_cursor(if hits.is_empty() { -1 } else { 0 });
        demo.set_results(rows);
        if options.trace {
            demo.set_edit_marker(!demo.get_edit_marker());
            let end = super::timestamp();
            println!(
                "edit={begin} model={end} length={} rows={}",
                text.chars().count(),
                hits.len()
            );
        }
    });
    let weak = ui.as_weak();
    demo.on_drag(move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_drag();
        }
    });
    let weak = ui.as_weak();
    demo.on_toggle_theme(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_dark(!ui.get_dark());
            super::apply(&ui, options);
        }
    });
    demo.on_sample(|focused, opacity, scroll| {
        println!("input_focused={focused} opacity={opacity} scroll={scroll}");
    });
    ui.set_launcher(true);
}

pub(super) fn key(
    ui: &Probe,
    options: Options,
    recall: &Rc<Recall>,
    key: PhysicalKey,
) -> EventResult {
    let demo = ui.global::<Demo>();
    let PhysicalKey::Code(code) = key else {
        return EventResult::Propagate;
    };
    match code {
        KeyCode::F7 => recall.hide(ui, options, 350),
        KeyCode::F8 => recall.hide(ui, options, 80),
        KeyCode::F9 => {
            super::memory(ui);
            demo.set_sample_id(demo.get_sample_id() + 1);
        }
        KeyCode::F10 => demo.invoke_toggle_theme(),
        KeyCode::ArrowDown | KeyCode::ArrowUp if demo.get_results().row_count() > 0 => {
            let rows = demo.get_results();
            let delta = if code == KeyCode::ArrowDown { 1 } else { -1 };
            let i = (demo.get_cursor() + delta).clamp(0, rows.row_count() as i32 - 1);
            if let Some(row) = rows.row_data(i as usize) {
                demo.set_selected(row.id);
                demo.set_cursor(i);
            }
        }
        KeyCode::Escape if !demo.get_query().is_empty() => {
            demo.set_query("".into());
            demo.invoke_edit("".into());
        }
        KeyCode::Escape => {
            let _ = slint::quit_event_loop();
        }
        _ => return EventResult::Propagate,
    }
    EventResult::PreventDefault
}
