use super::*;
use std::io::Write;
use zip::{write::SimpleFileOptions, ZipWriter};

pub(super) fn fixture(
    ext: &str,
    parts: &[(&str, &[u8])],
) -> Result<Preview, Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let path = root.join(format!("test.{ext}"));
    let mut writer = ZipWriter::new(std::fs::File::create(&path)?);
    for &(name, bytes) in parts {
        writer.start_file(name, SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
    }
    writer.finish()?;
    Ok(load(&root, &path, 0, false)?)
}

#[test]
fn odf_counts_only_body_text() -> Result<(), Box<dyn std::error::Error>> {
    let xml = "<document><meta>skip</meta><body><text><h>标题</h>
        <p>A&amp;<span>🦀</span><s c='2'/>B</p></text></body></document>";
    for ext in ["odt", "ott"] {
        assert!(matches!(fixture(ext, &[("content.xml", xml.as_bytes())])?,
            Preview::Office(_, Some(8))));
    }
    Ok(())
}

#[test]
fn relationships_only_name_internal_parts() {
    let links = ooxml::relationships(
        r#"<Relationships>
      <Relationship Id="pic" Target="../media/p.png"/>
      <Relationship Id="sheet" Target="/xl/worksheets/sheet1.xml"/>
      <Relationship Id="outside" Target="../../../other"/>
      <Relationship Id="url" Target="https://invalid.example/"/>
      <Relationship Id="external" Target="../media/p.png" TargetMode="External"/>
    </Relationships>"#,
        "ppt/slides",
    );
    assert_eq!(links.len(), 2);
    assert_eq!(links["pic"], "ppt/media/p.png");
    assert_eq!(links["sheet"], "xl/worksheets/sheet1.xml");
}

#[test]
fn csv_keeps_source_editable_and_side_preview_scoped() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let path = root.join("report.CSV");
    std::fs::write(&path, "a,b\n1,2")?;
    assert!(matches!(load(&root, &path, 0, false)?, Preview::Text(_)));
    assert!(matches!(
        load_side(&root, &path, false)?,
        Preview::Spreadsheet(_)
    ));
    assert!(load_side(&root.join("other"), &path, false).is_err());
    Ok(())
}

#[test]
fn incomplete_office_packages_still_show_text() -> Result<(), Box<dyn std::error::Error>> {
    assert!(
        matches!(fixture("pptx",&[("ppt/slides/slide1.xml",b"<p><t>one</t></p>")])?,Preview::Office(s, _) if s.contains("one"))
    );
    assert!(
        matches!(fixture("xlsx",&[("xl/worksheets/sheet1.xml",b"<row><c><v>123</v></c></row>")])?,Preview::Office(s, _) if s.contains("123"))
    );
    Ok(())
}

pub(super) fn compound(
    ext: &str,
    parts: &[(&str, &[u8])],
) -> Result<Preview, Box<dyn std::error::Error>> {
    use windows::{
        core::HSTRING,
        Win32::System::Com::{
            StructuredStorage::StgCreateDocfile, STGM_CREATE, STGM_READWRITE, STGM_SHARE_EXCLUSIVE,
        },
    };
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let path = root.join(format!("fixture.{ext}"));
    let mode = STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE;
    // 在临时目录生成测试用复合文件，不需要 Office 或仓库中的二进制样本。
    unsafe {
        let storage = StgCreateDocfile(&HSTRING::from(path.as_path()), mode, 0)?;
        for &(name, data) in parts {
            let stream = storage.CreateStream(&HSTRING::from(name), mode, 0, 0)?;
            let mut written = 0;
            stream
                .Write(
                    data.as_ptr().cast(),
                    data.len().try_into()?,
                    Some(&mut written),
                )
                .ok()?;
            assert_eq!(written as usize, data.len());
        }
    }
    Ok(load(&root, &path, 0, false)?)
}

#[test]
fn legacy_rejects_incomplete_and_encrypted_streams() -> Result<(), Box<dyn std::error::Error>> {
    for ext in ["ppt", "XLS", "Doc"] {
        assert!(matches!(
            compound(ext, &[("Other", b"data")])?,
            Preview::Unsupported
        ));
    }
    let encrypted = [9, 8, 4, 0, 0, 6, 5, 0, 47, 0, 2, 0, 1, 0];
    assert!(matches!(
        compound("xls", &[("Workbook", &encrypted)])?,
        Preview::Unsupported
    ));
    Ok(())
}
