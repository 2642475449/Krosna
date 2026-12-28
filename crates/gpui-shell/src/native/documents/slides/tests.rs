use crate::{documents::office_tests::fixture, model::Preview};

#[test]
fn pptx_uses_order_layout_image_and_contrast() -> Result<(), Box<dyn std::error::Error>> {
    let preview=fixture("pptx",&[
        ("ppt/presentation.xml",br#"<presentation xmlns:r="rel"><sldIdLst><sldId id="2" r:id="b"/><sldId id="1" r:id="a"/></sldIdLst>
        <sldSz cx="9144000" cy="5143500"/></presentation>"#),
        ("ppt/_rels/presentation.xml.rels",br#"<Relationships><Relationship Id="a" Target="slides/slide1.xml"/><Relationship Id="b" Target="slides/slide2.xml"/></Relationships>"#),
        ("ppt/theme/theme1.xml",br#"<theme><clrScheme><accent1><srgbClr val="123456"/></accent1></clrScheme></theme>"#),
        ("ppt/slides/slide1.xml",br#"<sld><cSld><spTree/></cSld></sld>"#),
        ("ppt/slides/slide2.xml",br#"<sld><cSld><spTree>
        <sp><spPr><xfrm><off x="0" y="0"/><ext cx="9144000" cy="5143500"/></xfrm></spPr>
        <style><fillRef idx="1"><schemeClr val="accent1"/></fillRef></style></sp>
        <sp><nvSpPr><nvPr><ph type="title"/></nvPr></nvSpPr><txBody><p><r><rPr b="1"><solidFill><srgbClr val="FFFFFF"/></solidFill></rPr><t>Report</t></r></p></txBody></sp>
        <pic><blipFill><blip embed="im"/></blipFill><spPr><xfrm><off x="95250" y="95250"/><ext cx="609600" cy="609600"/></xfrm></spPr></pic>
        </spTree></cSld></sld>"#),
        ("ppt/slides/_rels/slide2.xml.rels",br#"<Relationships><Relationship Id="layout" Target="../slideLayouts/slideLayout1.xml"/>
        <Relationship Id="im" Target="../media/im.png"/></Relationships>"#),
        ("ppt/slideLayouts/slideLayout1.xml",br#"<sldLayout><sp><nvSpPr><nvPr><ph type="title"/></nvPr></nvSpPr><spPr>
        <xfrm><off x="952500" y="476250"/><ext cx="4572000" cy="914400"/></xfrm></spPr></sp></sldLayout>"#),
        ("ppt/media/im.png",include_bytes!("../../../../assets/icons/64x64.png")),
    ])?;
    let Preview::Slides(deck) = preview else {
        panic!("slides")
    };
    assert_eq!(deck.slides.len(), 2);
    assert_eq!(deck.width, 960.);
    let items = &deck.slides[0].items;
    assert_eq!(items[0].fill, Some(gpui::rgb(0x123456)));
    assert_eq!(items[1].rect.x, 100.);
    assert_eq!(items[1].rect.y, 50.);
    assert_eq!(items[1].lines[0].text.as_ref(), "Report");
    assert_eq!(items[1].lines[0].color, gpui::white().to_rgb());
    assert!(items[2].picture.is_some());
    assert!(deck.slides[1].items.is_empty());
    Ok(())
}
