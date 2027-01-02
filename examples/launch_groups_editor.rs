//! Synthetic component check and screenshots; never launches applications or
//! opens a real data directory. Pointer dispatch is not physical drag evidence.
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, mpsc::sync_channel};
use std::time::Duration;

use image::ImageEncoder;
use slint::platform::Key;
use slint::{ComponentHandle, Model, VecModel};
use velo_slint::core::{
    catalog::Catalog,
    config::Config,
    data::{ApplicationLibrary, History, IndexCache},
    launch_groups::{Collection, Group, Member},
    model::{AppItem, identity},
    service::Snapshot,
};
use velo_slint::platform;

slint::include_modules!();
#[path = "../src/confirmations.rs"]
mod confirmations;
#[path = "../src/group_editor.rs"]
mod group_editor;
#[path = "launch_groups_editor/layout.rs"]
mod layout;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("provide a fresh output directory")?,
    );
    std::fs::create_dir(&directory)?;
    let renderer = if cfg!(feature = "renderer-software") {
        "software"
    } else {
        "femtovg"
    };
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(renderer.into())
        .select()?;
    let app = AppWindow::new()?;
    app.set_viewport_height(660.0);
    app.set_reduce_motion(true);
    app.set_presented(true);
    app.set_business_enabled(true);
    // Read only Windows' own executable icons on a background STA. No fixture
    // application is launched; these pixels make the library rows inspectable.
    let windows = PathBuf::from(std::env::var_os("WINDIR").ok_or("WINDIR unavailable")?);
    let icon_pixels = std::thread::spawn(
        move || -> velo_slint::core::Result<Vec<velo_slint::core::icons::Pixels>> {
            let apartment = platform::windows::shell::Apartment::new()?;
            ["explorer.exe", "regedit.exe", r"System32\taskmgr.exe"]
                .into_iter()
                .map(|name| {
                    let path = windows.join(name).to_string_lossy().into_owned();
                    platform::windows::icons::extract(
                        &apartment,
                        &AppItem {
                            path: path.clone(),
                            exec_path: path,
                            ..AppItem::default()
                        },
                    )
                })
                .collect()
        },
    )
    .join()
    .map_err(|_| "icon worker panicked")??;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let capture = commands.clone();
    let accepting = Rc::new(Cell::new(false));
    let accepted = accepting.clone();
    let delayed = RefCell::new(None);
    let command_start = Cell::new(0);
    let confirmations = confirmations::Controller::connect(&app);
    let editor = group_editor::Controller::connect(
        &app,
        confirmations,
        AppWindow::get_presented,
        move |command| {
            capture.borrow_mut().push(command);
            accepted.get()
        },
    );
    let applications: Vec<_> = ["游戏软件", "语音软件", "加速器软件"]
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            let path = format!(r"C:\SyntheticApps\app{index}.exe");
            AppItem {
                id: identity(&path, ""),
                name: name.into(),
                path: path.clone(),
                exec_path: path,
                ..AppItem::default()
            }
        })
        .collect();
    let library = ApplicationLibrary::empty();
    let existing = Group {
        id: "group:synthetic".into(),
        name: "日常工作".into(),
        aliases: vec!["开黑".into()],
        members: applications[..2]
            .iter()
            .map(Member::from_app)
            .collect::<Result<_, _>>()?,
        ..Group::default()
    };
    let group_id = existing.id.clone();
    let mut collection = Collection::default().with_group(existing.clone())?;
    let mut large = existing.clone();
    large.id = "group:large".into();
    large.name = "开发环境".into();
    large.aliases.clear();
    large.members = (0..20)
        .map(|index| {
            let path = format!(r"C:\SyntheticApps\tool{index}.exe");
            Member {
                app_id: identity(&path, ""),
                display_name: format!("开发工具 {:02}", index + 1),
                ..Default::default()
            }
        })
        .collect();
    collection = collection.with_group(large)?;
    let mut meeting = existing;
    meeting.id = "group:meeting".into();
    meeting.name = "在线会议".into();
    meeting.aliases.clear();
    meeting.members.push(Member::from_app(&applications[2])?);
    collection = collection.with_group(meeting)?;
    let weak_app = app.as_weak();
    app.on_item_pin_toggled(move |id| {
        assert_eq!(id, group_id);
        let app = weak_app.unwrap();
        let groups = app.get_group_items();
        let mut row = groups.row_data(0).unwrap();
        assert_eq!(row.id, id);
        row.pinned = !row.pinned;
        groups.set_row_data(0, row);
    });
    editor.snapshot(Arc::new(Snapshot {
        catalog: Arc::new(Catalog::new(&applications, &library, &[])),
        config: Arc::new(Config::default()),
        history: Arc::new(History::default()),
        cache: Arc::new(IndexCache::default()),
        library: Arc::new(library),
        groups: Arc::new(collection),
        groups_available: true,
        enabled_workspace: None,
    }));
    app.invoke_show_groups(true);
    let layout_only = std::env::args().nth(2).as_deref() == Some("--wl07");
    if layout_only {
        accepting.set(true);
    } else {
        app.invoke_group_new();
    }
    let (sender, receiver) = sync_channel::<(String, u32, u32, Vec<u8>)>(2);
    let writer = std::thread::spawn(move || -> std::io::Result<()> {
        for (name, width, height, bytes) in receiver {
            image::codecs::png::PngEncoder::new(std::fs::File::create(directory.join(name))?)
                .write_image(&bytes, width, height, image::ExtendedColorType::Rgba8)
                .map_err(std::io::Error::other)?;
        }
        Ok(())
    });
    let stage = Rc::new(Cell::new(if layout_only { 25 } else { 0 }));
    let tile_clicks = Rc::new(Cell::new(0));
    let clicks = tile_clicks.clone();
    app.on_item_chosen(move |_| clicks.set(clicks.get() + 1));
    let menu_requests = Rc::new(Cell::new(0));
    let requested = menu_requests.clone();
    app.on_group_menu(move |id, x, y, keyboard| {
        assert_eq!(id, "group:synthetic");
        assert!(keyboard && x > 0. && y > 0.);
        requested.set(requested.get() + 1);
    });
    let resize_attempts = Cell::new(0);
    let step = stage.clone();
    let weak = app.as_weak();
    let timer = slint::Timer::default();
    let step_commands = commands.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(250),
        move || {
            let Some(app) = weak.upgrade() else {
                return;
            };
            // Match lifecycle::update_layout. A synthetic scale override can differ
            // from the native monitor DPI when Winit applies new constraints.
            let scale = app.window().scale_factor();
            let expected = slint::PhysicalSize::new(
                (app.get_viewport_width() * scale).round() as u32,
                (app.get_viewport_height() * scale).round() as u32,
            );
            if app.window().size() != expected {
                assert!(resize_attempts.get() < 8, "expected {expected:?}, got {:?}", app.window().size());
                resize_attempts.set(resize_attempts.get() + 1);
                app.window().set_size(expected);
                return;
            }
            resize_attempts.set(0);
            use slint::platform::{PointerEventButton, WindowEvent};
            let click = |x, y| {
                let position = slint::LogicalPosition::new(x, y);
                app.window().dispatch_event(WindowEvent::PointerPressed {
                    position,
                    button: PointerEventButton::Left,
                });
                app.window().dispatch_event(WindowEvent::PointerReleased {
                    position,
                    button: PointerEventButton::Left,
                });
            };
            let capture = |name: &str| {
                let pixels = app.window().take_snapshot().expect("component screenshot");
                // Let the bounded PNG writer catch up between consecutive probe frames.
                sender
                    .send((
                        name.into(),
                        pixels.width(),
                        pixels.height(),
                        pixels.as_bytes().to_vec(),
                    ))
                    .expect("bounded screenshot writer");
            };
            let press = |text: slint::SharedString| {
                app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                app.window().dispatch_event(WindowEvent::KeyReleased { text });
            };
            let fill_icons = |items: slint::ModelRc<LauncherItem>| {
                for (index, mut item) in items.iter().enumerate() {
                    let pixels = &icon_pixels[index % icon_pixels.len()];
                    item.icon = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        &pixels.rgba, pixels.width, pixels.height));
                    items.set_row_data(index, item);
                }
            };
            let half_width = app.get_viewport_width() / 2.0;
            let source_y = |row: usize| 228.0 + row as f32 * 48.0;
            match step.get() {
                0 => {
                    assert!(app.get_group_name().is_empty() && app.get_group_aliases().is_empty());
                    assert_eq!(app.get_group_members().row_count(), 0);
                    assert_eq!(app.get_group_sources().row_count(), 3);
                    capture("light-empty.png");
                    press(Key::DownArrow.into());
                    press(Key::Return.into());
                    assert_eq!(app.get_group_members().row_count(), 1);
                    press(Key::Return.into());
                    assert_eq!(app.get_group_members().row_count(), 0);
                    click(half_width - 34.0, source_y(0));
                    assert_eq!(app.get_group_members().row_count(), 1);
                }
                1 => {
                    capture("light-one-member.png");
                    app.set_group_name("手动名称".into());
                    app.set_group_aliases("联机，好友".into());
                    app.invoke_group_remove(app.get_group_members().row_data(0).unwrap().id);
                    assert_eq!(app.get_group_members().row_count(), 0);
                    assert!(app.get_group_notice().is_empty());
                    app.set_group_filter("没有匹配项".into());
                }
                2 => {
                    assert_eq!(app.get_group_sources().row_count(), 0);
                    assert_eq!(app.get_group_members().row_count(), 0);
                    assert!(step_commands.borrow().is_empty());
                    capture("light-empty-no-match.png");
                    app.set_group_filter("".into());
                }
                3 => {
                    let sources = app.get_group_sources();
                    for (index, pixels) in icon_pixels.iter().enumerate() {
                        let mut row = sources.row_data(index).unwrap();
                        row.icon = slint::Image::from_rgba8(slint::SharedPixelBuffer::<
                            slint::Rgba8Pixel,
                        >::clone_from_slice(
                            &pixels.rgba,
                            pixels.width,
                            pixels.height,
                        ));
                        sources.set_row_data(index, row);
                        assert!(app.invoke_icon_visible(5, index as i32));
                    }
                    let first_id = sources.row_data(0).unwrap().id;
                    app.invoke_group_add(first_id.clone());
                    app.invoke_group_add(first_id);
                    assert_eq!(app.get_group_members().row_count(), 1);
                    click(app.get_viewport_width() - 192.0, 583.0);
                    click(app.get_viewport_width() - 78.0, 583.0);
                    assert!(app.get_group_notice().contains("已经在组合中"));
                    assert!(step_commands.borrow().is_empty());
                    let start = slint::LogicalPosition::new(60.0, source_y(1));
                    let end = slint::LogicalPosition::new(half_width + 92.0, source_y(1));
                    app.window().dispatch_event(WindowEvent::PointerPressed {
                        position: start,
                        button: PointerEventButton::Left,
                    });
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: end });
                    app.window().dispatch_event(WindowEvent::PointerReleased {
                        position: end,
                        button: PointerEventButton::Left,
                    });
                    assert_eq!(
                        app.get_group_members().row_count(),
                        2,
                        "dragging a source row into members must add exactly one item"
                    );
                    click(half_width - 34.0, source_y(2));
                    assert_eq!(
                        app.get_group_members().row_count(),
                        3,
                        "the centered add icon must remain clickable"
                    );
                    let members = app.get_group_members();
                    let first = members.row_data(0).unwrap();
                    assert!(first.admin_supported && !first.launch_as_admin);
                    let selected = app.get_group_selected();
                    for (index, mut row) in selected.iter().enumerate() {
                        row.icon = sources.iter().find(|source| source.id == row.id).unwrap().icon;
                        selected.set_row_data(index, row);
                    }
                    capture("light-picked.png");
                    click(app.get_viewport_width() - 85.0, 625.0);
                    // Both actions must reject a whitespace-only name.
                    app.set_group_name("   ".into());
                    click(app.get_viewport_width() - 190.0, 625.0);
                    click(app.get_viewport_width() - 76.0, 625.0);
                    assert!(step_commands.borrow().is_empty());
                    assert!(app.get_group_notice().is_empty());
                    app.set_group_name("手动名称".into());
                    click(half_width + 268.0, 400.0);
                    click(half_width - 65.0, 472.0);
                    assert!(members.row_data(0).unwrap().launch_as_admin);
                    assert_eq!(app.get_group_name(), "手动名称");
                    assert_eq!(app.get_group_aliases(), "联机，好友");
                    // A manually entered name must still respect existing aliases.
                    app.set_group_name("开黑".into());
                    app.invoke_group_save();
                    assert!(app.get_group_notice().contains("重复"));
                    assert!(step_commands.borrow().is_empty());
                    app.set_group_name("手动名称".into());
                    click(75.0, 625.0);
                    assert!(app.invoke_icon_visible(5, 0));
                    assert!(app.get_group_sources().row_data(0).unwrap().checked);
                    click(app.get_viewport_width() - 85.0, 625.0);
                    assert_eq!(app.get_group_aliases(), "联机，好友");
                    assert!(app.get_group_members().row_data(0).unwrap().launch_as_admin);
                    click(app.get_viewport_width() - 76.0, 625.0);
                    let commands = step_commands.borrow();
                    let Some(group_editor::Command::Save(request_id, group, _)) = commands.last()
                    else {
                        panic!("save must submit the drag draft");
                    };
                    assert_ne!(*request_id, 0);
                    assert_eq!(group.name, "手动名称");
                    assert_eq!(group.aliases, ["联机", "好友"]);
                    assert_eq!(group.members.len(), 3);
                    assert!(group.members[0].launch_as_admin);
                    assert!(!group.members[1].launch_as_admin);
                    // This synthetic submitter rejected the save synchronously.
                    editor.saved(
                        *request_id,
                        Ok(velo_slint::core::service::GroupSave::RefreshFailed),
                    );
                    app.set_group_notice("已从应用库添加三个应用 · 相同应用只保留一份".into());
                }
                4 => capture("light-editor.png"),
                5 => app.set_dark_theme(true),
                6 => capture("dark-editor.png"),
                7 => {
                    app.invoke_group_close();
                    assert!(app.get_confirmation_open());
                    app.invoke_confirmation_answered(false);
                    assert_eq!(app.get_group_mode(), 1);
                    app.invoke_group_close();
                    app.invoke_confirmation_answered(true);
                    assert_eq!(app.get_group_mode(), 0);
                    app.invoke_group_edit("group:synthetic".into());
                    assert_eq!(app.get_group_name(), "日常工作");
                    assert_eq!(app.get_group_aliases(), "开黑");
                    assert_eq!(app.get_group_members().row_count(), 2);
                    app.invoke_group_close();
                    assert_eq!(app.get_group_mode(), 0);
                    editor.deleted(false);
                    editor.detection_ready(
                        velo_slint::core::launch_groups::Draft::default().ticket(),
                        Ok(r"C:\SyntheticApps\app0.exe".into()),
                    );
                    editor.report(velo_slint::core::group_run::Report {
                        calls:Default::default(),
                        run_id: 1,
                        group_id: "group:synthetic".into(),
                        name: "开黑".into(),
                        whole_group: true,
                        dispatched: true, done: true,
                        history_saved: true,
                        entries: applications
                            .iter()
                            .enumerate()
                            .map(|(index, item)| velo_slint::core::group_run::Entry {
                                layout: None,
                                id: velo_slint::core::group_run::EntryId::App(item.id.clone()),
                                name: item.name.clone(),
                                state: if index == 1 {
                                    velo_slint::core::group_run::State::AlreadyRunning
                                } else {
                                    velo_slint::core::group_run::State::Submitted
                                },
                                message: "",
                            })
                            .collect(),
                    });
                    app.set_group_mode(2);
                    app.set_group_notice("合成结果示例，未启动任何应用".into());
                }
                8 => {
                    fill_icons(app.get_group_activity().row_data(0).unwrap().apps);
                    capture("dark-results.png");
                    let results = app.get_group_results();
                    assert!(results.row_data(0).unwrap().switch_run.is_empty());
                    let row = results.row_data(1).unwrap();
                    assert_eq!(row.switch_run, "1");
                    let count = step_commands.borrow().len();
                    app.invoke_group_activate("0".into(), row.switch_group.clone(), row.id.clone());
                    app.invoke_group_activate(
                        row.switch_run.clone(),
                        "group:other".into(),
                        row.id.clone(),
                    );
                    app.invoke_group_activate(
                        row.switch_run.clone(),
                        row.switch_group.clone(),
                        results.row_data(0).unwrap().id,
                    );
                    assert_eq!(step_commands.borrow().len(), count);
                    app.invoke_group_activate(row.switch_run, row.switch_group, row.id);
                    assert_eq!(step_commands.borrow().len(), count + 1);
                    assert_eq!(
                        app.get_group_results().row_data(1).unwrap().status,
                        row.status
                    );
                }
                9 => app.set_group_mode(0),
                10 => {
                    for card in app.get_group_items().iter() {
                        fill_icons(card.apps);
                    }
                    app.set_group_notice("".into());
                    click(140.0, 195.0);
                    assert!(app.get_group_items().row_data(0).unwrap().pinned);
                    assert_eq!(app.get_group_mode(), 0);
                    capture("dark-pinned.png");
                    click(778.0, 207.0);
                    assert_eq!(menu_requests.get(),1);
                    assert!(app.get_groups_open());
                }
                11 => {
                    let previous_presentation = editor.presentation();
                    editor.interaction_left();
                    assert_ne!(editor.presentation(), previous_presentation);
                    app.invoke_show_groups(false);
                    let first = &applications[0].id;
                    let second = &applications[1].id;
                    assert!(editor.can_begin_from_result(first).is_ok());
                    editor.begin_from_result(first).unwrap();
                    assert!(editor.edit_current_draft(true).is_err());
                    editor.toggle_picked(second).unwrap();
                    editor.edit_current_draft(true).unwrap();
                    assert!(app.get_group_can_return_to_picking());
                    assert!(app.get_group_name().is_empty() && app.get_group_aliases().is_empty());
                    let members = app.get_group_members().iter().collect::<Vec<_>>();
                    assert_eq!(members.len(), 2);
                    app.set_group_name("剪辑工作台".into());
                    app.set_group_aliases("后期".into());
                    editor.return_to_picking().unwrap();
                    editor.edit_current_draft(true).unwrap();
                    assert!(app.get_group_can_return_to_picking());
                    assert_eq!(app.get_group_name(), "剪辑工作台");
                    assert_eq!(app.get_group_aliases(), "后期");
                    assert_eq!(app.get_group_members().iter().collect::<Vec<_>>(), members);
                    editor.return_to_picking().unwrap();
                    editor.request_discard_picking(|| {});
                    assert!(app.get_confirmation_open());
                    app.invoke_confirmation_answered(true);
                    assert!(editor.with_members(|members| members.is_empty()));
                }
                12 => {
                    // Exercise both the interactive rows and the gaps over home tiles.
                    let columns = app.get_grid_columns();
                    app.set_pinned_items(
                        Rc::new(VecModel::from(
                            (0..=columns * 3)
                                .map(|index| LauncherItem {
                                    id: format!("synthetic-tile-{index}").into(),
                                    name: "Synthetic home tile".into(),
                                    ..LauncherItem::default()
                                })
                                .collect::<Vec<_>>(),
                        ))
                        .into(),
                    );
                    app.set_is_home(true);
                    app.invoke_show_groups(true);
                    app.invoke_group_new();
                    assert!(app.get_groups_open() && app.get_group_mode() == 1);
                }
                13 | 14 => {
                    let top = app.invoke_menu_item_bounds(0, 0);
                    let bottom = app.invoke_menu_item_bounds(0, app.get_grid_columns() * 3);
                    if step.get() == 13 {
                        capture("dark-empty.png");
                    }
                    click(top.x + 12.0, top.y + 12.0);
                    click(bottom.x + 12.0, bottom.y + bottom.height - 8.0);
                    if step.get() == 13 {
                        assert_eq!(tile_clicks.get(), 0, "editor must block home tiles");
                        // The new whole-row hit target can change the draft here.
                        let changed = app.get_group_members().row_count() != 0;
                        app.invoke_group_close();
                        assert_eq!(app.get_confirmation_open(), changed);
                        if changed {
                            app.invoke_confirmation_answered(true);
                        }
                        app.invoke_group_close();
                        assert!(!app.get_groups_open());
                    } else {
                        assert_eq!(
                            tile_clicks.get(),
                            2,
                            "both underlying tiles must be clickable once the panel closes"
                        );
                    }
                }
                15 => {
                    app.invoke_show_groups(true);
                    app.set_group_notice("".into());
                    assert_eq!(app.get_group_mode(), 0);
                    assert!(!app.invoke_group_icon_visible(false, 1, 2));
                    click(550.0, 348.0);
                    assert!(app.invoke_group_icon_visible(false, 1, 19));
                    capture("dark-expanded.png");
                    press(" ".into());
                    assert!(!app.invoke_group_icon_visible(false, 1, 19));
                    app.set_viewport_width(640.0);
                    app.set_viewport_height(540.0);
                    app.set_dark_theme(false);
                }
                16 => {
                    // Re-establish the list focus after the native resize, as the
                    // launcher does when presenting the compact viewport.
                    app.invoke_focus_input();
                    capture("light-compact.png");
                    press(" ".into());
                    press(Key::PageDown.into());
                    let visible: Vec<_> = (0..20).filter(|&i| app.invoke_group_icon_visible(false, 1, i)).collect();
                    assert!(visible.contains(&19), "compact list visible members {visible:?}");
                    capture("light-expanded-bottom.png");
                    press(" ".into());
                    let cards = app.get_group_items();
                    let mut many: Vec<_> = cards.iter().collect();
                    for index in 3..50 {
                        let mut card = cards.row_data(0).unwrap();
                        card.id = format!("group:{index}").into();
                        card.name = format!("工作环境 {index}").into();
                        many.push(card);
                    }
                    app.set_group_items(Rc::new(VecModel::from(many)).into());
                }
                17 => {
                    press(Key::PageDown.into());
                    let before = step_commands.borrow().len();
                    press(Key::Return.into());
                    assert_eq!(step_commands.borrow().len(), before, "offscreen launch requires re-selection");
                    for _ in 0..49 { press(Key::DownArrow.into()); }
                    assert!(app.invoke_group_icon_visible(false, 49, 0));
                    assert!(!app.invoke_group_icon_visible(false, 0, 0));
                    capture("light-last-group.png");
                    press(Key::Return.into());
                    assert!(matches!(step_commands.borrow().last(), Some(group_editor::Command::Run { id, .. }) if id == "group:49"));
                    app.set_viewport_width(840.0);
                    app.set_viewport_height(660.0);
                    app.set_dark_theme(true);
                    app.set_group_notice("".into());
                    use velo_slint::core::group_run::{Entry, Report, State};
                    for run_id in 2..=22 {
                        let mut report = Report {
                            calls:Default::default(),
                            run_id, group_id: "group:synthetic".into(),
                            name: if run_id == 22 { "日常工作" } else { "在线会议" }.into(),
                            whole_group: true, dispatched: false, done: false, history_saved: true,
                            entries: applications[..2].iter().map(|item| Entry {
                                layout: None,
                                id: velo_slint::core::group_run::EntryId::App(item.id.clone()), name: item.name.clone(), state: State::Checking, message: "",
                            }).collect(),
                        };
                        editor.report(report.clone());
                        report.dispatched = true;
                        report.done = true;
                        report.entries[0].state = State::AlreadyRunning;
                        report.entries[1].state = if run_id == 22 {State::Failed} else {State::Submitted};
                        editor.report(report.clone());
                        report.done = false;
                        editor.report(report);
                    }
                    let history = app.get_group_activity();
                    assert_eq!(history.row_count(), 20);
                    assert_eq!(history.row_data(19).unwrap().run_id, "3");
                    assert_eq!(history.row_data(0).unwrap().summary, "1 项失败");
                    assert!(!app.get_group_run_busy());
                    assert_eq!(app.get_group_mode(), 0);
                    for row in history.iter() { fill_icons(row.apps); }
                    app.invoke_focus_input();
                    press(Key::RightArrow.into());
                    assert_eq!(app.get_group_mode(), 2);
                }
                18 => {
                    capture("dark-activity.png");
                    let before=step_commands.borrow().len();
                    app.invoke_group_retry("21".into(),"".into());
                    assert_eq!(step_commands.borrow().len(),before);
                    app.invoke_group_retry("22".into(),"".into());
                    assert!(matches!(step_commands.borrow().last(), Some(group_editor::Command::Run {retry:Some(retry), ..}) if retry.only.len()==1 && retry.only[0].app_id()==Some(&applications[1].id)));
                    app.set_group_notice("".into());
                    press(Key::DownArrow.into());
                    press(Key::Return.into());
                    assert!(app.invoke_group_icon_visible(true, 1, 0));
                    app.invoke_show_groups(false);
                    app.invoke_show_groups(true);
                    assert_eq!(app.get_group_mode(), 0);
                }
                19 => {
                    use velo_slint::core::launch_groups::Target;
                    use velo_slint::core::group_run::{Entry,Report,State};
                    let base=Group{id:"group:office".into(),name:"基础办公".into(),
                        members:applications[..2].iter().map(|a|Member::from_app(a).unwrap()).collect(),..Group::default()};
                    let root=Group{id:"group:dev".into(),name:"开发验收".into(),members:vec![
                        Member{target:Target::SubGroup{group_id:base.id.clone()},..Member::default()},
                        Member::from_app(&applications[0]).unwrap(),Member::from_app(&applications[2]).unwrap(),
                        Member{target:Target::Folder{member_id:"f".into(),path:"D:/missing".into()},display_name:"测试目录".into(),..Member::default()},
                        Member{target:Target::Url{member_id:"u".into(),url:"https://example.org/".into()},display_name:"测试网页".into(),..Member::default()},
                    ],..Group::default()};
                    let groups=Collection::default().with_group(base).unwrap().with_group(root.clone()).unwrap();
                    let plan=groups.plan(&root.id).unwrap();
                    let library=ApplicationLibrary::empty();
                    editor.snapshot(Arc::new(Snapshot{
                        catalog:Arc::new(Catalog::new(&applications,&library,&[])),
                        config:Arc::default(),history:Arc::default(),cache:Arc::default(),
                        library:Arc::new(library),groups:Arc::new(groups),groups_available:true,enabled_workspace:None,
                    }));
                    let states=[State::Submitted,State::AlreadyRunning,State::Submitted,State::Failed,State::Submitted];
                    let messages=["","","","目录不存在或不是本地普通目录，请检查后重试","已请求打开网页"];
                    let entries=plan.iter().enumerate().map(|(i,leaf)|Entry{
                        layout:None,
                        id:leaf.entry_id(),name:leaf.member.display_name.clone(),state:states[i],message:messages[i],
                    }).collect();
                    editor.report(Report{run_id:23,group_id:root.id,name:root.name,entries,dispatched:true,done:true,whole_group:true,history_saved:true,calls:Default::default()});
                    app.set_group_mode(2);
                    app.set_group_notice("合成报告，未派发任何目标".into());
                }
                20 => {
                    capture("mixed-report.png");
                    let results=app.get_group_results();
                    assert_eq!(results.row_count(),5);
                    assert_eq!(results.row_data(1).unwrap().name,applications[1].name.as_str());
                    assert_eq!(results.row_data(3).unwrap().member_kind,"目录");
                    assert_eq!(results.row_data(4).unwrap().member_kind,"网页");
                    assert_eq!(results.row_data(1).unwrap().switch_run,"23");
                    assert!(results.row_data(4).unwrap().switch_run.is_empty());
                    let folder=results.row_data(3).unwrap();
                    app.invoke_group_retry("23".into(),folder.retry_token.clone());
                    assert!(matches!(step_commands.borrow().last(),Some(group_editor::Command::Run{retry:Some(r),..}) if r.only.len()==1 && r.only[0].token()==folder.retry_token.as_str()));
                }
                21 => {
                    app.set_dark_theme(false);
                    app.set_group_mode(0);
                    app.invoke_group_new();
                    let ui=app.global::<GroupTargets>();
                    click(123.0,94.0);
                    assert!(ui.get_groups_tab());
                    press(Key::DownArrow.into());
                    press(Key::Return.into());
                    assert_eq!(ui.get_count(),2);
                    click(54.0,94.0);
                    app.invoke_group_add(applications[2].id.as_str().into());
                    click(221.0,94.0);
                    assert!(ui.get_active() && !ui.get_web());
                    ui.set_value(r"D:\项目 目录".into());
                    press(Key::Escape.into());
                    assert!(!ui.get_active() && app.get_group_members().row_count()==2);
                    app.on_import_native_requested({
                        let weak=app.as_weak();
                        move |_| weak.unwrap().set_native_dialog_active(true)
                    });
                    ui.invoke_open(false,-1);
                    ui.invoke_browse();
                    app.set_native_dialog_active(false);
                    app.invoke_group_picker_cancelled();
                    ui.invoke_cancel();
                    ui.invoke_open(false,-1);
                    ui.invoke_selected(r"D:\旧回执".into());
                    assert!(ui.get_value().is_empty());
                    ui.invoke_browse();
                    app.set_native_dialog_active(false);
                    ui.invoke_selected(r"D:\项目 目录".into());
                    ui.invoke_accept();
                    ui.invoke_open(true,-1);
                    ui.set_value("https://name@example.org/".into());
                    ui.invoke_accept();
                    assert!(ui.get_active() && !app.get_group_notice().is_empty());
                    ui.set_value("https://example.org/docs".into());
                    ui.invoke_accept();
                    assert_eq!(app.get_group_members().row_count(),4);
                    assert_eq!(ui.get_count(),5);
                    assert!(ui.get_notes().contains("每次"));
                    app.invoke_group_add(applications[0].id.as_str().into());
                    assert_eq!(ui.get_count(),5);
                    ui.invoke_remove_at(4);
                    assert_eq!(app.get_group_members().row_count(),4);
                    assert!(editor.return_to_picking().is_err());
                }
                22 => {
                    capture("mixed-picker-light.png");
                    click(app.get_viewport_width()-85.0,625.0);
                    app.set_group_name("写代码".into());
                    app.set_dark_theme(true);
                }
                23 => {
                    use velo_slint::core::service::GroupSave;
                    capture("mixed-naming-dark.png");
                    assert!(app.get_group_name_focused());
                    accepting.set(true);
                    command_start.set(step_commands.borrow().len());
                    click(app.get_viewport_width()-190.0,625.0);
                    click(app.get_viewport_width()-190.0,625.0);
                    let commands=step_commands.borrow();
                    let [group_editor::Command::Save(request,group,base)]=&commands[command_start.get()..] else {panic!("expected one save")};
                    let published=Arc::new(base.with_group(group.clone()).unwrap());
                    editor.saved(request+1,Ok(GroupSave::Published(published.clone())));
                    assert!(app.get_group_busy());
                    editor.saved(*request,Ok(GroupSave::Published(published.clone())));
                    delayed.replace(Some((*request,published,std::time::Instant::now())));
                }
                24 => {
                    if app.get_group_busy() {
                        assert!(delayed.borrow().as_ref().unwrap().2.elapsed()<Duration::from_secs(5));
                        return;
                    }
                    let (request,groups,start)=delayed.take().unwrap();
                    assert!(start.elapsed()>=Duration::from_millis(1950));
                    assert_eq!(app.get_group_notice(),"已保存，请手动启动");
                    let publish=|groups|editor.snapshot(Arc::new(Snapshot {
                        catalog:Arc::new(Catalog::new(&applications,&ApplicationLibrary::empty(),&[])),
                        config:Arc::default(),history:Arc::default(),cache:Arc::default(),
                        library:Arc::new(ApplicationLibrary::empty()),groups,groups_available:true,enabled_workspace:None,
                    }));
                    publish(groups.clone());
                    editor.check_saved_snapshot();
                    editor.saved(request,Ok(velo_slint::core::service::GroupSave::Published(groups.clone())));
                    assert_eq!(step_commands.borrow().len(),command_start.get()+1);
                    assert!(!app.get_group_retryable());
                    assert!(app.get_group_results().iter().all(|row|row.retry_token.is_empty() && row.switch_run.is_empty()));
                    let id=&groups.groups.last().unwrap().id;
                    for focus_lost in [true,false] {
                        app.invoke_group_edit(id.as_str().into());
                        command_start.set(step_commands.borrow().len());
                        app.invoke_group_save_and_run();
                        app.invoke_group_save_and_run();
                        let (request,published)={
                            let commands=step_commands.borrow();
                            let [group_editor::Command::Save(request,group,base)]=&commands[command_start.get()..] else {panic!("one edit")};
                            (*request,Arc::new(base.with_group(group.clone()).unwrap()))
                        };
                        if focus_lost { editor.interaction_left(); }
                        publish(published.clone());
                        for _ in 0..2 {
                            editor.saved(request,Ok(velo_slint::core::service::GroupSave::Published(published.clone())));
                            editor.check_saved_snapshot();
                        }
                        assert_eq!(step_commands.borrow()[command_start.get()..].iter().filter(|c| matches!(c,group_editor::Command::Run{..})).count(),usize::from(!focus_lost));
                    }
                    println!("event=mixed_editor direct=4 merged=5 late_picker=ignored double_click=1 timeout_ms=2000 late_dispatch=0 blur_dispatch=0 success_dispatch=1");
                }
                25..=33 => {
                    layout::Probe {
                        app: &app,
                        editor: &editor,
                        commands: &step_commands,
                        apps: &applications,
                        capture: &capture,
                        press: &press,
                        icons: &fill_icons,
                    }.step(step.get() - 25);
                }
                _ => {
                    let _ = slint::quit_event_loop();
                }
            }
            step.set(step.get() + 1);
        },
    );
    app.show()?;
    slint::run_event_loop_until_quit()?;
    timer.stop();
    drop(timer);
    app.hide()?;
    writer.join().map_err(|_| "screenshot writer panicked")??;
    if stage.get() != 35 {
        return Err("editor check did not finish".into());
    }
    // Reference other command payloads so this shared adapter example also
    // type-checks every callback when clippy checks all targets.
    for command in commands.borrow().iter() {
        match command {
            group_editor::Command::Save(_, group, base) => {
                let _ = base;
                assert!(!group.id.is_empty());
            }
            group_editor::Command::Delete(id, base) => {
                let _ = (id, base);
            }
            group_editor::Command::Detection(ticket, path) => {
                let _ = (ticket, path);
            }
            group_editor::Command::Run { id, retry } => {
                let _ = (id, retry);
            }
            group_editor::Command::Activate {
                run_id,
                group_id,
                item,
            } => {
                assert_eq!(*run_id, 1);
                assert_eq!(group_id, "group:synthetic");
                assert_eq!(item.name, "语音软件");
            }
            group_editor::Command::Capture(_, _) | group_editor::Command::Restore(_) => {}
            group_editor::Command::Cancel => {}
            group_editor::Command::FinishResultDraft => {
                return Err("list editor dispatched a result-draft completion".into());
            }
            group_editor::Command::ReturnFromReport => {}
        }
    }
    println!(
        "event=launch_group_editor_check passed=true renderer={renderer} synthetic=true wl07=true layout_only={layout_only}"
    );
    Ok(())
}
