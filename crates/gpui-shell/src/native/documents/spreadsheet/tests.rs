use super::*;
use crate::{documents::office_tests::fixture, model::Preview};

#[test]
fn workbook_uses_relationship_order_styles_merges_and_cached_results(
) -> Result<(), Box<dyn std::error::Error>> {
    let preview=fixture("XLSX",&[
        ("xl/workbook.xml",br#"<workbook xmlns:r="rel"><bookViews><workbookView activeTab="2"/></bookViews><sheets>
        <sheet name="Overview" r:id="b"/><sheet name="Hidden" state="hidden" r:id="hidden"/><sheet name="Items" r:id="a"/>
        </sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels",br#"<Relationships><Relationship Id="a" Target="worksheets/sheet1.xml"/>
          <Relationship Id="b" Target="/xl/worksheets/sheet2.xml"/></Relationships>"#),
        ("xl/sharedStrings.xml",br#"<sst><si><r><t>A &amp; </t></r><r><t>B</t></r></si></sst>"#),
        ("xl/styles.xml",br#"<styleSheet><fonts><font><b/></font></fonts><fills><fill><patternFill><fgColor rgb="FF125678"/></patternFill></fill></fills>
        <cellXfs><xf/><xf numFmtId="10" fillId="0" fontId="0"/></cellXfs></styleSheet>"#),
        ("xl/worksheets/sheet1.xml",br#"<worksheet><sheetData/></worksheet>"#),
        ("xl/worksheets/sheet2.xml",br#"<worksheet><cols><col min="1" max="2" width="25"/></cols><sheetData>
        <row r="1" ht="30"><c r="A1" t="s"><v>0</v></c></row>
        <row r="4"><c r="B4" s="1"><f>1/4</f><v>0.25</v></c>
        <c r="D4"><f>SUM(A1:A2)</f></c><c r="AA4" t="inlineStr"><is><t>last</t></is></c></row>
        </sheetData><mergeCells><mergeCell ref="A1:C2"/></mergeCells></worksheet>"#)
    ])?;
    let Preview::Spreadsheet(book) = preview else {
        panic!("spreadsheet")
    };
    assert_eq!(book.sheets.len(), 2);
    assert_eq!(book.active, 1);
    let s = &book.sheets[0];
    assert_eq!(s.name, "Overview");
    assert_eq!(s.cells[&(0, 0)].text.as_ref(), "A & B");
    assert_eq!(s.merges, vec![((0, 0), (1, 2))]);
    assert_eq!(s.rows[1], 40.);
    assert!(s.cols[1] > 100.);
    let value = &s.cells[&(3, 1)];
    assert!(value.style.bold);
    assert_eq!(value.style.fill, Some(gpui::rgb(0x125678)));
    assert_eq!(value.text.as_ref(), "25.00%");
    assert_eq!(value.formula.as_deref(), Some("=1/4"));
    assert_eq!(s.cells[&(3, 3)].text.as_ref(), "=SUM(A1:A2)");
    assert_eq!(s.cells[&(3, 26)].text.as_ref(), "last");
    Ok(())
}

#[test]
fn sheet_rejects_oversized_coordinates_and_formats_dates() {
    for i in [0, 25, 26, 51, 52, 702, 16383] {
        assert_eq!(position(&format!("{}1", column(i))), Some((0, i)));
    }
    for raw in ["A0", "A100001", "XFE1", "AA", "9"] {
        assert!(position(raw).is_none());
    }
    let formats = styles(
        r#"<styleSheet><numFmts>
        <numFmt numFmtId="164" formatCode="yyyy-mm-dd h:mm:ss"/>
        <numFmt numFmtId="165" formatCode="yyyy年m月d日"/>
        </numFmts><cellXfs><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>"#,
    );
    assert_eq!(
        display_number("1", formats[0].format, false).as_ref(),
        "1900-01-01"
    );
    assert_eq!(
        display_number("0", formats[0].format, true).as_ref(),
        "1904-01-01"
    );
    assert_eq!(
        display_number("61.5", formats[1].format, false).as_ref(),
        "1900-03-01 12:00:00"
    );
    assert_eq!(
        display_number("61", formats[2].format, false).as_ref(),
        "1900-03-01"
    );
}
