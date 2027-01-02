//! Opt-in component integration checks; synthetic events are not native IME proof.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::winit_030::winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use slint::{ComponentHandle, LogicalPosition, Model, VecModel};

use crate::{AppWindow, LauncherItem, confirmations, ui::NumberShortcuts};

fn press(app: &AppWindow, text: impl Into<slint::SharedString>) {
    let text = text.into();
    app.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    app.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

fn check(passed: bool, name: &str) -> Result<(), String> {
    velo_slint::diagnostic!("event=input_smoke_assert name={name} passed={passed}");
    if passed { Ok(()) } else { Err(name.into()) }
}

pub(crate) fn move_pointer(app: &AppWindow, x: f32, y: f32) {
    app.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
}

pub(crate) fn click(app: &AppWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    for event in [
        WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    ] {
        app.window().dispatch_event(event);
    }
}

pub async fn run(
    app: &AppWindow,
    confirmations: &Rc<confirmations::Controller>,
) -> Result<(), String> {
    app.set_reduce_motion(true);
    app.invoke_clear_input();
    check(app.get_input_has_focus(), "initial_component_focus")?;
    check(
        app.get_selected_id().is_empty(),
        "home_starts_without_selection",
    )?;
    press(app, Key::Return);
    check(
        app.get_selection_notice().is_empty(),
        "home_enter_requires_selection",
    )?;
    let first = app
        .get_pinned_items()
        .row_data(0)
        .or_else(|| app.get_frequent_items().row_data(0))
        .ok_or("missing first home tile")?
        .id;
    press(app, Key::DownArrow);
    check(
        app.get_selected_id() == first,
        "home_first_arrow_selects_first_tile",
    )?;
    let columns = app.get_grid_columns() as usize;
    check(
        columns == 8 && app.invoke_columns_for_width(640.0) == 6,
        "launcher_grid_columns_adapt_to_work_area",
    )?;
    let system = app.get_system_items();
    let last_row_start = (system.row_count() - 1) / columns * columns;
    let last_row_first = system.row_data(last_row_start).unwrap().id;
    press(app, Key::UpArrow);
    check(
        app.get_selected_id() == last_row_first
            && app.get_home_scroll_y() < 0.0
            && app.invoke_icon_visible(2, last_row_start as i32),
        "home_wrap_and_scroll",
    )?;
    press(app, Key::DownArrow);
    check(
        // The home heading puts the first tile at content y=124.
        // Allow two logical pixels while checking the wrapped row is visible.
        app.get_selected_id() == first && app.get_home_scroll_y() >= -126.0,
        "home_wrap_back",
    )?;
    press(app, Key::Return);
    check(
        !app.get_selection_notice().is_empty(),
        "enter_records_fixture",
    )?;

    check_application_pointer(app, &first)?;
    check_file_pointer(app)?;
    press(app, "code");
    check(
        !app.get_is_home()
            && app.get_result_items().row_count() == 2
            && app.get_selected_id() == "code",
        "text_filters_and_resets_selection",
    )?;
    press(app, Key::DownArrow);
    check(app.get_selected_id() == "editor", "list_down")?;
    press(app, Key::LeftArrow);
    press(app, Key::RightArrow);
    check(
        app.get_selected_id() == "editor",
        "list_horizontal_keys_edit_text",
    )?;
    press(app, Key::Return);
    check(
        app.get_selection_notice().contains("Code Editor Preview"),
        "list_enter_records_selection",
    )?;

    let selected = app.get_selected_id();
    let notice = app.get_selection_notice();
    app.set_native_composing(true);
    for key in [Key::Return, Key::UpArrow, Key::DownArrow, Key::Escape] {
        press(app, key);
    }
    check(
        app.get_selected_id() == selected
            && app.get_selection_notice() == notice
            && app.get_input_text() == "code",
        "native_composition_blocks_launcher_commands",
    )?;
    app.set_native_composing(false);
    press(app, Key::Escape);
    check(
        app.get_is_home() && app.get_input_text().is_empty() && app.get_input_has_focus(),
        "escape_clears_and_restores_focus",
    )?;

    press(app, "系统");
    let results = app.get_result_items();
    let last = results.row_data(results.row_count() - 1).unwrap().id;
    press(app, Key::UpArrow);
    check(
        app.get_selected_id() == last && app.get_result_scroll_y() < -200.0,
        "list_wrap_and_scroll",
    )?;
    app.set_grid_results(true);
    app.set_result_scroll_y(0.0);
    app.set_selected_id(results.row_data(0).unwrap().id);
    press(app, Key::DownArrow);
    check(
        app.get_selected_id() == results.row_data(columns).unwrap().id
            && app.invoke_icon_visible(3, columns as i32),
        "grid_down_selects_the_next_row",
    )?;
    app.set_grid_results(false);
    app.invoke_show_appearance(true);
    check(!app.get_input_has_focus(), "panel_takes_focus")?;
    press(app, Key::Escape);
    check(
        !app.get_appearance_open() && app.get_input_has_focus(),
        "panel_escape_restores_focus",
    )?;
    press(app, Key::Escape);
    press(app, "zz-no-matches");
    check(
        app.get_input_text() == "zz-no-matches" && app.get_result_items().row_count() == 0,
        "typing_after_panel_close_and_empty_results",
    )?;
    press(app, Key::Return);
    check(
        app.get_selection_notice().is_empty(),
        "empty_results_cannot_launch",
    )?;
    app.invoke_clear_input();
    press(app, "code");
    let saved_query = app.get_input_text();
    let saved_selection = app.get_selected_id();
    app.invoke_show_import(true);
    check(
        app.get_import_open() && !app.get_input_has_focus(),
        "import_takes_focus",
    )?;
    press(app, Key::Return);
    check(
        app.get_selected_id() == saved_selection && app.get_selection_notice().is_empty(),
        "import_does_not_launch_search_selection",
    )?;
    app.set_native_dialog_active(true);
    press(app, Key::Escape);
    check(app.get_import_open(), "modal_escape_is_not_launcher_escape")?;
    app.set_native_dialog_active(false);
    press(app, Key::Escape);
    check(
        !app.get_import_open() && app.get_input_has_focus() && app.get_input_text() == saved_query,
        "import_escape_restores_query_and_focus",
    )?;
    app.invoke_show_import(true);
    app.invoke_show_appearance(true);
    check(
        !app.get_import_open() && app.get_appearance_open(),
        "settings_ends_import_protection",
    )?;
    app.invoke_show_appearance(false);
    app.invoke_clear_input();
    press(app, "jsb");
    check(
        app.get_selected_id() == "notes",
        "pinyin_initials_use_search_kernel",
    )?;
    app.invoke_clear_input();
    press(app, "\u{3000} CODE \u{a0}");
    check(
        app.get_selected_id() == "code" && app.get_result_items().row_count() == 2,
        "unicode_query_normalization",
    )?;
    check_confirmation(app, confirmations)?;
    check_number_shortcuts(app, confirmations)?;
    app.invoke_clear_input();
    check_pinned_drag(app).await?;
    Ok(())
}

fn check_number_shortcuts(
    app: &AppWindow,
    confirmations: &Rc<confirmations::Controller>,
) -> Result<(), String> {
    let state = NumberShortcuts::default();
    let was_focused = app.get_native_focused();
    app.set_native_focused(true);
    app.invoke_clear_input();
    press(app, "code");
    let rows: Vec<_> = (1..=20)
        .map(|number| LauncherItem {
            id: format!("number-{number}").into(),
            name: format!("Number {number}").into(),
            system: number == 2,
            ..Default::default()
        })
        .collect();
    let chosen = Rc::new(RefCell::new(Vec::new()));
    let invoked = chosen.clone();
    let confirmations = confirmations.clone();
    app.on_item_chosen(move |id| {
        if id == "number-2" {
            confirmations.show(
                confirmations::question("执行系统操作？", "", "执行", "open"),
                false,
                |_| {},
            );
        }
        invoked.borrow_mut().push(id);
    });
    let arm = || {
        state.modifiers(app, ModifiersState::empty());
        state.modifiers(app, ModifiersState::CONTROL);
    };
    let number = |key, repeat| state.press(app, PhysicalKey::Code(key), repeat);

    for grid in [false, true] {
        app.set_grid_results(grid);
        for count in [1, 8, 9, 20] {
            app.set_result_items(Rc::new(VecModel::from(rows[..count].to_vec())).into());
            app.set_selected_id("".into());
            chosen.borrow_mut().clear();
            arm();
            check(
                app.get_ctrl_numbers_visible()
                    && !number(KeyCode::Numpad1, false)
                    && !number(KeyCode::Digit0, false)
                    && !number(KeyCode::Digit1, true)
                    && app.get_selected_id().is_empty()
                    && (count >= 9 || !number(KeyCode::Digit9, false)),
                "ctrl_numbers_ignore_numpad_zero_repeat_and_out_of_range",
            )?;
            let (key, target) = if count < 9 {
                (KeyCode::Digit1, "number-1")
            } else {
                (KeyCode::Digit9, "number-9")
            };
            check(
                number(key, false)
                    && app.get_selected_id() == target
                    && !app.get_ctrl_numbers_visible()
                    && !number(KeyCode::Digit1, false)
                    && chosen.borrow().as_slice() == [target],
                "ctrl_numbers_dispatch_once_in_list_and_grid",
            )?;
        }
    }

    chosen.borrow_mut().clear();
    arm();
    let mut reordered = rows.clone();
    reordered.swap(0, 1);
    app.set_result_items(Rc::new(VecModel::from(reordered)).into());
    state.revalidate(app);
    check(
        !app.get_ctrl_numbers_visible() && !number(KeyCode::Digit1, false),
        "ctrl_numbers_invalidate_when_results_reorder",
    )?;
    state.modifiers(app, ModifiersState::CONTROL);
    check(
        !app.get_ctrl_numbers_visible() && chosen.borrow().is_empty(),
        "ctrl_numbers_require_release_after_stale_snapshot",
    )?;
    app.set_result_items(Rc::new(VecModel::from(rows)).into());
    arm();
    let original_query = app.get_input_text();
    app.set_input_text("changed fixture query".into());
    state.revalidate(app);
    check(
        !app.get_ctrl_numbers_visible() && !number(KeyCode::Digit1, false),
        "ctrl_numbers_invalidate_when_query_changes",
    )?;
    app.set_input_text(original_query);
    arm();
    app.set_grid_results(false);
    state.revalidate(app);
    check(
        !app.get_ctrl_numbers_visible() && !number(KeyCode::Digit1, false),
        "ctrl_numbers_invalidate_on_layout_switch",
    )?;

    for (set_blocked, value, label) in [
        (
            AppWindow::set_native_composing as fn(&AppWindow, bool),
            true,
            "ctrl_numbers_block_ime",
        ),
        (
            AppWindow::set_picking_members,
            true,
            "ctrl_numbers_block_picking",
        ),
        (
            AppWindow::set_file_mode,
            true,
            "ctrl_numbers_block_file_mode",
        ),
        (
            AppWindow::set_presented,
            false,
            "ctrl_numbers_block_hidden_window",
        ),
        (
            AppWindow::set_workspace_recording,
            true,
            "ctrl_numbers_block_workspace_recording",
        ),
        (
            AppWindow::set_native_dialog_active,
            true,
            "ctrl_numbers_block_native_dialog",
        ),
    ] {
        arm();
        check(
            app.get_ctrl_numbers_visible(),
            "ctrl_numbers_armed_before_block",
        )?;
        set_blocked(app, value);
        state.revalidate(app);
        check(
            !app.get_ctrl_numbers_visible() && !number(KeyCode::Digit1, false),
            label,
        )?;
        set_blocked(app, !value);
    }
    arm();
    app.set_native_focused(false);
    state.invalidate(app);
    check(
        !app.get_ctrl_numbers_visible() && !number(KeyCode::Digit1, false),
        "ctrl_numbers_clear_on_focus_loss",
    )?;
    app.set_native_focused(true);
    arm();
    check(
        [
            KeyCode::KeyA,
            KeyCode::KeyC,
            KeyCode::KeyV,
            KeyCode::KeyX,
            KeyCode::KeyZ,
            KeyCode::KeyY,
        ]
        .into_iter()
        .all(|key| !number(key, false)),
        "ctrl_numbers_ignore_text_editing_keys",
    )?;
    check(
        number(KeyCode::Digit2, false)
            && app.get_selected_id() == "number-2"
            && chosen.borrow().is_empty()
            && !app.get_confirmation_open(),
        "ctrl_numbers_only_select_system_entry",
    )?;
    state.modifiers(app, ModifiersState::empty());
    press(app, Key::Return);
    check(
        chosen.borrow().as_slice() == ["number-2"] && app.get_confirmation_open(),
        "ctrl_numbers_system_entry_uses_normal_enter_confirmation",
    )?;
    press(app, Key::Escape);
    check(
        !app.get_confirmation_open() && app.get_input_has_focus(),
        "ctrl_numbers_system_confirmation_restores_search",
    )?;
    app.set_native_focused(was_focused);
    Ok(())
}

pub(crate) async fn wait(duration: Duration) {
    let mut initial_poll = true;
    let ready = Rc::new(Cell::new(false));
    poll_fn(move |context| {
        if ready.get() {
            return Poll::Ready(());
        }
        if initial_poll {
            initial_poll = false;
            let ready = ready.clone();
            let waker = context.waker().clone();
            slint::Timer::single_shot(duration, move || {
                ready.set(true);
                waker.wake();
            });
        }
        Poll::Pending
    })
    .await;
}

async fn check_pinned_drag(app: &AppWindow) -> Result<(), String> {
    // Leave time for the card's 450 ms timer to fire on the Slint event loop.
    let hold_wait = Duration::from_millis(550);
    let pinned = app.get_pinned_items();
    let columns = app.get_grid_columns();
    let entries = (0..200).map(|index| crate::LauncherItem {
        id: format!("pin-{index}").into(),
        name: format!("Pin {index}").into(),
        pinned: true,
        ..Default::default()
    });
    app.set_pinned_items(Rc::new(VecModel::from(entries.collect::<Vec<_>>())).into());
    app.set_home_scroll_y(0.0);
    app.set_business_enabled(true);

    let chosen = Rc::new(Cell::new(0));
    let click_count = chosen.clone();
    app.on_item_chosen(move |_| click_count.set(click_count.get() + 1));
    let moved = Rc::new(RefCell::new(None));
    let move_result = moved.clone();
    app.on_pinned_item_moved(move |id, target| {
        *move_result.borrow_mut() = Some((id, target));
        true
    });

    let source = LogicalPosition::new(70.0, 240.0);
    let destination = LogicalPosition::new(source.x, source.y + 96.0);
    let press_source = || {
        app.window().dispatch_event(WindowEvent::PointerPressed {
            position: source,
            button: PointerEventButton::Left,
        });
    };
    let release = |position| {
        app.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
    };

    // Crossing the movement threshold early invalidates the entire press.
    press_source();
    move_pointer(app, destination.x, destination.y);
    move_pointer(app, source.x, source.y);
    wait(hold_wait).await;
    move_pointer(app, destination.x, destination.y);
    release(destination);
    check(
        moved.borrow().is_none() && chosen.get() == 0,
        "pin_drag_requires_holding_in_place",
    )?;

    press_source();
    move_pointer(app, destination.x, destination.y);
    move_pointer(app, source.x, source.y);
    release(source);
    check(
        moved.borrow().is_none() && chosen.get() == 0,
        "early_pin_drag_does_not_open_on_return",
    )?;

    press_source();
    wait(hold_wait).await;
    release(source);
    check(
        moved.borrow().is_none() && chosen.get() == 0,
        "pin_hold_without_movement_does_not_open_or_reorder",
    )?;

    press_source();
    wait(hold_wait).await;
    move_pointer(app, destination.x, destination.y);
    press(app, Key::Escape);
    move_pointer(app, source.x, source.y);
    release(source);
    check(
        moved.borrow().is_none() && chosen.get() == 0,
        "escape_cancels_pin_drag_without_opening_tile",
    )?;

    press_source();
    wait(hold_wait).await;
    move_pointer(app, destination.x, destination.y);
    let outside = LogicalPosition::new(source.x, 167.0);
    move_pointer(app, outside.x, outside.y);
    release(outside);
    check(
        moved.borrow().is_none() && chosen.get() == 0,
        "pin_drag_outside_grid_is_cancelled",
    )?;

    press_source();
    wait(hold_wait).await;
    move_pointer(app, destination.x, destination.y);
    release(destination);
    check(
        moved
            .borrow()
            .as_ref()
            .is_some_and(|(from, to)| from == "pin-0" && to == &format!("pin-{columns}"))
            && chosen.get() == 0,
        "pin_drag_reorders_across_rows_without_opening_tile",
    )?;
    app.invoke_finish_pin_reorder();
    click(app, source.x, source.y);
    check(chosen.get() == 1, "pinned_tile_still_opens_on_click")?;

    // Keep the pointer captured even when scrolling moves the source well
    // outside the visible rows. Drop and click must use the original model IDs.
    moved.replace(None);
    press_source();
    wait(hold_wait).await;
    app.set_home_scroll_y(-12.0 * 96.0);
    wait(Duration::from_millis(50)).await;
    move_pointer(app, destination.x, destination.y);
    release(destination);
    check(
        !app.invoke_icon_visible(0, 0)
            && app.invoke_icon_visible(0, 13 * columns)
            && moved.borrow().as_ref().is_some_and(|(from, to)| {
                from == "pin-0" && to == &format!("pin-{}", 13 * columns)
            })
            && chosen.get() == 1,
        "pin_drag_retains_offscreen_source_across_scroll",
    )?;
    app.invoke_finish_pin_reorder();
    let last_click = Rc::new(RefCell::new(slint::SharedString::default()));
    let clicked = last_click.clone();
    app.on_item_chosen(move |id| *clicked.borrow_mut() = id);
    click(app, destination.x, destination.y);
    check(
        last_click.borrow().as_str() == format!("pin-{}", 13 * columns),
        "pin_scroll_click_uses_visible_id",
    )?;
    app.set_home_scroll_y(0.0);
    app.set_business_enabled(false);
    app.set_pinned_items(pinned);
    app.invoke_clear_input();
    Ok(())
}

fn check_application_pointer(app: &AppWindow, first: &str) -> Result<(), String> {
    let pins = Rc::new(Cell::new(0));
    let pin_count = pins.clone();
    app.on_item_pin_toggled(move |id| {
        if id == "studio" || id == "editor" {
            pin_count.set(pin_count.get() + 1);
        }
    });
    app.set_home_scroll_y(0.0);
    let width = app.get_viewport_width();
    let columns = app.get_grid_columns() as f32;
    let tile_width = (width - 44.0 - (columns - 1.0) * 7.0) / columns;
    // The default fixture has one pinned row. The empty variant starts with frequent items.
    let frequent_top = if app.get_pinned_items().row_count() > 0 {
        338.0
    } else {
        203.0
    };
    app.invoke_clear_input();
    let second_x = 22.0 + tile_width * 1.5 + 7.0;
    move_pointer(app, second_x, frequent_top + 32.0);
    check(
        app.get_selected_id().is_empty() && app.get_input_has_focus(),
        "home_hover_does_not_create_selection",
    )?;
    press(app, Key::RightArrow);
    move_pointer(app, second_x + 5.0, frequent_top + 32.0);
    check(
        app.get_selected_id() == first,
        "home_navigation_ignores_hovered_tile",
    )?;
    click(app, 300.0, 163.0);
    check(
        app.get_selected_id().is_empty() && app.get_input_has_focus(),
        "home_background_click_clears_selection",
    )?;

    move_pointer(app, 70.0, frequent_top + 32.0);
    let notice = app.get_selection_notice();
    let home_pin_x = 22.0 + tile_width - 13.0;
    for offset in [-9.0, 0.0, 5.0] {
        move_pointer(app, home_pin_x + offset, frequent_top + 12.0);
        check(
            app.get_selected_id().is_empty(),
            "home_star_hover_keeps_empty_selection",
        )?;
    }
    click(app, home_pin_x, frequent_top + 12.0);
    check(
        pins.get() == 1 && app.get_selection_notice() == notice,
        "home_star_pins_without_opening_tile",
    )?;

    press(app, "code");
    let list_pin_x = width - 72.0;
    move_pointer(app, 90.0, 166.0);
    move_pointer(app, list_pin_x, 166.0);
    check(
        app.get_selected_id() == "code",
        "list_row_and_star_hover_keep_first_result",
    )?;
    click(app, list_pin_x, 166.0);
    check(
        pins.get() == 2 && app.get_selected_id() == "code" && app.get_selection_notice().is_empty(),
        "list_star_pins_without_selecting_or_opening",
    )?;
    click(app, 260.0, 40.0);
    check(
        app.get_selected_id() == "code" && app.get_input_has_focus(),
        "search_input_click_keeps_selection",
    )?;
    click(app, 260.0, 250.0);
    press(app, Key::Return);
    check(
        app.get_selected_id().is_empty()
            && app.get_input_has_focus()
            && app.get_input_text() == "code"
            && app.get_selection_notice().is_empty(),
        "list_background_click_clears_selection_and_keeps_query",
    )?;
    press(app, Key::DownArrow);
    check(
        app.get_selected_id() == "code",
        "arrow_reselects_after_background_click",
    )?;

    app.set_grid_results(true);
    let grid_tile_width = (width - 32.0 - (columns - 1.0) * 8.0) / columns;
    let grid_pin_x = 16.0 + 2.0 * grid_tile_width + 8.0 - 13.0;
    move_pointer(app, grid_pin_x, 110.0);
    check(
        app.get_selected_id() == "code",
        "grid_star_hover_keeps_first_result",
    )?;
    click(app, grid_pin_x, 110.0);
    check(
        pins.get() == 3 && app.get_selection_notice().is_empty(),
        "grid_star_pins_without_opening_tile",
    )?;
    click(app, 425.0, 145.0);
    check(
        app.get_selected_id().is_empty() && app.get_input_has_focus(),
        "grid_background_click_clears_selection",
    )?;
    let space_launch = app.get_space_launch();
    app.set_space_launch(true);
    for grid in [false, true] {
        app.set_grid_results(grid);
        app.invoke_clear_input();
        press(app, "code");
        let (x, y, next) = if grid {
            (grid_pin_x - 30.0, 140.0, Key::RightArrow)
        } else {
            (90.0, 166.0, Key::DownArrow)
        };
        move_pointer(app, x, y);
        press(app, " ");
        check(
            app.get_input_text() == "code"
                && app.get_selection_notice().contains("Visual Studio Code"),
            "space_opens_first_result_despite_hover",
        )?;
        press(app, next);
        move_pointer(app, 60.0, 115.0);
        press(app, Key::Return);
        check(
            app.get_selection_notice().contains("Code Editor Preview"),
            "enter_opens_arrow_selection_despite_hover",
        )?;
        click(app, 60.0, 115.0);
        check(
            app.get_selection_notice().contains("Visual Studio Code"),
            "click_opens_pointed_result",
        )?;
    }
    app.set_space_launch(space_launch);
    move_pointer(app, 300.0, 40.0);
    app.set_grid_results(false);
    app.invoke_clear_input();
    Ok(())
}

fn check_file_pointer(app: &AppWindow) -> Result<(), String> {
    let rows = ["first.txt", "second.txt"].map(|path| crate::FileEntry {
        path: path.into(),
        name: path.into(),
        ..Default::default()
    });
    app.set_file_mode(true);
    app.set_file_items(Rc::new(VecModel::from(Vec::from(rows))).into());
    app.set_selected_id("first.txt".into());
    move_pointer(app, 90.0, 175.0);
    check(
        app.get_selected_id() == "first.txt",
        "file_hover_keeps_keyboard_selection",
    )?;
    click(app, 90.0, 175.0);
    move_pointer(app, 90.0, 115.0);
    check(
        app.get_selected_id() == "second.txt",
        "file_click_selects_and_hover_preserves_it",
    )?;
    app.set_file_items(Default::default());
    app.set_file_mode(false);
    app.invoke_clear_input();
    Ok(())
}

fn check_confirmation(
    app: &AppWindow,
    controller: &confirmations::Controller,
) -> Result<(), String> {
    let query = app.get_input_text();
    let selection = app.get_selected_id();
    let mut dialog = confirmations::question(
        "取消固定应用？",
        "取消固定后，应用将从首页移除。",
        "取消固定",
        "pinned",
    );
    dialog.subject = "取色卡".into();
    let answer = Rc::new(Cell::new(None));
    let reply = answer.clone();
    check(
        controller.show(dialog.clone(), false, move |accepted| {
            reply.set(Some(accepted))
        }),
        "confirmation_opens",
    )?;
    check(
        !controller.show(dialog.clone(), false, |_| {}),
        "confirmation_rejects_stacking",
    )?;
    click(app, 300.0, 40.0);
    check(
        app.get_confirmation_open() && !app.get_input_has_focus(),
        "confirmation_blocks_background_click",
    )?;
    press(app, Key::Return);
    check(
        !app.get_confirmation_open()
            && !app.get_native_dialog_active()
            && app.get_input_has_focus()
            && app.get_input_text() == query
            && app.get_selected_id() == selection
            && answer.get() == Some(false),
        "confirmation_defaults_to_cancel_and_restores_search",
    )?;

    let reply = answer.clone();
    controller.show(dialog, false, move |accepted| reply.set(Some(accepted)));
    press(app, Key::Tab);
    press(app, Key::Backtab);
    press(app, Key::Tab);
    press(app, Key::Return);
    check(
        answer.get() == Some(true),
        "confirmation_keeps_tab_focus_on_actions",
    )?;

    // Keep the existing Recycle Bin keyboard flow. The callback here records
    // only the answer, so no system action can execute.
    let mut dialog =
        confirmations::question("清空回收站？", "此操作无法撤销。", "清空回收站", "delete");
    dialog.default_accept = true;
    dialog.destructive = true;
    let reply = answer.clone();
    app.set_native_dialog_active(true);
    controller.show(dialog.clone(), true, move |accepted| {
        reply.set(Some(accepted))
    });
    app.window().dispatch_event(WindowEvent::KeyPressRepeated {
        text: Key::Return.into(),
    });
    check(
        app.get_confirmation_open(),
        "confirmation_ignores_held_enter",
    )?;
    press(app, Key::Return);
    check(
        !app.get_confirmation_open()
            && app.get_native_dialog_active()
            && answer.get() == Some(true),
        "recycle_confirmation_enter_keeps_launch_lock",
    )?;
    let reply = answer.clone();
    controller.show(dialog, true, move |accepted| reply.set(Some(accepted)));
    press(app, Key::Escape);
    check(
        !app.get_confirmation_open() && answer.get() == Some(false),
        "confirmation_escape_cancels",
    )?;
    app.set_native_dialog_active(false);
    app.invoke_focus_input();
    Ok(())
}
