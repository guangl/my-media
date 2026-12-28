use super::{parse, release};
use crate::metadata::harvest::collect::Identifier;
use serde_json::{Value, json};

const PAGE: &str = r#"<main><div class="p-workPage">
    <h2 class="p-workPage__title">小さな港の春の物語</h2>
    <div class="p-workPage__table"><div class="item">
        <div class="th">品番</div><div class="td">
            <div class="item"><p><span>DVD</span>ABCD123</p></div>
            <div class="item"><p><span>Blu-ray</span>9ABCD123</p></div>
        </div>
    </div></div>
    <p class="p-workPage__text">春の風が吹くころ、小さな港に船が帰ってきました。</p>
</div></main>"#;

fn source() -> Value {
    json!({"sources":[{"provider":"R18.dev","status":"ok","data":{"combined_json":{
        "content_id":"abcd00123","maker_name_en":"S1 NO.1 STYLE",
        "title_ja":"小さな港の春の物語　出演者"
    }}}]})
}

#[test]
fn only_contacts_the_verified_studio_for_matching_content_ids() {
    let code = Identifier::parse("ABCD-123").unwrap();
    let record = source();
    assert_eq!(release(&code, &record).unwrap().number, "ABCD123");
    for invalid in ["ABCD-999", "ABCD-123-1", "ABCD123", "XY-123"] {
        assert!(release(&Identifier::parse(invalid).unwrap(), &record).is_none());
    }
    for key in ["title_ja", "maker_name_en", "content_id"] {
        let mut invalid = source();
        invalid["sources"][0]["data"]["combined_json"][key] = json!("Another studio");
        assert!(release(&code, &invalid).is_none());
    }
    let mut partial = source();
    partial["sources"][0]["status"] = json!("partial");
    assert!(release(&code, &partial).is_none());
}

#[test]
fn requires_the_main_dvd_row_title_and_unique_original_paragraph() {
    let record = source();
    let entry = release(&Identifier::parse("ABCD-123").unwrap(), &record).unwrap();
    assert_eq!(
        parse(PAGE, &entry).as_deref(),
        Some("春の風が吹くころ、小さな港に船が帰ってきました。")
    );
    for invalid in [
        PAGE.replace("DVD", "関連"),
        PAGE.replace(">ABCD123", ">ABCD1234"),
        PAGE.replace("港の春", "山の秋"),
        PAGE.replace("品番", "発売日"),
        PAGE.replace("小さな港に", "<a>小さな港に</a>"),
        PAGE.replace("小さな港に", "https://example.com/"),
        PAGE.replace("春の風", "春の風</p><p class='p-workPage__text'>"),
        PAGE.repeat(2),
    ] {
        assert!(parse(&invalid, &entry).is_none());
    }
}
