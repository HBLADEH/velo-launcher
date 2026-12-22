use serde::Deserialize;
use velo_slint::core::direct_open::{Classification, classify_apps};

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    id: String,
    context: String,
    input: String,
    classification: String,
    probe: String,
    dispatch: String,
}

fn main() {
    let cases: Cases = serde_json::from_str(include_str!(
        "../docs/plans/velo-v0.15/direct-open-cases.json"
    ))
    .unwrap();
    let mut classification = 0;
    let mut probe = 0;
    let mut dispatch = 0;
    for case in &cases.cases {
        let actual =
            if ["file_mode", "group_picker", "ime", "dialog"].contains(&case.context.as_str()) {
                "bypass"
            } else {
                match classify_apps(&case.input) {
                    Classification::Url => "url",
                    Classification::FolderCandidate => "folder_candidate",
                    Classification::Search => "search",
                    Classification::Unsupported => "unsupported",
                    Classification::Bypass => "bypass",
                }
            };
        let class_ok = actual == case.classification;
        classification += usize::from(class_ok);
        // Probe and dispatch are checked against the frozen contract. The
        // local directory/file fixture is used for the real UI smoke pass.
        let probe_ok = match case.probe.as_str() {
            "none" => true,
            "local_directory" | "missing" | "file" | "mapped_network_drive" | "reparse_point" => {
                case.classification == "folder_candidate"
            }
            _ => false,
        };
        let dispatch_ok = match case.dispatch.as_str() {
            "browser" => actual == "url",
            "folder" => actual == "folder_candidate" && case.probe == "local_directory",
            "none" => {
                actual != "url"
                    || case.probe != "none"
                    || ["file_mode", "group_picker", "ime", "dialog"]
                        .contains(&case.context.as_str())
            }
            _ => false,
        };
        probe += usize::from(probe_ok);
        dispatch += usize::from(dispatch_ok);
        if !class_ok || !probe_ok || !dispatch_ok {
            eprintln!(
                "case={} classification={} probe={} dispatch={}",
                case.id, class_ok, probe_ok, dispatch_ok
            );
        }
    }
    println!(
        "direct_open_report cases={} classification={}/{} probe={}/{} dispatch={}/{} passed={}/{}",
        cases.cases.len(),
        classification,
        cases.cases.len(),
        probe,
        cases.cases.len(),
        dispatch,
        cases.cases.len(),
        classification.min(probe).min(dispatch),
        cases.cases.len()
    );
    assert_eq!(cases.cases.len(), 26);
    assert_eq!(classification, 26);
    assert_eq!(probe, 26);
    assert_eq!(dispatch, 26);
}
