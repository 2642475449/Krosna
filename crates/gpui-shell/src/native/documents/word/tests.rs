use super::*;
use crate::model::Preview;
use std::{fs::File, io::Write};
use zip::{write::SimpleFileOptions, ZipWriter};

fn sample(parts: &[(&str, &[u8])]) -> Result<Preview, Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let path = root.join("preview.DOCX");
    let mut zip = ZipWriter::new(File::create(&path)?);
    for &(name, data) in parts {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(data)?;
    }
    zip.finish()?;
    Ok(crate::documents::load(&root, &path, 0, false)?)
}

#[test]
fn docx_keeps_styles_columns_images_and_page_fields() -> Result<(), Box<dyn std::error::Error>> {
    let preview = sample(&[
        ("word/document.xml", br#"<w:document xmlns:w="word" xmlns:r="rel"><w:body>
        <w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>A &amp; B</w:t></w:r></w:p>
        <w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="3000"/></w:tblGrid>
          <w:tr><w:tc><w:tcPr><w:shd w:fill="16545C"/></w:tcPr>
          <w:p><w:r><w:rPr><w:color w:val="FFFFFF"/></w:rPr><w:t>No.</w:t></w:r></w:p></w:tc>
          <w:tc><w:p><w:r><w:drawing><w:blip r:embed="pic"/></w:drawing></w:r></w:p></w:tc></w:tr>
        </w:tbl>
        <w:p><w:pPr><w:pageBreakBefore w:val="0"/></w:pPr>
          <w:r><w:t>before</w:t><w:br w:type="page"/><w:t>after</w:t></w:r></w:p>
        <w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>end</w:t></w:r></w:p>
        <w:sectPr><w:footerReference r:id="footer"/></w:sectPr>
        </w:body></w:document>"#),
        ("word/styles.xml", br#"<styles>
        <style type="paragraph" styleId="Base"><rPr><b/></rPr></style>
        <style type="paragraph" styleId="Title"><basedOn val="Base"/><rPr><sz val="45"/></rPr></style>
        </styles>"#),
        ("word/_rels/document.xml.rels",br#"<Relationships>
        <Relationship Id="pic" Target="media/sample.png"/>
        <Relationship Id="footer" Target="footer1.xml"/>
        </Relationships>"#),
        ("word/media/sample.png",include_bytes!("../../../../assets/icons/64x64.png")),
        ("word/footer1.xml",br#"<ftr><p><fldSimple instr="PAGE"><r><t>1</t></r></fldSimple><r><t>/</t></r>
            <r><fldChar fldCharType="begin"/></r><r><instrText> NUMPAGES </instrText></r>
            <r><fldChar fldCharType="separate"/></r><r><t>9</t></r><r><fldChar fldCharType="end"/></r>
        </p></ftr>"#),
    ])?;
    let Preview::Word(doc) = preview else {
        panic!("structured preview")
    };
    assert_eq!(doc.body_chars, 22);
    assert_eq!(doc.pages.len(), 3);
    let [Block::Text(title), Block::Row(cells), Block::Text(before)] =
        doc.pages[0].blocks.as_slice()
    else {
        panic!("first page")
    };
    assert_eq!(title.text.as_ref(), "A & B");
    assert!(title.runs[0].1.bold);
    assert_eq!(title.style.size, 30.);
    assert_eq!(cells.len(), 2);
    assert_eq!(cells[0].fraction, 0.25);
    assert_eq!(cells[0].borders, [true; 4]);
    assert_eq!(cells[1].borders, [true, true, true, false]);
    assert_eq!(cells[0].fill, Some(gpui::rgb(0x16545c)));
    assert_eq!(cells[1].paragraphs[0].pictures.len(), 1);
    assert_eq!(before.text.as_ref(), "before");
    let [Block::Text(after)] = doc.pages[1].blocks.as_slice() else {
        panic!("inline page break")
    };
    assert_eq!(after.text.as_ref(), "after");
    assert_eq!(doc.pages[1].footer[0].text.as_ref(), "2/3");
    Ok(())
}

#[test]
fn docx_large_layout_preserves_text_fallback() -> Result<(), Box<dyn std::error::Error>> {
    let document = format!(
        "<document><body>{}</body></document>",
        "<p><r><t>正文</t></r></p>".repeat(3001)
    );
    assert!(
        matches!(sample(&[("word/document.xml",document.as_bytes())])?,Preview::Office(text, Some(6002)) if text.contains("正文"))
    );
    Ok(())
}

#[test]
fn docx_auto_pages_keep_heading_with_next_row() -> Result<(), Box<dyn std::error::Error>> {
    let source = br#"<document><body>
        <p><pPr><spacing line="1500" lineRule="exact"/></pPr><r><t>one</t></r></p>
        <p><pPr><spacing line="1500" lineRule="exact"/></pPr><r><t>two</t></r></p>
        <p><pPr><keepNext/><spacing line="1500" lineRule="exact"/></pPr><r><t>heading</t></r></p>
        <tbl><tr><tc><p><pPr><spacing line="1500" lineRule="exact"/></pPr><r><t>cell</t></r></p></tc></tr></tbl>
        <sectPr><pgSz h="4800"/><pgMar top="0" bottom="0"/></sectPr>
    </body></document>"#;
    let Preview::Word(doc) = sample(&[("word/document.xml", source)])? else {
        panic!("structured preview")
    };
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(doc.pages[0].blocks.len(), 2);
    assert!(
        matches!(&doc.pages[1].blocks[..], [Block::Text(p),Block::Row(_)] if p.text.as_ref()=="heading")
    );
    Ok(())
}

#[test]
fn docx_saved_breaks_take_priority_and_do_not_duplicate() -> Result<(), Box<dyn std::error::Error>>
{
    let source = br#"<document><body>
        <p><r><t>first</t><lastRenderedPageBreak/><t>second</t></r></p>
        <p><pPr><pageBreakBefore/></pPr><r><lastRenderedPageBreak/><t>third</t></r></p>
    </body></document>"#;
    let Preview::Word(doc) = sample(&[("word/document.xml", source)])? else {
        panic!("structured preview")
    };
    assert_eq!(doc.pages.len(), 3);
    assert!(matches!(&doc.pages[1].blocks[..], [Block::Text(p)] if p.text.as_ref()=="second"));
    Ok(())
}

#[test]
fn docx_table_continues_with_a_closed_border() -> Result<(), Box<dyn std::error::Error>> {
    let row = r#"<tr><tc><p><pPr><spacing line="1500" lineRule="exact"/></pPr><r><t>content</t></r></p></tc></tr>"#;
    let source = format!(
        r#"<document><body><tbl><tblPr><tblStyle val="TableGrid"/></tblPr>{}</tbl>
        <sectPr><pgSz h="4800"/><pgMar top="0" bottom="0"/></sectPr></body></document>"#,
        row.repeat(4)
    );
    let Preview::Word(doc) = sample(&[("word/document.xml", source.as_bytes())])? else {
        panic!("structured preview")
    };
    assert_eq!(doc.pages.len(), 2);
    assert!(matches!(&doc.pages[0].blocks[1], Block::Row(cells) if !cells[0].borders[0]));
    assert!(matches!(&doc.pages[1].blocks[0], Block::Row(cells) if cells[0].borders[0]));
    Ok(())
}
