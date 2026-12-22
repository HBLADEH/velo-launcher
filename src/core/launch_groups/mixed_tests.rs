use super::*;
use serde_json::json;
use std::fs;

fn app(id: usize) -> Member {
    Member {
        app_id: id.to_string(),
        display_name: "同名应用".into(),
        ..Member::default()
    }
}
fn child(name: &str) -> Member {
    Member {
        target: Target::SubGroup {
            group_id: format!("group:{name}"),
        },
        ..Member::default()
    }
}
fn group(name: &str, members: Vec<Member>) -> Group {
    Group {
        id: format!("group:{name}"),
        name: name.into(),
        members,
        ..Group::default()
    }
}
fn folder(id: &str, path: &str) -> Member {
    Member {
        target: Target::Folder {
            member_id: id.into(),
            path: path.into(),
        },
        display_name: "目录".into(),
        ..Member::default()
    }
}
fn web(id: &str, url: &str) -> Member {
    Member {
        target: Target::Url {
            member_id: id.into(),
            url: url.into(),
        },
        display_name: "网页".into(),
        ..Member::default()
    }
}
fn issue(result: Result<Collection>) -> String {
    std::error::Error::source(&result.unwrap_err())
        .unwrap()
        .to_string()
}

#[test]
fn v1_read_edit_upgrade_restore_and_inert_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(GROUPS_FILE);
    let doc = json!({"version":1,"extra":42,"pinned":["group:b","group:a"],"groups":[
        {"id":"group:a","name":"甲","aliases":["abc"],"ext":true,"members":[
          {"app_id":"1","display_name":"A","launch_as_admin":true,"url":{"url":"file:///bad"},"running_rule":{"kind":"executable","path":"C:\\a.exe","ext":7}},
          {"app_id":"2","display_name":"B"}]},
        {"id":"group:b","name":"乙","members":[{"app_id":"2","display_name":"B"},{"app_id":"3","display_name":"C"}]}
    ]});
    let original = format!("  {doc}\r\n");
    fs::write(&file, &original).unwrap();
    let store = open(dir.path()).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    let mut a = store.snapshot().unwrap().groups[0].clone();
    a.name = "新名称".into();
    let old = store.update(|c| c.with_group(a.clone())).unwrap();
    assert_eq!(old.version, 1);
    let bytes = fs::read(&file).unwrap();
    assert!(!dir.path().join("backups").exists());
    a.members.extend([
        folder("f", "c:/test"),
        child("b"),
        web("w", "https://example.org/?q=1#x"),
    ]);
    let backup = dir.path().join("backups");
    fs::write(&backup, b"blocked").unwrap();
    assert!(store.update(|c| c.with_group(a.clone())).is_err());
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(store.snapshot().unwrap(), old);
    fs::remove_file(&backup).unwrap();
    let upgraded = store.update(|c| c.with_group(a.clone())).unwrap();
    assert_eq!(upgraded.version, 2);
    assert_eq!(open(dir.path()).unwrap().snapshot().unwrap(), upgraded);
    assert_eq!(upgraded.groups[0], a);
    assert_eq!(upgraded.pinned, old.pinned);
    assert_eq!(upgraded.unknown, old.unknown);
    assert_eq!(upgraded.plan("group:a").unwrap().len(), 5);
    let saved = fs::read_dir(backup)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(&saved).unwrap(), bytes);
    fs::rename(&file, dir.path().join("v2.json")).unwrap();
    fs::copy(saved, &file).unwrap();
    assert_eq!(open(dir.path()).unwrap().snapshot().unwrap(), old);
    assert!(store.update(|c| c.without_group("group:a")).is_err());
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn unknown_actions_malformed_permissions_and_external_corruption_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(GROUPS_FILE);
    let store = open(dir.path()).unwrap();
    let valid = store
        .update(|c| c.with_group(group("x", vec![app(1), folder("dir", "C:/test")])))
        .unwrap();
    for bad in [
        json!({"future":{}}),
        json!({"folder":{"member_id":"1","display_name":"x","path":"D:/x","launch_as_admin":true}}),
        json!({"app_id":"1","display_name":"legacy"}),
        json!({"sub_group":{"group_id":"group:y"}}),
        json!({"url":{"member_id":"1","display_name":"x","url":"javascript:test"}}),
    ] {
        let mut doc = serde_json::to_value(valid.as_ref()).unwrap();
        doc["groups"][0]["members"][1] = bad;
        let bytes = serde_json::to_vec(&doc).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(open(dir.path()).is_err());
        assert!(store.update(|c| c.without_group("group:x")).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(store.snapshot().unwrap(), valid);
    }
}

#[test]
fn paths_diamonds_shared_edits_and_rule_conflicts() {
    let base = Collection::default()
        .with_group(group("leaf", vec![app(1), app(2)]))
        .unwrap()
        .with_group(group("left", vec![child("leaf"), app(3)]))
        .unwrap()
        .with_group(group("right", vec![child("leaf"), app(4)]))
        .unwrap()
        .with_group(group("root", vec![child("left"), child("right")]))
        .unwrap();
    assert_eq!(base.plan("group:root").unwrap().len(), 4);
    assert!(
        issue(base.with_group(group("leaf", vec![child("leaf"), app(1)]))).contains("leaf → leaf")
    );
    assert!(issue(base.with_group(group("leaf", vec![child("left"), app(1)]))).contains("循环"));
    let more = base
        .with_group(group("other", vec![app(5), app(6)]))
        .unwrap();
    assert!(
        issue(more.with_group(group("leaf", vec![child("other"), app(1)])))
            .contains("root → left → leaf → other")
    );
    let mut manual = app(1);
    manual.running_rule.kind = Detection::Executable;
    manual.running_rule.path = "D:/A.exe".into();
    assert!(
        issue(base.with_group(group("left", vec![child("leaf"), manual.clone()])))
            .contains("检测规则")
    );
    let explicit = base
        .with_group(group("leaf", vec![manual.clone(), app(2)]))
        .unwrap();
    manual.running_rule.path = "D:/B.exe".into();
    assert!(
        explicit
            .with_group(group("left", vec![child("leaf"), manual]))
            .is_err()
    );
    let mut invalid = base;
    invalid.groups[0].members[0] = child("missing");
    assert!(invalid.plan("group:root").is_err());
}

#[test]
fn direct_expanded_and_collection_limits_are_inclusive() {
    for n in [1, 2, 20, 21] {
        let direct = group("x", (0..n).map(app).collect());
        assert_eq!(
            Collection::default().with_group(direct).is_ok(),
            (2..=20).contains(&n)
        );
    }
    let base = Collection::default()
        .with_group(group("a", (0..20).map(app).collect()))
        .unwrap();
    assert!(
        base.with_group(group("b", vec![child("a"), app(1)]))
            .is_ok()
    );
    assert!(issue(base.with_group(group("b", vec![child("a"), app(20)]))).contains("21"));
    let mut many = Collection::default();
    for i in 0..50 {
        many = many
            .with_group(group(&format!("n{i}"), vec![app(1), app(2)]))
            .unwrap();
    }
    assert!(
        many.with_group(group("extra", vec![app(1), app(2)]))
            .is_err()
    );
    assert!(
        many.with_group(group(
            "n1",
            vec![folder("a", "D:/x"), folder("b", "d:\\x\\")]
        ))
        .is_err()
    );
    assert!(many.with_group(group("n1", vec![app(1), app(1)])).is_err());
}

#[test]
fn deletion_preview_cancel_block_lock_and_atomic_unlink() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(GROUPS_FILE);
    let store = open(dir.path()).unwrap();
    let base = store
        .update(|c| {
            c.with_group(group("leaf", vec![app(1), app(2)]))?
                .with_group(group("parent", vec![child("leaf"), app(3)]))?
                .with_group(group("root", vec![child("parent"), app(5)]))?
                .with_pin("group:leaf", true)
        })
        .unwrap();
    let before = fs::read(&file).unwrap();
    assert!(base.deletion_preview("group:leaf").is_err());
    assert!(store.update(|c| c.without_group("group:leaf")).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
    let ready = store
        .update(|c| c.with_group(group("parent", vec![child("leaf"), app(3), app(4)])))
        .unwrap();
    let before = fs::read(&file).unwrap();
    let preview = ready.deletion_preview("group:leaf").unwrap();
    for text in ["parent", "root", "取消固定"] {
        assert!(preview.contains(text));
    }
    assert_eq!(fs::read(&file).unwrap(), before);
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file)
        .unwrap();
    assert!(store.update(|c| c.without_group("group:leaf")).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(store.snapshot().unwrap(), ready);
    drop(lock);
    let after = store.update(|c| c.without_group("group:leaf")).unwrap();
    assert_eq!(after.groups.len(), 2);
    assert!(!after.is_pinned("group:leaf"));
    assert_eq!(
        after.find("group:parent").unwrap().members,
        [app(3), app(4)]
    );
    assert_eq!(open(dir.path()).unwrap().snapshot().unwrap(), after);
}

#[test]
fn mixed_depth_first_merge_keeps_order_sources_privilege_and_exact_targets() {
    use crate::core::group_run::EntryId;
    let mut elevated = app(1);
    elevated.launch_as_admin = true;
    let base = Collection::default()
        .with_group(group("office", vec![app(1), app(2)]))
        .unwrap()
        .with_group(group(
            "dev",
            vec![
                child("office"),
                elevated,
                app(3),
                folder("dir", "d:/Work/"),
                web("doc", "https://Example.org/A?q=X#1"),
            ],
        ))
        .unwrap();
    let plan = base.plan("group:dev").unwrap();
    assert_eq!(
        plan.iter().map(Leaf::entry_id).collect::<Vec<_>>(),
        [
            EntryId::App("1".into()),
            EntryId::App("2".into()),
            EntryId::App("3".into()),
            EntryId::Folder("group:dev:dir".into()),
            EntryId::Url("group:dev:doc".into())
        ]
    );
    assert!(plan[0].member.launch_as_admin);
    assert_eq!(plan[0].sources.len(), 2);
    assert!(!plan[0].sources[0].admin && plan[0].sources[1].admin);
    let extended = base
        .with_group(group(
            "all",
            vec![
                child("dev"),
                folder("same", r"D:\Work"),
                folder("case", r"D:\work"),
                web("same-url", "https://example.org:443/A?q=X#1"),
                web("frag", "https://example.org/A?q=X#2"),
                web("query", "https://example.org/A?q=x#1"),
                web("path", "https://example.org/a?q=X#1"),
            ],
        ))
        .unwrap();
    let all = extended.plan("group:all").unwrap();
    assert_eq!(all.len(), 9);
    assert_eq!(all[3].sources.len(), 2);
    assert_eq!(all[4].sources.len(), 2);
}

#[test]
fn mixed_draft_removes_one_row_and_replaces_targets_without_losing_identity() {
    let mut draft = Draft::default();
    let mut link = web("link", "https://example.org/");
    link.unknown.insert("extra".into(), json!(42));
    draft.open(group("test", vec![app(1), folder("dir", "d:/Work"), link]));
    let ticket = draft.ticket();
    assert_eq!(
        draft
            .merge(ticket, vec![child("office"), child("office")])
            .added,
        1
    );
    assert!(draft.set_target(None, folder("other", r"D:\Work")).is_err());
    draft
        .set_target(Some(2), web("unused", "https://example.org/next"))
        .unwrap();
    draft.remove_at(1);
    assert!(draft.merge(ticket, vec![app(2)]).stale);
    let members = &draft.group().unwrap().members;
    assert_eq!(members.len(), 3);
    assert_eq!(members[0], app(1));
    assert_eq!(members[1].unknown["extra"], 42);
    assert!(
        matches!(&members[1].target,Target::Url{member_id,url} if member_id=="link" && url.ends_with("/next"))
    );
    assert_eq!(members[2], child("office"));
    assert!(!draft.set_launch_as_admin("", true));
}

#[test]
fn preview_supports_incomplete_drafts_but_checks_the_entire_ancestor_path() {
    let groups = Collection::default()
        .with_group(group("office", vec![app(1), app(2)]))
        .unwrap()
        .with_group(group("work", vec![child("office"), app(3)]))
        .unwrap()
        .with_group(group("outer", vec![child("work"), app(4)]))
        .unwrap()
        .with_group(group("other", vec![app(5), app(6)]))
        .unwrap();
    assert_eq!(
        groups
            .preview(&group("new", vec![child("office")]))
            .unwrap()
            .len(),
        2
    );
    assert_eq!(groups.parents("group:office").count(), 2);
    for (id, reason) in [("work", "循环"), ("other", "超过 3 层")] {
        let candidate = group("office", vec![child(id), app(2)]);
        let error = groups.preview(&candidate).unwrap_err();
        assert!(
            std::error::Error::source(&error)
                .unwrap()
                .to_string()
                .contains(reason)
        );
        assert!(groups.with_group(candidate).is_err());
    }
}
