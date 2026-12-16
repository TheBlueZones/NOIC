//! Extract plain text locally. Never follow links or unpack an archive into the user's workspace.
use roxmltree::{Document, Node};
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub const TEXT_LIMIT: usize = 1_000_000;
const XML_LIMIT: u64 = 16_000_000;
const LARGE: &str = "文档内容过大，请分段添加";
const INVALID: &str = "文档损坏、加密或格式不支持";

type Result<T> = std::result::Result<T, &'static str>;

pub fn extract(ext: &str, data: &[u8]) -> Result<String> {
    let text = match ext {
        "docx" | "xlsx" | "pptx" => office(ext, data)?,
        #[cfg(target_os = "macos")]
        "pdf" => pdf(data)?,
        #[cfg(target_os = "macos")]
        "doc" | "rtf" | "odt" | "html" => rich_text(ext, data)?,
        #[cfg(not(target_os = "macos"))]
        "pdf" | "doc" | "rtf" | "odt" => return Err(INVALID),
        _ => std::str::from_utf8(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data))
            .map_err(|_| "无法读取这种文件，请转为 UTF-8 文本或图片")?
            .to_owned(),
    };
    if text.len() > TEXT_LIMIT {
        Err(LARGE)
    } else if text.trim().is_empty() {
        Err("未找到可提取的文字，请改用截图")
    } else if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        Err("不支持的二进制文件")
    } else {
        Ok(text)
    }
}

#[cfg(target_os = "macos")]
fn pdf(bytes: &[u8]) -> Result<String> {
    use objc2::AnyThread;
    use objc2_foundation::NSData;
    use objc2_pdf_kit::PDFDocument;
    // PDFKit retains its data; the document and its pages never leave this worker.
    unsafe {
        let file = PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(bytes)).ok_or(INVALID)?;
        if file.isLocked() || !file.allowsCopying() {
            return Err("此 PDF 不允许提取文字");
        }
        let mut text = String::new();
        if file.pageCount() > 1000 {
            return Err(LARGE);
        }
        for i in 0..file.pageCount() {
            if let Some(s) = file.pageAtIndex(i).and_then(|page| page.string()) {
                text.push_str(&s.to_string());
                text.push('\n');
                if text.len() > TEXT_LIMIT {
                    return Err(LARGE);
                }
            }
        }
        Ok(text)
    }
}

#[cfg(target_os = "macos")]
fn rich_text(ext: &str, data: &[u8]) -> Result<String> {
    use std::io::{Seek, Write};
    use std::process::{Command, Stdio};
    let mut file = tempfile::tempfile().map_err(|_| INVALID)?;
    file.write_all(data).and_then(|()| file.rewind()).map_err(|_| INVALID)?;
    let output = Command::new("/usr/bin/textutil")
        .args([
            "-format", ext, "-noload", "-nostore", "-convert", "txt", "-stdin", "-stdout",
        ])
        .stdin(Stdio::from(file))
        .output()
        .map_err(|_| INVALID)?;
    if !output.status.success() {
        return Err(INVALID);
    }
    String::from_utf8(output.stdout).map_err(|_| INVALID)
}

fn read_xml(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str, left: &mut u64) -> Result<String> {
    let entry = zip.by_name(name).map_err(|_| INVALID)?;
    if entry.size() > *left {
        return Err(LARGE);
    }
    let mut text = String::new();
    let read = entry.take(*left + 1).read_to_string(&mut text).map_err(|_| INVALID)?;
    *left = left.checked_sub(read as u64).ok_or(LARGE)?;
    Ok(text)
}

fn runs(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.tag_name().name() == "t")
        .filter_map(|n| n.text())
        .collect()
}

fn sheet(xml: &Document<'_>, shared: &[String], out: &mut String) -> Result<()> {
    for row in xml.descendants().filter(|n| n.tag_name().name() == "row") {
        let mut column = 0;
        for cell in row.children().filter(|c| c.tag_name().name() == "c") {
            let number = cell
                .attribute("r")
                .unwrap_or("")
                .bytes()
                .take_while(u8::is_ascii_uppercase)
                .try_fold(0usize, |n, c| n.checked_mul(26)?.checked_add((c - b'A' + 1) as usize))
                .filter(|n| *n <= 16_384)
                .ok_or(INVALID)?;
            let next = number.max(column + 1);
            out.extend(std::iter::repeat_n('\t', next - column.max(1)));
            column = next;
            let value = cell
                .children()
                .find(|v| v.tag_name().name() == "v")
                .and_then(|v| v.text())
                .unwrap_or("");
            match cell.attribute("t") {
                Some("s") => {
                    let i = value.parse::<usize>().map_err(|_| INVALID)?;
                    out.push_str(shared.get(i).ok_or(INVALID)?);
                }
                Some("inlineStr") => out.push_str(&runs(cell)),
                _ => out.push_str(value),
            }
            if out.len() > TEXT_LIMIT {
                return Err(LARGE);
            }
        }
        out.push('\n');
    }
    Ok(())
}

fn office(ext: &str, data: &[u8]) -> Result<String> {
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| INVALID)?;
    let mut left = XML_LIMIT;
    let mut out = String::new();
    let mut shared = Vec::new();
    if ext == "xlsx" && zip.index_for_name("xl/sharedStrings.xml").is_some() {
        let text = read_xml(&mut zip, "xl/sharedStrings.xml", &mut left)?;
        let doc = Document::parse(&text).map_err(|_| INVALID)?;
        shared = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "si")
            .map(runs)
            .collect();
    }
    let mut entries = if ext == "docx" {
        vec![(1, "word/document.xml".to_string())]
    } else {
        let prefix = if ext == "xlsx" {
            "xl/worksheets/sheet"
        } else {
            "ppt/slides/slide"
        };
        zip.file_names()
            .filter_map(|s| {
                let index = s.strip_prefix(prefix)?.strip_suffix(".xml")?.parse::<u32>().ok()?;
                Some((index, s.to_string()))
            })
            .collect::<Vec<_>>()
    };
    entries.sort_unstable();
    for (index, name) in entries {
        let text = read_xml(&mut zip, &name, &mut left)?;
        let doc = Document::parse(&text).map_err(|_| INVALID)?;
        if ext == "xlsx" {
            let mut cells = String::new();
            sheet(&doc, &shared, &mut cells)?;
            if !cells.trim().is_empty() {
                out.push_str(&format!("[工作表 {index}]\n"));
                out.push_str(&cells);
            }
        } else {
            for node in doc.descendants().filter(Node::is_element) {
                match node.tag_name().name() {
                    "t" => out.push_str(node.text().unwrap_or("")),
                    "tab" => out.push('\t'),
                    "br" => out.push('\n'),
                    "p" if !out.is_empty() => out.push('\n'),
                    _ => {}
                }
            }
        }
        if out.len() > TEXT_LIMIT {
            return Err(LARGE);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn archive(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut file = ZipWriter::new(Cursor::new(vec![]));
        for &(name, text) in parts {
            file.start_file(name, SimpleFileOptions::default()).unwrap();
            file.write_all(text.as_bytes()).unwrap();
        }
        file.finish().unwrap().into_inner()
    }

    #[test]
    fn office_preserves_runs_breaks_and_missing_columns() {
        let doc = archive(&[(
            "word/document.xml",
            "<d><p><t>春</t><tab/><t>夏</t></p><p><t>秋</t></p></d>",
        )]);
        assert_eq!(extract("docx", &doc).unwrap(), "春\t夏\n秋");
        let slides = archive(&[
            ("ppt/slides/slide10.xml", "<p><t>后</t></p>"),
            ("ppt/slides/slide2.xml", "<p><t>前</t></p>"),
        ]);
        assert_eq!(extract("pptx", &slides).unwrap(), "前\n后");
        let sheet = archive(&[
            (
                "xl/worksheets/sheet1.xml",
                concat!(
                    "<sheet><row><c r='A1' t='s'><v>0</v></c><c r='C1'><v>42</v></c></row>",
                    "<row><c r='B2' t='inlineStr'><is><t>周二</t></is></c></row></sheet>"
                ),
            ),
            ("xl/sharedStrings.xml", "<sst><si><t>周一</t></si></sst>"),
        ]);
        assert!(extract("xlsx", &sheet).unwrap().ends_with("周一\t\t42\n\t周二\n"));
    }
    #[test]
    fn no_empty_or_binary_or_unbounded_text() {
        for (ext, data) in [("txt", &b"\x00foo"[..]), ("docx", b"bad"), ("csv", b" \n")] {
            assert!(extract(ext, data).is_err());
        }
        assert!(extract("txt", &vec![b'a'; TEXT_LIMIT + 1]).is_err());
        assert!(extract("xlsx", &archive(&[("xl/worksheets/sheet1.xml", "<sheet/>")])).is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn rich_text_is_extracted_locally() {
        assert!(extract("rtf", br"{\rtf1\ansi Hi\par there}").unwrap().contains("there"));
        assert!(extract("html", b"<div>Example</div>").unwrap().contains("Example"));
    }
}
