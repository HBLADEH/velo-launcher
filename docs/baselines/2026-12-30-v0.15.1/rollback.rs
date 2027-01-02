//! Isolated v0.15.0 -> WL08 -> v0.15.0 round trip, no Velo UI or real apps.
use std::{error::Error, fs, path::PathBuf};
use velo_slint::core::{launch_groups, storage};
const FILE: &str = "launch-groups.json";

fn main() -> Result<(), Box<dyn Error>> {
    let base = PathBuf::from(std::env::args_os().nth(1).ok_or("missing test directory")?);
    #[cfg(not(wl08))]
    let create = std::env::args().nth(2).as_deref() == Some("create");
    #[cfg(not(wl08))]
    if create {
        fs::create_dir(&base)?;
        fs::write(base.join("wl08-fixture"), b"synthetic")?;
    }
    assert_eq!(fs::read(base.join("wl08-fixture"))?, b"synthetic");
    for version in [1, 2] {
        let dir = base.join(format!("v{version}"));
        let file = dir.join(FILE);
        let original = dir.join("original.json");
        #[cfg(not(wl08))]
        if create {
            use launch_groups::{Group, Member, Target};
            fs::create_dir(&dir)?;
            storage::write(
                &dir.join("config.json"),
                &velo_slint::core::config::Config::default(),
            )?;
            let mut members: Vec<_> = ["a", "b"]
                .map(|id| Member {
                    app_id: id.into(),
                    display_name: id.into(),
                    ..Member::default()
                })
                .into();
            if version == 2 {
                members.push(Member {
                    target: Target::Url {
                        member_id: "link".into(),
                        url: "https://example.org/".into(),
                    },
                    display_name: "test".into(),
                    ..Member::default()
                });
            }
            let group = Group {
                id: "group:pair".into(),
                name: "test".into(),
                members,
                ..Group::default()
            };
            let saved = launch_groups::open(&dir)?.update(|c| c.with_group(group))?;
            assert_eq!(saved.version, version);
            fs::copy(storage::backup_settings(&dir)?.join(FILE), &original)?;
        } else {
            let v3 = dir.join("import");
            let saved_bytes = fs::read(v3.join(FILE))?;
            assert!(launch_groups::open(&v3).is_err());
            assert_eq!(fs::read(v3.join(FILE))?, saved_bytes);
            let old = launch_groups::open(&dir)?.snapshot()?;
            assert_eq!(old.version, version);
            assert_eq!(old.groups[0].members.len(), version as usize + 1);
            assert_eq!(fs::read(&file)?, fs::read(&original)?);
        }
        #[cfg(wl08)]
        {
            use velo_slint::core::group_layout::*;
            let store = launch_groups::open(&dir)?;
            let mut group = store.snapshot()?.groups[0].clone();
            group.layout = Some(WindowLayout {
                enabled: true,
                move_existing: true,
                restore_z_order: true,
                unknown: Default::default(),
                windows: vec![WindowPlacementRecord {
                    app_id: "a".into(),
                    monitor_key: "test".into(),
                    primary: true,
                    work_px: RectPx(0, 0, 1920, 1040),
                    dpi: 96,
                    normal_px: RectPx(0, 0, 960, 1040),
                    relative_bp: RelativeBp(0, 0, 5000, 10000),
                    show: ShowState::Normal,
                    z_rank: 0,
                    unknown: Default::default(),
                }],
            });
            let new = store.update(|c| c.with_group(group))?;
            assert_eq!(new.version, 3);
            let backup = storage::backup_settings(&dir)?;
            let import = dir.join("import");
            fs::create_dir(&import)?;
            for name in ["config.json", FILE] {
                fs::copy(backup.join(name), import.join(name))?;
                assert_eq!(fs::read(import.join(name))?, fs::read(dir.join(name))?);
            }
            assert_eq!(launch_groups::open(&import)?.snapshot()?, new);
            let mut originals = Vec::new();
            for item in fs::read_dir(dir.join("backups"))? {
                let path = item?.path();
                if path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("launch-groups-v{version}-"))
                {
                    originals.push(path);
                }
            }
            assert_eq!(originals.len(), 1);
            assert_eq!(fs::read(&originals[0])?, fs::read(original)?);
            drop(store);
            fs::copy(&originals[0], file)?;
        }
        println!("v{version} OK");
    }
    Ok(())
}
