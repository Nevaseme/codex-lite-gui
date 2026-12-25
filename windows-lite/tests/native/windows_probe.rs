#[path = "../../../crates/app/src/windows_observation.rs"]
mod observation;
use observation::{Operation, Request, Scene, act, inspect, run};
fn index(s: &Scene, label: &str) -> usize {
    let view = s.report(None);
    let row = view
        .lines()
        .find(|l| l.ends_with(label))
        .unwrap_or_else(|| panic!("{label} missing {view}"));
    row[1..].split_whitespace().next().unwrap().parse().unwrap()
}
fn edit_index(scene: &Scene, label: &str) -> usize {
    let report = scene.report(None);
    let mut rows = report.lines().filter(|line| line.contains(" edit ") && line.ends_with(&format!(" {label}")));
    let row = rows.next().unwrap_or_else(|| panic!("edit {label} missing {report}"));
    assert!(rows.next().is_none(), "ambiguous field");
    row[1..].split_whitespace().next().unwrap().parse().unwrap()
}
struct Caption(std::sync::atomic::AtomicUsize);
impl observation::LocalAnnotator for Caption {
    fn describe(&self, nodes: &[&observation::Node]) -> anyhow::Result<Vec<(usize, String)>> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(
            nodes
                .iter()
                .all(|n| !n.name.contains("FixtureSecret") && !n.name.contains("NeverReadThis"))
        );
        Ok(vec![
            (0, "wrong".into()),
            (1, "counter".into()),
            (1, "dup".into()),
            (2, "bad\nline".into()),
            (3, "x".repeat(49)),
            (999, "absent".into()),
        ])
    }
}
fn main() {
    let target = std::env::args().nth(1).unwrap();
    let list = observation::list().unwrap();
    let id = list
        .lines()
        .find_map(|l| {
            let (k, name) = l.split_once(' ')?;
            (name == target).then_some(k)
        })
        .unwrap();
    let row = observation::Target::find(id).unwrap();
    assert_eq!(observation::Target::by_title(&target).unwrap().as_ref(), Some(&row));
    assert!(observation::Target::by_title(&target[..8]).unwrap().is_none());
    assert!(observation::Target::unique_title(vec![row.clone(), row.clone()], &target).is_none());
    println!("PASS exact title resolves the same window, partial and ambiguous names rejected");
    let mut initial = inspect(&row).unwrap();
    let summary = initial.report(None);
    println!("FULL {}", summary.replace('\n', "|"));
    assert!(summary.contains("scroll 0%") && summary.contains(" status "));
    assert!(
        initial
            .action(index(&initial, "FixtureStatus"), &Operation::Act)
            .is_err()
    );
    assert!(
        summary.contains("LiteCounter")
            && !summary.contains("FixtureSecret")
            && !summary.contains("NeverReadThis")
    );
    let mut again = inspect(&row).unwrap();
    let same = again.report(Some(&initial));
    assert!(same.ends_with("unchanged"));
    println!(
        "PASS full {} bytes, unchanged {} bytes",
        summary.len(),
        same.len()
    );
    assert!(run(&row, Request::Button("Absent")).is_err());
    assert!(run(&row, Request::Button("Duplicate")).is_err());
    let inspect_baseline = inspect(&row).unwrap();
    let caption = Caption(Default::default());
    initial.annotate(Some(&caption), None);
    again.annotate(Some(&caption), Some(&initial));
    assert_eq!(caption.0.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert_eq!(initial.report(None).matches("[local:").count(), 1);
    assert!(again.report(None).contains("[local: counter]"));
    assert!(again.report(Some(&initial)).ends_with("unchanged"));
    assert_eq!(initial.window(), &row);
    println!("PASS local caption validation and reuse without model inference");
    let n = index(&initial, "UseLite");
    assert!(initial.action(n, &Operation::Fill("bad".into())).is_err());
    assert!(initial.action(n, &Operation::FillAndCheck("bad".into())).is_err());
    assert!(initial.action(0, &Operation::Act).is_err());
    let (delta, checked) = act(&inspect_baseline, n, &Operation::ActAndCheck, None).unwrap();
    let checked = checked.unwrap();
    assert_ne!(checked.token(), inspect_baseline.token());
    let pause = || std::thread::sleep(std::time::Duration::from_millis(200));
    println!("DELTA {}", delta.replace('\n', "|"));
    assert!(delta.contains("checkbox checked") && !delta.contains("Duplicate"));
    assert!(act(&initial, n, &Operation::ActAndCheck, None).is_err());
    println!("PASS stale state, wrong action, missing and ambiguous controls rejected");
    assert!(
        act(&checked, index(&checked, "Choice"), &Operation::Act, None)
            .unwrap()
            .1
            .is_none()
    );
    pause();
    let selected = inspect(&row).unwrap();

    assert!(selected.report(None).contains("radio selected"));
    println!("PASS radio selected");
    {
        let edit = edit_index(&selected, "Query");
        assert!(act(&selected, edit, &Operation::ActAndCheck, None).is_err());
        assert!(
            act(&selected, edit, &Operation::Fill("LiteFill".into()), None)
                .unwrap()
                .1
                .is_none()
        );
        pause();
        let filled = inspect(&row).unwrap().report(None);
        assert!(filled.contains("InputOK") && !filled.contains("LiteFill"));
        println!("PASS replaced labelled field, did not echo value");
    }
    let delayed = inspect(&row).unwrap();
    let (change, observed) = act(&delayed, index(&delayed, "Delayed"), &Operation::ActAndCheck, None).unwrap();
    assert!(change.contains("ResultReady1"), "late result missing: {change}");
    assert!(observed.unwrap().report(None).contains("ResultReady1"));
    println!("PASS delayed change returned after a single invocation");
    let start = inspect(&row).unwrap();
    let list = index(&start, "FixtureList");
    assert!(act(&start, n, &Operation::ScrollDown, None).is_err());
    assert!(act(&start, list, &Operation::Act, None).is_err());
    assert!(act(&start, list, &Operation::ScrollUp, None).is_err());
    let (moved, down) = act(&start, list, &Operation::ScrollDown, None).unwrap();
    let down = down.unwrap();
    println!("SCROLL {}", moved.replace('\n', "|"));
    assert!(moved.contains("FixtureList") && !moved.contains("Duplicate"));
    assert!(!down.report(None).contains("scroll 0%"));
    assert!(act(&start, list, &Operation::ScrollDown, None).is_err());
    let (_, up) = act(
        &down,
        index(&down, "FixtureList"),
        &Operation::ScrollUp,
        None,
    )
    .unwrap();
    assert!(up.unwrap().report(Some(&start)).ends_with("unchanged"));
    println!("PASS scoped page down/up, wrong refs, top edge, stale scroll rejection");
    let snapshot = inspect(&row).unwrap();
    let (diff, refreshed) = act(
        &snapshot,edit_index(&snapshot,"FileName"),&Operation::FillAndCheck("報告 01".into()),None
    ).unwrap();
    let refreshed = refreshed.expect("new state after fill");
    assert_ne!(refreshed.token(), snapshot.token());
    assert!(!diff.contains("報告 01") && !refreshed.report(None).contains("報告 01"));
    println!("PASS fill_and_check returns fresh, redacted observation");
    pause();
    for (name,expected) in [("SaveAs","Saved"),("NewDocument","Empty"),("Reopen","Verified")] {
        let scene=inspect(&row).unwrap();
        act(&scene,index(&scene,name),&Operation::Act,None).unwrap();
        let mut matched=false;
        for _ in 0..15 {
            pause();
            let after=inspect(&row).unwrap().report(None);
            if after.contains(expected) {
                if expected=="Empty" {assert!(!after.contains("checkbox checked") && !after.contains("radio selected"));}
                if expected=="Verified" {assert!(after.contains("checkbox checked") && after.contains("radio selected"));}
                matched=true;
                break;
            }
        }
        assert!(matched,"could not confirm {name} → {expected}");
    }
    println!("PASS named save, clear and reopen with original values");
    let mut cache = observation::Cache::default();
    let token = selected.token();
    cache.save("one".into(), selected);
    assert!(cache.lookup("wrong", &token).is_err());
    assert!(
        cache
            .lookup("one", &token)
            .unwrap()
            .recall(n)
            .unwrap()
            .contains("UseLite")
    );
    cache.consume("one", &token).unwrap();
    assert!(cache.consume("one", &token).is_err());
    cache.clear();
    assert!(cache.lookup("one", &token).is_err());
    println!("PASS cross-chat rejection, single use and scoped recall");
    if std::env::var_os("LITE_TEST_EXPIRE").is_some() {
        let scene = inspect(&row).unwrap();
        let index = index(&scene, "UseLite");
        std::thread::sleep(std::time::Duration::from_secs(31));
        assert!(scene.recall(index).is_err());
        assert!(act(&scene, index, &Operation::ActAndCheck, None).is_err());
        println!("PASS expired state rejected after 31s");
    }
    let before = inspect(&row).unwrap();
    let (sent, next) = act(
        &before,
        index(&before, "LiteCounter"),
        &Operation::ActAndCheck,
        None,
    )
    .unwrap();
    assert!(sent.starts_with("Sent once.") && next.is_none());
    pause();
    assert!(inspect(&row).is_err());
    let renamed = observation::Target::find(id).unwrap();
    assert_eq!(renamed.title, format!("{target}_1"));
    run(&renamed, Request::Button("LiteCounter")).unwrap();
    pause();
    assert_eq!(
        observation::Target::find(id).unwrap().title,
        format!("{target}_2")
    );
    println!("PASS changed title rejected for follow-up, no repeat, named button clicked once");
}
