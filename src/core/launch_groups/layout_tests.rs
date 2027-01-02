use super::*;
use crate::core::group_layout::{EligibilityReason::*, LayoutMode::*};
use serde_json::json;
use std::fs;

pub(super) fn app(id: &str) -> Member {
    Member {
        app_id: id.into(),
        display_name: id.into(),
        ..Member::default()
    }
}

pub(super) fn child(id: &str) -> Member {
    Member {
        target: Target::SubGroup {
            group_id: format!("group:{id}"),
        },
        ..Member::default()
    }
}

fn web() -> Member {
    Member {
        target: Target::Url {
            member_id: "link".into(),
            url: "https://example.org/".into(),
        },
        display_name: "网页".into(),
        ..Member::default()
    }
}

pub(super) fn group(id: &str, members: Vec<Member>) -> Group {
    Group {
        id: format!("group:{id}"),
        name: id.into(),
        members,
        ..Group::default()
    }
}

pub(crate) fn layout(ids: &[&str]) -> WindowLayout {
    serde_json::from_value(json!({
        "enabled":true, "move_existing":true, "restore_z_order":true, "future":42,
        "windows":ids.iter().enumerate().map(|(rank,id)| json!({
            "app_id":id, "monitor_key":"display-a", "primary":false,
            "work_px":[-1920,-200,1920,1040], "dpi":144,
            "normal_px":[-2112,-200,2304,1040], "relative_bp":[-1000,0,12000,10000],
            "show":"maximized", "z_rank":rank, "extra":{"keep":true}
        })).collect::<Vec<_>>()
    }))
    .unwrap()
}

fn current(draft: &Draft) -> &WindowLayout {
    draft.group().unwrap().layout.as_ref().unwrap()
}

#[test]
fn eligibility_uses_raw_members_and_checks_layout_only_for_restore() {
    let mut raw = group("a", vec![web()]);
    for mode in [Capture, FullLaunch, RestoreOnly, Retry, ForceLaunch] {
        assert_eq!(layout_eligibility(&raw, mode), Err(NoApplications));
        raw.members.push(child("b"));
        assert_eq!(layout_eligibility(&raw, mode), Err(ContainsSubGroup));
        raw.members.pop();
    }
    raw.members.push(app("a"));
    assert_eq!(layout_eligibility(&raw, Capture), Ok(()));
    assert_eq!(layout_eligibility(&raw, FullLaunch), Err(NoLayout));
    assert_eq!(layout_eligibility(&raw, RestoreOnly), Err(NoLayout));
    raw.layout = Some(layout(&["a"]));
    assert_eq!(layout_eligibility(&raw, FullLaunch), Ok(()));
    for mode in [Retry, ForceLaunch] {
        assert_eq!(layout_eligibility(&raw, mode), Err(RetryOrForce));
    }
    raw.disable_layout();
    assert_eq!(layout_eligibility(&raw, RestoreOnly), Ok(()));
    assert_eq!(layout_eligibility(&raw, FullLaunch), Err(Disabled));
    raw.layout = Some(layout(&["link"]));
    for mode in [FullLaunch, RestoreOnly] {
        assert_eq!(layout_eligibility(&raw, mode), Err(InvalidLayout));
    }
}

#[test]
fn adding_children_invalidates_capture_and_undo_differs_from_committing() {
    let mut raw = group("parent", vec![app("a"), app("b")]);
    raw.layout = Some(layout(&["a", "b"]));
    let groups = Collection::default()
        .with_group(group("child", vec![app("b"), app("c")]))
        .unwrap();
    let mut draft = Draft::default();
    draft.open(raw.clone());
    let capture = draft.begin_capture().unwrap();
    let ticket = draft.ticket();
    assert_eq!(draft.merge(ticket, vec![child("child")]).added, 1);
    assert_ne!(draft.ticket(), ticket);
    assert!(!current(&draft).enabled);
    assert!(!draft.set_layout_options(true, true, true));
    assert!(draft.begin_capture().is_err());
    draft.set_target(None, child("another")).unwrap();
    draft.remove_at(2);
    assert!(!current(&draft).enabled);
    draft.remove_at(2);
    assert_eq!(draft.group(), Some(&raw));
    assert!(
        !draft
            .apply_capture(capture, layout(&["b"]).windows)
            .unwrap()
    );
    assert!(!draft.dirty());

    draft.set_layout_options(false, false, false);
    draft.set_target(None, child("child")).unwrap();
    draft.remove_at(2);
    assert!(!current(&draft).enabled);
    draft.set_layout_options(true, false, false);
    draft.set_target(None, child("child")).unwrap();
    let committed = groups.with_group(draft.group().unwrap().clone()).unwrap();
    let saved = committed.find("group:parent").unwrap();
    draft.committed(saved);
    assert!(!draft.dirty());
    draft.remove_at(2);
    assert!(!current(&draft).enabled);
    assert_eq!(current(&draft).windows.len(), 2);
    assert_eq!(
        layout_eligibility(draft.group().unwrap(), RestoreOnly),
        Ok(())
    );
    assert!(draft.set_layout_options(true, true, false));
    assert!(current(&draft).enabled);
}

#[test]
fn nested_save_prunes_indirect_records_and_deleting_child_cannot_reenable_parent() {
    let mut parent = group("parent", vec![app("a"), web(), child("child")]);
    parent.layout = Some(layout(&["b", "a"]));
    let mut groups = Collection::default()
        .with_group(group("child", vec![app("b"), app("c")]))
        .unwrap()
        .with_group(parent)
        .unwrap();
    let saved = groups
        .find("group:parent")
        .unwrap()
        .layout
        .as_ref()
        .unwrap();
    assert!(!saved.enabled);
    assert_eq!(saved.windows, layout(&["a"]).windows);

    // External v3 snapshots can still have an enabled parent.
    groups.groups[1].layout.as_mut().unwrap().enabled = true;
    let mut draft = Draft::default();
    draft.open(groups.groups[1].clone());
    assert!(!draft.dirty());
    draft.remove_at(2);
    assert!(!current(&draft).enabled);
    let unlinked = groups.without_group("group:child").unwrap();
    assert_eq!(unlinked.groups.first(), draft.group());
    draft.open(groups.groups[1].clone());
    draft.clear_layout();
    draft.remove_at(2);
    assert!(draft.group().unwrap().layout.is_none());
}

#[test]
fn capture_keeps_previous_options_unsampled_windows_and_extensions() {
    let mut draft = Draft::default();
    draft.open(group("dev", vec![app("a"), app("b"), app("c"), web()]));
    let first = draft.begin_capture().unwrap();
    assert!(
        draft
            .apply_capture(first, layout(&["b", "a", "c"]).windows)
            .unwrap()
    );
    assert!(
        current(&draft).enabled && current(&draft).move_existing && current(&draft).restore_z_order
    );
    assert!(!draft.apply_capture(first, layout(&["c"]).windows).unwrap());
    draft.set_layout_options(false, false, false);
    let mut update = layout(&["c"]).windows;
    update[0].unknown.clear();
    update[0].monitor_key = "other".into();
    let capture = draft.begin_capture().unwrap();
    assert!(draft.apply_capture(capture, update).unwrap());
    let mut expected = layout(&["c", "b", "a"]);
    expected.unknown.clear();
    expected.windows[0].monitor_key = "other".into();
    expected.enabled = false;
    expected.move_existing = false;
    expected.restore_z_order = false;
    assert_eq!(current(&draft), &expected);

    let empty = draft.begin_capture().unwrap();
    assert!(!draft.apply_capture(empty, vec![]).unwrap());
    let bad = draft.begin_capture().unwrap();
    assert!(
        draft
            .apply_capture(bad, layout(&["missing"]).windows)
            .is_err()
    );
    assert_eq!(current(&draft), &expected);
    draft.remove("c");
    assert_eq!(current(&draft).windows, layout(&["b", "a"]).windows);
    draft.remove_at(1);
    assert_eq!(current(&draft).windows, layout(&["a"]).windows);
    draft.remove_at(0);
    assert!(draft.group().unwrap().layout.is_none());
}

#[test]
fn capture_expires_on_cancel_clear_new_request_member_change_and_switch() {
    let mut draft = Draft::default();
    draft.open(group("work", vec![app("a"), app("b")]));
    let stale = draft.begin_capture().unwrap();
    draft.cancel_capture();
    assert!(!draft.apply_capture(stale, layout(&["a"]).windows).unwrap());
    let stale = draft.begin_capture().unwrap();
    draft.clear_layout();
    assert!(!draft.apply_capture(stale, layout(&["a"]).windows).unwrap());
    let old = draft.begin_capture().unwrap();
    draft.merge(draft.ticket(), vec![app("c")]);
    assert!(!draft.apply_capture(old, layout(&["a"]).windows).unwrap());
    let old = draft.begin_capture().unwrap();
    let active = draft.begin_capture().unwrap();
    assert!(!draft.apply_capture(old, layout(&["a"]).windows).unwrap());
    draft.close();
    draft.open(group("another", vec![app("a"), web()]));
    assert!(!draft.apply_capture(active, layout(&["a"]).windows).unwrap());
    assert!(!draft.dirty());
}

fn legacy(version: u32) -> Value {
    let mut groups = Collection::default()
        .with_group(group("one", vec![app("a"), app("b")]))
        .unwrap()
        .with_group(group("two", vec![app("c"), app("d")]))
        .unwrap()
        .with_pin("group:one", true)
        .unwrap();
    if version == 2 {
        groups = groups
            .with_group(group("mixed", vec![web(), app("e")]))
            .unwrap();
    }
    let mut doc = serde_json::to_value(groups).unwrap();
    doc["extra"] = json!(true);
    doc["groups"][0]["layout"] = json!("untyped extension");
    doc["groups"][1]["layout"] = json!(layout(&["c"]));
    doc["groups"][1]["legacy_layout"] = json!({"also":"keep"});
    doc
}

#[test]
fn upgrades_only_on_save_and_preserves_source_bytes_and_inert_extensions() {
    for version in [1, 2] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(GROUPS_FILE);
        let backups = dir.path().join("backups");
        let source = legacy(version);
        let original = format!("  {source}\r\n");
        fs::write(&file, &original).unwrap();
        let store = open(dir.path()).unwrap();
        let initial = store.snapshot().unwrap();
        assert!(initial.groups.iter().all(|g| g.layout.is_none()));
        let mut draft = Draft::default();
        draft.open(initial.groups[0].clone());
        let capture = draft.begin_capture().unwrap();
        draft
            .apply_capture(capture, layout(&["a"]).windows)
            .unwrap();
        assert_eq!(
            initial
                .with_group(draft.group().unwrap().clone())
                .unwrap()
                .groups
                .first(),
            draft.group()
        );
        draft.clear_layout();
        assert!(!draft.dirty());
        draft.close();
        assert_eq!(fs::read_to_string(&file).unwrap(), original);
        assert_eq!(store.snapshot().unwrap(), initial);

        let mut edited = initial.groups[0].clone();
        edited.name = "edited".into();
        edited.layout = Some(layout(&[]));
        let old = store.update(|c| c.with_group(edited.clone())).unwrap();
        assert_eq!(old.version, version);
        assert!(old.groups[0].layout.is_none());
        let before = fs::read(&file).unwrap();
        let old_json: Value = serde_json::from_slice(&before).unwrap();
        assert_eq!(
            old_json["groups"][0]["layout"],
            source["groups"][0]["layout"]
        );
        assert_eq!(
            old_json["groups"][1]["layout"],
            source["groups"][1]["layout"]
        );
        assert!(!backups.exists());

        edited.layout = Some(layout(&["a"]));
        let upgraded = store.update(|c| c.with_group(edited)).unwrap();
        assert_eq!(upgraded.version, 3);
        assert_eq!(upgraded.pinned, initial.pinned);
        assert_eq!(upgraded.unknown, initial.unknown);
        assert_eq!(
            upgraded.groups[0].unknown["legacy_layout"],
            source["groups"][0]["layout"]
        );
        assert_eq!(
            upgraded.groups[1].unknown["legacy_layout"],
            source["groups"][1]["legacy_layout"]
        );
        assert_eq!(
            upgraded.groups[1].unknown["legacy_layout_"],
            source["groups"][1]["layout"]
        );
        let reopened = open(dir.path()).unwrap().snapshot().unwrap();
        assert_eq!(reopened, upgraded);
        assert_eq!(
            layout_eligibility(&reopened.groups[1], FullLaunch),
            Err(NoLayout)
        );
        let encoded: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(encoded["groups"][0]["members"][0]["app"]["app_id"], "a");
        assert_eq!(encoded["groups"][0]["layout"], json!(layout(&["a"])));

        let mixed = group("mixed", vec![app("e"), web()]);
        let next = store.update(|c| c.with_group(mixed)).unwrap();
        assert_eq!(next.version, 3);
        let mut cleared = next.groups[0].clone();
        cleared.layout = None;
        assert_eq!(store.update(|c| c.with_group(cleared)).unwrap().version, 3);
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);
        let backup = fs::read_dir(backups).unwrap().next().unwrap().unwrap();
        assert!(
            backup
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("launch-groups-v{version}-"))
        );
        assert_eq!(fs::read(backup.path()).unwrap(), before);
        fs::copy(backup.path(), &file).unwrap();
        assert_eq!(open(dir.path()).unwrap().snapshot().unwrap(), old);
    }
}

#[test]
fn backup_failure_and_external_changes_abort_upgrade_without_publishing() {
    for version in [1, 2] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(GROUPS_FILE);
        let backups = dir.path().join("backups");
        let mut source = legacy(version);
        let original = format!("  {source}\r\n");
        fs::write(&file, &original).unwrap();
        let store = open(dir.path()).unwrap();
        let initial = store.snapshot().unwrap();
        let mut draft = Draft::default();
        draft.open(initial.groups[0].clone());
        let ticket = draft.begin_capture().unwrap();
        draft.apply_capture(ticket, layout(&["a"]).windows).unwrap();
        let save = || store.update(|c| c.with_group(draft.group().unwrap().clone()));
        fs::write(&backups, b"blocked").unwrap();
        assert!(save().is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), original);
        fs::remove_file(&backups).unwrap();
        source["groups"][0]["name"] = json!("external");
        for external in [source.to_string(), format!("{original} "), "{broken".into()] {
            fs::write(&file, &external).unwrap();
            assert!(save().is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), external);
            assert_eq!(store.snapshot().unwrap(), initial);
            assert!(draft.dirty());
            assert!(!backups.exists());
        }
        fs::write(&file, &original).unwrap();
        let saved = save().unwrap();
        assert_eq!(saved.version, 3);
        draft.committed(&saved.groups[0]);
        assert!(!draft.dirty());
        let backup = fs::read_dir(backups).unwrap().next().unwrap().unwrap();
        assert_eq!(fs::read_to_string(backup.path()).unwrap(), original);
    }
}

#[test]
fn new_and_deleted_files_are_distinct_from_an_empty_v1_document() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(GROUPS_FILE);
    let mut group = group("work", vec![app("a"), app("b")]);
    group.layout = Some(layout(&["a"]));
    let missing = open(dir.path()).unwrap();
    let empty = br#"{"version":1,"groups":[]}"#;
    fs::write(&file, empty).unwrap();
    assert!(missing.update(|c| c.with_group(group.clone())).is_err());
    assert_eq!(fs::read(&file).unwrap(), empty);
    let existing = open(dir.path()).unwrap();
    fs::remove_file(&file).unwrap();
    assert!(existing.update(|c| c.with_group(group)).is_err());
    assert!(!file.exists());
    assert!(!dir.path().join("backups").exists());
}

#[test]
fn v3_rejects_bad_geometry_identity_order_types_and_null_without_rewriting() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(GROUPS_FILE);
    let store = open(dir.path()).unwrap();
    let mut raw = group("dev", vec![app("a"), app("b"), web()]);
    raw.layout = Some(layout(&["a", "b"]));
    let valid = store.update(|c| c.with_group(raw)).unwrap();
    assert!(!dir.path().join("backups").exists());
    let doc = serde_json::to_value(valid.as_ref()).unwrap();
    for (field, value) in [
        ("app_id", json!("b")),
        ("app_id", json!("link")),
        ("z_rank", json!(1)),
        ("z_rank", json!(2)),
        ("z_rank", json!(-1)),
        ("work_px", json!([0, 0, 1, 0])),
        ("work_px", json!([0, 2147483647, 1, 1])),
        ("normal_px", json!([2147483640, 0, 10, 20])),
        ("normal_px", json!([0, 0, -1, 1])),
        ("relative_bp", json!([0, 0, 0, 1])),
        ("relative_bp", json!([0, 2147483647, 1, 1])),
        ("relative_bp", json!([0, 0, 10000])),
        ("relative_bp", json!([0, 0, 2147483648_i64, 1])),
        ("work_px", json!([0, 0, 2147483647, 1040])),
        ("dpi", json!(0)),
        ("show", json!("minimized")),
        ("monitor_key", json!("")),
        ("normal_px", Value::Null),
    ] {
        let mut bad = doc.clone();
        bad["groups"][0]["layout"]["windows"][0][field] = value;
        let bytes = serde_json::to_vec(&bad).unwrap();
        fs::write(&file, &bytes).unwrap();
        assert!(open(dir.path()).is_err(), "{field}");
        assert!(store.update(|c| c.without_group("group:dev")).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    for path in [
        "",
        "/enabled",
        "/windows",
        "/move_existing",
        "/restore_z_order",
    ] {
        let mut bad = doc.clone();
        *bad["groups"][0]["layout"].pointer_mut(path).unwrap() = Value::Null;
        assert!(Collection::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
    let mut empty = doc;
    empty["groups"][0]["layout"]["windows"] = json!([]);
    let decoded = Collection::decode(&serde_json::to_vec(&empty).unwrap()).unwrap();
    assert!(decoded.groups[0].layout.is_none());
    assert!(
        serde_json::to_value(decoded).unwrap()["groups"][0]
            .get("layout")
            .is_none()
    );
}

#[test]
fn wl07_projection_preserves_portrait_negative_origins_and_maximized_frames() {
    use crate::core::group_layout::{RectPx, ShowState, project_desktop};
    let mut records = layout(&["left", "main", "above"]).windows;
    records[0].work_px = RectPx(-1000, -500, 1000, 2000);
    records[1].work_px = RectPx(0, 0, 2000, 1500);
    records[1].normal_px = RectPx(-100, 0, 1200, 600);
    records[1].show = ShowState::Normal;
    records[2].work_px = RectPx(0, -1500, 2000, 1500);
    let map = project_desktop(&records).unwrap();
    assert_eq!(map.aspect, 1.);
    assert_eq!(map.screens.len(), 3);
    assert_eq!(map.frames[0].1, map.screens[0]);
    assert_eq!(map.screens[0].x, 0.);
    assert_eq!(map.screens[0].height, map.screens[0].width * 2.);
    assert_eq!(map.screens[2].y, 0.);
    assert_eq!(map.frames[1].1.x, 0.3);
    assert_eq!(map.frames[1].1.width, 0.4);
    assert!(project_desktop(&[]).is_none());
}

#[test]
fn wl07_selection_removes_only_explicit_misses_and_preserves_disabled_options() {
    let mut base = group("edit", vec![app("a"), app("b"), app("c"), app("d")]);
    base.layout = Some(layout(&["a", "b", "c"]));
    let mut draft = Draft::default();
    draft.open(base);
    assert!(draft.set_layout_options(false, false, true));
    let ticket = draft.begin_capture().unwrap();
    let removed = BTreeSet::from(["a".to_string()]);
    assert!(
        draft
            .apply_selection(ticket, layout(&["d", "b"]).windows, &removed)
            .unwrap()
    );
    assert_eq!(
        current(&draft)
            .windows
            .iter()
            .map(|w| (w.app_id.as_str(), w.z_rank))
            .collect::<Vec<_>>(),
        [("d", 0), ("b", 1), ("c", 2)]
    );
    assert!(!current(&draft).enabled && !current(&draft).move_existing);
    let before = current(&draft).clone();
    let ticket = draft.begin_capture().unwrap();
    assert!(
        !draft
            .apply_selection(ticket, vec![], &BTreeSet::from(["c".to_string()]))
            .unwrap()
    );
    assert_eq!(current(&draft), &before);
}
