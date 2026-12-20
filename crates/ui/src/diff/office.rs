//! Read-only Office Open XML previews. No files are extracted and we never open
//! external relationships, evaluate formulas, load embedded objects or invoke Office.

use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::{collections::BTreeMap, io::Read};

const MAX_XML: usize = 4 * 1024 * 1024;
const MAX_TEXT: usize = 96 * 1024;

/// Only ordinary single-disk ZIP archives are supported. Use the central directory
/// (also covers data descriptors) and inflate only the selected XML parts.
struct Package<'a> {
    data: &'a [u8],
    entries: BTreeMap<&'a str, &'a [u8]>,
    remaining: usize,
}

fn u16_at(bytes: &[u8], offset: usize) -> usize {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as usize
}

fn u32_at(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

impl<'a> Package<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            (22..=32 * 1024 * 1024).contains(&bytes.len()),
            "Invalid Office file size"
        );
        let end = (bytes.len().saturating_sub(65557)..=bytes.len() - 22)
            .rev()
            .find(|&i| {
                bytes[i..].starts_with(b"PK\x05\x06")
                    && i + 22 + u16_at(bytes, i + 20) == bytes.len()
            })
            .context("Missing ZIP directory")?;
        let footer = &bytes[end..];
        let count = u16_at(footer, 10);
        ensure!(
            count <= 4096 && count == u16_at(footer, 8) && u32_at(footer, 4) == 0,
            "Unsupported ZIP directory"
        );
        let start = u32_at(footer, 16);
        ensure!(
            start <= end && end - start == u32_at(footer, 12),
            "Invalid ZIP directory size"
        );
        let mut directory = &bytes[start..end];
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let record = directory.get(..46).context("Short ZIP record")?;
            ensure!(record.starts_with(b"PK\x01\x02"), "Invalid ZIP record");
            let name_end = 46 + u16_at(record, 28);
            let name =
                std::str::from_utf8(directory.get(46..name_end).context("Invalid ZIP name")?)?;
            ensure!(entries.insert(name, record).is_none(), "Duplicate ZIP part");
            directory = directory
                .get(name_end + u16_at(record, 30) + u16_at(record, 32)..)
                .context("Truncated ZIP record")?;
        }
        ensure!(directory.is_empty(), "Unrecognized ZIP entries");
        Ok(Self {
            data: &bytes[..start],
            entries,
            remaining: 12 * 1024 * 1024,
        })
    }

    fn xml(&mut self, name: &str) -> Result<String> {
        let record = self.entries.get(name).context("Missing Office part")?;
        let size = u32_at(record, 24);
        ensure!(
            size <= MAX_XML && size <= self.remaining,
            "Office preview exceeds XML limit"
        );
        self.remaining -= size;
        let local = self
            .data
            .get(u32_at(record, 42)..)
            .context("Invalid ZIP offset")?;
        ensure!(
            local.len() >= 30
                && local.starts_with(b"PK\x03\x04")
                && u16_at(record, 8) & 1 == 0
                && local[6..10] == record[8..12],
            "Invalid or encrypted part"
        );
        let name_end = 30 + u16_at(local, 26);
        ensure!(
            local.get(30..name_end) == Some(name.as_bytes()),
            "Mismatched ZIP name"
        );
        let compressed = local
            .get(name_end + u16_at(local, 28)..)
            .and_then(|bytes| bytes.get(..u32_at(record, 20)))
            .context("Truncated ZIP data")?;
        let mut xml = Vec::with_capacity(size);
        match u16_at(record, 10) {
            0 if compressed.len() == size => xml.extend(compressed),
            8 => {
                flate2::read::DeflateDecoder::new(compressed)
                    .take(size as u64 + 1)
                    .read_to_end(&mut xml)?;
            }
            _ => bail!("Unsupported ZIP compression"),
        }
        ensure!(
            xml.len() == size && crc32fast::hash(&xml) as usize == u32_at(record, 16),
            "Invalid Office XML data"
        );
        Ok(String::from_utf8(xml)?)
    }
}

fn parse(xml: &str) -> Result<Document<'_>> {
    Ok(Document::parse_with_options(
        xml,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
            entity_resolver: None,
        },
    )?)
}

fn rich_text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.has_tag_name("t"))
        .filter_map(|n| n.text())
        .collect()
}

fn sheet(doc: &Document<'_>, strings: &[String], out: &mut String) {
    let root = doc.root_element();
    // A difference array also handles overlapping column ranges in linear time.
    let mut hidden = Vec::<i32>::new();
    for col in root
        .descendants()
        .filter(|n| n.has_tag_name("col") && matches!(n.attribute("hidden"), Some("true" | "1")))
    {
        let index = |name| col.attribute(name).and_then(|s| s.parse::<usize>().ok());
        if let (Some(lo), Some(hi)) = (index("min"), index("max"))
            && (1..=16384).contains(&lo)
            && hi >= lo
        {
            hidden.resize(16386, 0);
            hidden[lo] += 1;
            hidden[hi.min(16384) + 1] -= 1;
        }
    }
    for i in 1..hidden.len() {
        hidden[i] += hidden[i - 1];
    }
    let rows = root
        .children()
        .find(|n| n.has_tag_name("sheetData"))
        .unwrap_or(root);
    for row in rows.children().filter(|n| n.has_tag_name("row")) {
        if out.len() >= MAX_TEXT {
            return;
        }
        if matches!(row.attribute("hidden"), Some("1" | "true")) {
            continue;
        }
        out.push('\n');
        let mut column = 0usize;
        for node in row.children().filter(|n| n.has_tag_name("c")) {
            if !hidden.is_empty() {
                column = node
                    .attribute("r")
                    .map_or(column.saturating_add(1), |address| {
                        address
                            .bytes()
                            .take_while(u8::is_ascii_alphabetic)
                            .take(4)
                            .fold(0usize, |v, b| {
                                v * 26 + (b.to_ascii_uppercase() - b'A' + 1) as usize
                            })
                    });
                if column == 0 || hidden.get(column) != Some(&0) {
                    continue;
                }
            }
            if out.len() >= MAX_TEXT {
                return;
            }
            let value = node
                .children()
                .find(|n| n.has_tag_name("v"))
                .and_then(|n| n.text());
            let inline;
            let value = match node.attribute("t") {
                Some("s") => value
                    .and_then(|s| strings.get(s.parse::<usize>().ok()?))
                    .map(String::as_str),
                Some("inlineStr") => {
                    inline = rich_text(node);
                    Some(inline.as_str())
                }
                Some("b") => value.map(|v| if v == "1" { "TRUE" } else { "FALSE" }),
                _ => value,
            };
            if let Some(value) = value {
                if let Some(address) = node.attribute("r") {
                    out.push_str(address);
                    out.push(' ');
                }
                out.push_str(value);
                out.push_str("    ");
            }
        }
    }
}

/// Resolve relationship IDs only against numbered parts already in the ZIP. The
/// manifest supplies presentation order and workbook labels, never a file to open.
fn parts<'a>(package: &mut Package<'a>, spreadsheet: bool) -> Result<Vec<(String, &'a str)>> {
    let (root, manifest, tag, prefix, label) = if spreadsheet {
        (
            "xl",
            "workbook.xml",
            "sheet",
            "xl/worksheets/sheet",
            "シート",
        )
    } else {
        (
            "ppt",
            "presentation.xml",
            "sldId",
            "ppt/slides/slide",
            "スライド",
        )
    };
    let numbered: BTreeMap<_, _> = package
        .entries
        .keys()
        .filter_map(|&name| {
            let index = name
                .strip_prefix(prefix)?
                .strip_suffix(".xml")?
                .parse::<u32>()
                .ok()?;
            Some((index, name))
        })
        .collect();
    let path = format!("{root}/{manifest}");
    if !package.entries.contains_key(path.as_str()) {
        return Ok(numbered
            .into_iter()
            .take(65)
            .map(|(i, name)| (format!("{label} {i}"), name))
            .collect());
    }
    let xml = package.xml(&path)?;
    let relationships = package.xml(&format!("{root}/_rels/{manifest}.rels"))?;
    let rels = parse(&relationships)?;
    let mut targets = BTreeMap::new();
    for rel in rels
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Relationship"))
    {
        if !matches!(rel.attribute("TargetMode"), None | Some("Internal")) {
            continue;
        }
        if let (Some(id), Some(target)) = (rel.attribute("Id"), rel.attribute("Target")) {
            let full = target
                .strip_prefix('/')
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{root}/{target}"));
            if let Some(index) = full
                .strip_prefix(prefix)
                .and_then(|s| s.strip_suffix(".xml"))
                .and_then(|s| s.parse::<u32>().ok())
                && let Some(&name) = numbered.get(&index)
                && name == full
            {
                targets.insert(id, name);
            }
        }
    }
    let mut ordered = Vec::new();
    for item in parse(&xml)?.descendants().filter(|n| n.has_tag_name(tag)) {
        if !matches!(item.attribute("state"), None | Some("visible")) {
            continue;
        }
        let id = item
            .attributes()
            .find(|a| a.name() == "id" && a.namespace().is_some());
        if let Some(&name) = id.and_then(|a| targets.get(a.value())) {
            let title = item.attribute("name").unwrap_or_default();
            ordered.push((format!("{label} {}  {title}", ordered.len() + 1), name));
            if ordered.len() > 64 {
                break;
            }
        }
    }
    Ok(ordered)
}

fn paragraphs(doc: &Document<'_>, out: &mut String) {
    let mut skip = std::collections::HashSet::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        let hide = match n.tag_name().name() {
            "vanish" | "webHidden" => !n
                .attributes()
                .any(|a| a.name() == "val" && matches!(a.value(), "0" | "false" | "off")),
            "cNvPr" => matches!(n.attribute("hidden"), Some("1" | "true")),
            "del" | "moveFrom" => {
                skip.insert(n.id());
                false
            }
            _ => false,
        };
        if hide && let Some(target) = n.parent().and_then(|p| p.parent()) {
            skip.insert(target.id());
        }
    }
    let mut skip_end = 0;
    for node in doc.descendants().filter(|n| n.is_element()) {
        if node.range().start < skip_end {
            continue;
        }
        if skip.contains(&node.id()) {
            skip_end = node.range().end;
            continue;
        }
        if out.len() >= MAX_TEXT {
            break;
        }
        match node.tag_name().name() {
            "p" | "br" | "cr" => out.push('\n'),
            "tab" => out.push('\t'),
            "t" => out.push_str(node.text().unwrap_or_default()),
            _ => {}
        }
    }
}

pub(super) fn preview(path: &str, bytes: &[u8]) -> Result<String> {
    let mut package = Package::open(bytes)?;
    let mut out = String::new();
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if ext.eq_ignore_ascii_case("docx") {
        paragraphs(&parse(&package.xml("word/document.xml")?)?, &mut out);
    } else {
        let spreadsheet = ext.eq_ignore_ascii_case("xlsx");
        ensure!(
            spreadsheet || ext.eq_ignore_ascii_case("pptx"),
            "Unsupported Office format"
        );
        let mut strings = Vec::new();
        if spreadsheet && package.entries.contains_key("xl/sharedStrings.xml") {
            let xml = package.xml("xl/sharedStrings.xml")?;
            strings = parse(&xml)?
                .root_element()
                .children()
                .filter(|n| n.has_tag_name("si"))
                .map(rich_text)
                .collect();
        }
        for (i, (label, name)) in parts(&mut package, spreadsheet)?.into_iter().enumerate() {
            if i >= 64 || out.len() >= MAX_TEXT {
                out.push_str("\n…（以下省略）");
                break;
            }
            let xml = package.xml(name)?;
            let doc = parse(&xml)?;
            if matches!(doc.root_element().attribute("show"), Some("0" | "false")) {
                continue;
            }
            out.push_str(&format!("\n\n{label}\n"));
            if spreadsheet {
                sheet(&doc, &strings, &mut out);
            } else {
                paragraphs(&doc, &mut out);
            }
        }
    }
    if out.len() >= MAX_TEXT {
        out.truncate(out.floor_char_boundary(MAX_TEXT));
        out.push_str("\n…（以下省略）");
    }
    ensure!(!out.trim().is_empty(), "No preview text");
    Ok(out.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::preview;
    use std::io::Write as _;

    // Build small, standard deflated archives so the tests cover the actual byte boundary.
    fn package(files: &[(&str, &str)]) -> Vec<u8> {
        let mut data = Vec::new();
        let mut directory = Vec::new();
        for &(path, xml) in files {
            let mut deflater = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
            deflater.write_all(xml.as_bytes()).unwrap();
            let packed = deflater.finish().unwrap();
            let mut header = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0];
            header.extend(crc32fast::hash(xml.as_bytes()).to_le_bytes());
            header.extend((packed.len() as u32).to_le_bytes());
            header.extend((xml.len() as u32).to_le_bytes());
            header.extend((path.len() as u16).to_le_bytes());
            header.extend([0; 2]);
            directory.extend(b"PK\x01\x02\x14\x00");
            directory.extend(&header);
            directory.extend([0; 10]);
            directory.extend((data.len() as u32).to_le_bytes());
            directory.extend(path.as_bytes());
            data.extend(b"PK\x03\x04");
            data.extend(header);
            data.extend(path.as_bytes());
            data.extend(packed);
        }
        let offset = data.len() as u32;
        data.extend(&directory);
        data.extend(b"PK\x05\x06");
        data.extend([0; 4]);
        data.extend((files.len() as u16).to_le_bytes().repeat(2));
        data.extend((directory.len() as u32).to_le_bytes());
        data.extend(offset.to_le_bytes());
        data.extend([0; 2]);
        data
    }

    #[test]
    fn skips_explicitly_hidden_office_content() {
        let word = package(&[(
            "word/document.xml",
            r#"<doc><p><r><rPr><vanish/></rPr><t>hidden</t></r><t>visible</t></p></doc>"#,
        )]);
        assert_eq!(preview("a.docx", &word).unwrap(), "visible");
        let slide = package(&[(
            "ppt/slides/slide1.xml",
            r#"<sld><sp><nvSpPr><cNvPr hidden="1"/></nvSpPr><p><t>hidden</t></p></sp><t>visible</t></sld>"#,
        )]);
        let book = package(&[(
            "xl/worksheets/sheet1.xml",
            r#"<worksheet><cols><col min="26" max="27" hidden="1"/></cols><row><c r="AA1"><v>hidden</v></c><c><v>visible</v></c></row></worksheet>"#,
        )]);
        for text in [
            preview("a.pptx", &slide).unwrap(),
            preview("a.xlsx", &book).unwrap(),
        ] {
            assert!(text.contains("visible") && !text.contains("hidden"));
        }
    }

    #[test]
    fn docx_reads_only_visible_text_and_preserves_runs_and_paragraphs() {
        let bytes = package(&[
            (
                "word/document.xml",
                r#"<w:document xmlns:w="word"><w:p><w:r><w:t>日本語</w:t></w:r><w:t> &amp; text</w:t></w:p><w:p><w:instrText>LINK</w:instrText><w:t>End</w:t></w:p></w:document>"#,
            ),
            ("word/vbaProject.bin", "macro"),
            ("../word/document.xml", "ignore"),
        ]);
        assert_eq!(preview("memo.DOCX", &bytes).unwrap(), "日本語 & text\nEnd");
        assert!(preview("memo.docm", &bytes).is_err());
    }

    #[test]
    fn slides_are_ordered_numerically_and_exclude_notes() {
        let bytes = package(&[
            ("ppt/slides/slide10.xml", "<sld><p><t>Last</t></p></sld>"),
            ("ppt/slides/slide2.xml", "<sld><p><t>First</t></p></sld>"),
            ("ppt/notesSlides/notesSlide1.xml", "<t>Notes</t>"),
        ]);
        let text = preview("deck.pptx", &bytes).unwrap();
        assert!(text.find("First").unwrap() < text.find("Last").unwrap());
        assert!(!text.contains("Notes"));
    }

    #[test]
    fn manifest_orders_slides_and_excludes_external_and_unlisted_parts() {
        let bytes = package(&[
            (
                "ppt/presentation.xml",
                r#"<presentation xmlns:r="rel"><sldIdLst><sldId id="256" r:id="r2"/><sldId id="257" r:id="r1"/><sldId r:id="r3"/></sldIdLst></presentation>"#,
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                r#"<Relationships><Relationship Id="r1" Target="slides/slide1.xml"/><Relationship Id="r2" Target="slides/slide2.xml"/><Relationship Id="r3" Target="slides/slide3.xml" TargetMode="External"/></Relationships>"#,
            ),
            ("ppt/slides/slide1.xml", "<sld><p><t>Last</t></p></sld>"),
            ("ppt/slides/slide2.xml", "<sld><p><t>First</t></p></sld>"),
            ("ppt/slides/slide3.xml", "<sld><t>External</t></sld>"),
            ("ppt/slides/slide4.xml", "<sld><t>Orphan</t></sld>"),
        ]);
        let text = preview("deck.pptx", &bytes).unwrap();
        assert!(text.find("First").unwrap() < text.find("Last").unwrap());
        assert!(!text.contains("External") && !text.contains("Orphan"));
    }

    #[test]
    fn workbook_labels_visible_sheets_and_ignores_hidden_data() {
        let bytes = package(&[
            (
                "xl/workbook.xml",
                r#"<workbook xmlns:r="rel"><sheets><sheet name="合計" r:id="r1"/><sheet name="Private" state="hidden" r:id="r2"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="r1" Target="/xl/worksheets/sheet1.xml"/><Relationship Id="r2" Target="worksheets/sheet2.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData><row><c><v>45</v></c></row><row hidden=\"1\"><c><v>901</v></c></row></sheetData></worksheet>",
            ),
            (
                "xl/worksheets/sheet2.xml",
                "<worksheet><row><c><v>999</v></c></row></worksheet>",
            ),
        ]);
        let text = preview("book.xlsx", &bytes).unwrap();
        assert!(text.contains("合計") && text.contains("45"));
        assert!(!text.contains("999") && !text.contains("901"));
    }

    #[test]
    fn spreadsheet_shows_shared_inline_and_cached_values_with_addresses() {
        let bytes = package(&[
            (
                "xl/sharedStrings.xml",
                "<sst><si><r><t>Total</t></r></si></sst>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><row><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>USD</t></is></c><c r="D1"><f>CALL("external")</f><v>45</v></c></row></worksheet>"#,
            ),
        ]);
        let text = preview("book.XLSX", &bytes).unwrap();
        for part in ["A1", "Total", "B1", "USD", "D1", "45"] {
            assert!(text.contains(part), "{text}");
        }
        assert!(!text.contains("CALL"));
    }

    #[test]
    fn rejects_truncated_packages_dtds_and_large_xml_even_when_size_is_forged() {
        let file = "word/document.xml";
        let mut bytes = package(&[(file, "<p><t>Safe</t></p>")]);
        bytes.pop();
        assert!(preview("a.docx", &bytes).is_err());
        let dtd = r#"<!DOCTYPE doc [<!ENTITY x SYSTEM "file:///nothing">]><p><t>&x;</t></p>"#;
        assert!(preview("a.docx", &package(&[(file, dtd)])).is_err());
        let large = format!("<p><t>{}</t></p>", "a".repeat(5 * 1024 * 1024));
        let mut bytes = package(&[(file, &large)]);
        assert!(preview("a.docx", &bytes).is_err());
        let central = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        bytes[central + 24..central + 28].copy_from_slice(&10u32.to_le_bytes());
        bytes[22..26].copy_from_slice(&10u32.to_le_bytes());
        assert!(preview("a.docx", &bytes).is_err());
    }
}
