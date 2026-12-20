//! Use the same renderer and parser as the Windows release, against local test files.
#[path = "../../../crates/ui/src/diff/office.rs"]
mod office;
#[path = "../../../crates/ui/src/diff/pdf.rs"]
mod pdf;

#[test]
fn packaged_slide() {
    let bytes = include_bytes!("../../../fixtures/media/deck.pptx");
    assert!(
        office::preview("deck.pptx", bytes)
            .unwrap()
            .contains("テスト資料")
    );
}

#[test]
#[ignore = "requires OfficeLive.ps1's isolated output"]
fn saved_office_file() {
    let path = std::path::PathBuf::from(std::env::var_os("LITE_OFFICE_FIXTURE").unwrap());
    let name = path.file_name().unwrap().to_str().unwrap();
    let text = office::preview(name, &std::fs::read(&path).unwrap()).unwrap();
    let checks = match name {
        "fixture.xlsx" => &["Items", "B2", "C2", "D2", "69", "other"][..],
        "fixture.docx" => &["unsaved", "変更済み", "final"][..],
        "fixture.pptx" => &["編集後", "other"][..],
        _ => panic!("unexpected input"),
    };
    assert!(checks.iter().all(|item| text.contains(item)));
    let bytes = std::fs::read(path.with_extension("pdf")).unwrap();
    let (first, pages) = pdf::render(&bytes, 1, 768, 1.).unwrap();
    assert!((1..=6).contains(&pages));
    if name == "fixture.pptx" {
        assert_eq!(pages, 2);
    }
    for page in 1..=pages {
        let next;
        let image = if page == 1 {
            &first
        } else {
            next = pdf::render(&bytes, page, 768, 1.).unwrap().0;
            &next
        };
        assert!(image.pixels().any(|pixel| pixel[0] < 180 && pixel[3] > 128));
    }
    println!("Verified {name} and {pages} nonempty PDF pages");
}
