#[path = "../../../crates/app/src/windows_observation.rs"]
mod observation;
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
    let summary = observation::observe(row.clone(), None).unwrap();
    assert!(
        summary.contains("LiteCounter") && !summary.contains("FixtureSecret"),
        "{summary}"
    );
    println!(
        "PASS visible controls {} bytes, excluded password",
        summary.len()
    );
    assert!(observation::observe(row.clone(), Some("Absent".into())).is_err());
    assert!(observation::observe(row.clone(), Some("Duplicate".into())).is_err());
    println!("PASS absent and ambiguous targets rejected");
    observation::observe(row.clone(), Some("LiteCounter".into())).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(observation::observe(row, None).is_err());
    assert_eq!(
        observation::Target::find(id).unwrap().title,
        format!("{target}_1")
    );
    println!("PASS stale window rejected, clicked once");
}
