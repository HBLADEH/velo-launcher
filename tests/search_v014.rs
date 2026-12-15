use chrono::DateTime;
use serde::Deserialize;
use velo_slint::core::catalog::Catalog;
use velo_slint::core::config::Config;
use velo_slint::core::data::{ApplicationLibrary, History};
use velo_slint::core::model::AppItem;

#[derive(Deserialize)]
struct Fixture {
    schema: u32,
    setup: Setup,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Setup {
    single_app: bool,
    source: String,
    keywords: Vec<String>,
    manual_aliases: Vec<String>,
    history: History,
    pinned: bool,
    limit: i64,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    name: String,
    query: String,
    fuzzy: Vec<bool>,
    expect_hit: bool,
}

#[test]
fn application_search_satisfies_all_v014_fixture_cases() {
    let fixture: Fixture = serde_json::from_str(include_str!("fixtures/search-v014.json")).unwrap();
    assert_eq!(fixture.schema, 1);
    assert_eq!(fixture.cases.len(), 30);
    assert!(fixture.setup.single_app);
    assert!(fixture.setup.manual_aliases.is_empty());

    let mut config = Config {
        max_results: fixture.setup.limit,
        ..Config::default()
    };
    let library = ApplicationLibrary::empty();
    let mut checks = 0;
    for case in fixture.cases {
        let app = AppItem {
            id: case.id,
            name: case.name,
            pinned: fixture.setup.pinned,
            keywords: Some(fixture.setup.keywords.clone()),
            source: fixture.setup.source.clone(),
            ..AppItem::default()
        };
        let catalog = Catalog::new(std::slice::from_ref(&app), &library, &[]);
        for fuzzy in case.fuzzy {
            config.search.fuzzy = fuzzy;
            let result = catalog
                .search(
                    &case.query,
                    &config,
                    &fixture.setup.history,
                    DateTime::UNIX_EPOCH,
                )
                .unwrap();
            let expected = case.expect_hit.then_some(&app);
            assert!(
                result
                    .iter()
                    .map(|result| result.item.as_ref())
                    .eq(expected),
                "{} {:?} fuzzy={fuzzy}: {result:?}",
                app.id,
                case.query,
            );
            checks += 1;
        }
    }
    assert_eq!(checks, 54);
}
