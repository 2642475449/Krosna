//! Windows 微基准。运行 cargo run --example diff_bench 后输出到 measurements/diff.csv。
//! 两组从相同的内存快照开始，均调用原来的 DiffPlan。JSON 组额外用 serde_json
//! 模拟一次双全文序列化与反序列化。未运行 JS、WebView 或 Tauri，也不计 Git
//! 读取、UI 对齐和首帧绘制，不能把结果当作整应用延迟或实际 IPC 耗时。
use krosna_native_editor::native::DiffPlan;
use std::{collections::BTreeMap, error::Error, fs, hint::black_box, path::Path, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// 128 字节一行，包含需要 JSON 转义的引号、CRLF，以及多字节字符。
fn sample(kib: usize, marker: char) -> String {
    let mut text = String::with_capacity(kib * 1024);
    for row in 0..kib * 8 {
        let prefix = format!("let line_{row:06} = \"中文🦀 {marker}");
        let width = 128 - prefix.len() - 4;
        text.push_str(&format!("{prefix}{:width$}\";\r\n", ""));
    }
    assert_eq!(text.len(), kib * 1024);
    text
}

fn measure(
    mut original: String,
    mut modified: String,
    json: bool,
) -> Result<(u128, usize, Vec<[usize; 4]>)> {
    let start = Instant::now();
    let mut payload_bytes = 0;
    if json {
        let payload = serde_json::to_vec(&BTreeMap::from([
            ("original", &original),
            ("modified", &modified),
        ]))?;
        payload_bytes = payload.len();
        let mut decoded: BTreeMap<String, String> = serde_json::from_slice(&payload)?;
        original = decoded.remove("original").ok_or("missing original")?;
        modified = decoded.remove("modified").ok_or("missing modified")?;
    }
    let plan = black_box(DiffPlan::new(original, modified, true)?);
    let elapsed = start.elapsed().as_nanos();
    Ok((elapsed, payload_bytes, plan.ranges))
}

fn run(csv: &mut String, name: &str, old: String, new: String) -> Result<()> {
    use std::fmt::Write;
    // 预热两条路径，同时验证差异块一致；快照准备和复制不计时。
    let (_, _, expected) = measure(old.clone(), new.clone(), false)?;
    assert!(!expected.is_empty());
    assert_eq!(measure(old.clone(), new.clone(), true)?.2, expected);
    for pair in 1..=5 {
        let json_first = pair % 2 == 1;
        for (position, json) in [json_first, !json_first].into_iter().enumerate() {
            let (ns, bytes, ranges) = measure(old.clone(), new.clone(), json)?;
            assert_eq!(ranges, expected);
            let path = if json { "simulated_json" } else { "direct" };
            writeln!(
                csv,
                "{name},{},{},{pair},{},{path},{bytes},{},{ns}",
                old.len(),
                new.len(),
                position + 1,
                ranges.len()
            )?;
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut csv = String::from(
        "case,original_bytes,modified_bytes,pair,order,path,json_bytes,hunks,elapsed_ns\n",
    );
    for kib in [64, 1024, 8192] {
        let old = sample(kib, 'A');
        let new = old.replacen(" A", " B", 1);
        run(&mut csv, &format!("one_line_{kib}KiB"), old, new)?;
    }
    run(&mut csv, "rewrite", sample(1024, 'A'), sample(1024, 'B'))?;
    run(&mut csv, "insert", String::new(), sample(1024, 'B'))?;
    run(&mut csv, "delete", sample(1024, 'A'), String::new())?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("measurements");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("diff.csv"), csv)?;
    Ok(())
}
