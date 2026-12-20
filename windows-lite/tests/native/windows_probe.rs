#[path = "../../../crates/app/src/windows_observation.rs"]
mod observation;
use observation::{Request, Scene, inspect, run};
fn index(s: &Scene, label: &str) -> usize {
    let view = s.report(None);
    let row = view
        .lines()
        .find(|l| l.ends_with(label))
        .unwrap_or_else(|| panic!("{label} missing {view}"));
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
    let mut initial = inspect(&row).unwrap();
    let summary = initial.report(None);
    println!("FULL {}", summary.replace('\n', "|"));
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
    assert!(initial.action(n, true).is_err());
    assert!(initial.action(0, false).is_err());
    run(&row, Request::Act(&initial, n, None)).unwrap();
    let pause = || std::thread::sleep(std::time::Duration::from_millis(200));
    pause();
    let checked = inspect(&row).unwrap();
    let delta = checked.report(Some(&inspect_baseline));
    println!("DELTA {}", delta.replace('\n', "|"));
    assert!(delta.contains("checkbox checked") && !delta.contains("Duplicate"));
    assert!(run(&row, Request::Act(&initial, n, None)).is_err());
    println!("PASS stale state, wrong action, missing and ambiguous controls rejected");
    run(
        &row,
        Request::Act(&checked, index(&checked, "Choice"), None),
    )
    .unwrap();
    pause();
    let selected = inspect(&row).unwrap();

    assert!(selected.report(None).contains("radio selected"));
    println!("PASS radio selected");
    {
        let line = selected
            .report(None)
            .lines()
            .find(|l| l.contains(" edit "))
            .unwrap()
            .to_string();
        let edit = line[1..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        run(&row, Request::Act(&selected, edit, Some("LiteFill"))).unwrap();
        pause();
        let filled = inspect(&row).unwrap().report(None);
        assert!(filled.contains("InputOK") && !filled.contains("LiteFill"));
        println!("PASS replaced labelled field, did not echo value");
    }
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
        assert!(run(&row, Request::Act(&scene, index, None)).is_err());
        println!("PASS expired state rejected after 31s");
    }
    run(&row, Request::Button("LiteCounter")).unwrap();
    pause();
    assert!(inspect(&row).is_err());
    assert_eq!(
        observation::Target::find(id).unwrap().title,
        format!("{target}_1")
    );
    println!("PASS stale window rejected, clicked once");
}
