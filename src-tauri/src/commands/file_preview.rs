use crate::commands::file_tree::{
    decode_text_bytes, encode_base64, metadata_modified_at_ms, resolve_canonical_project_file,
};
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use zip::ZipArchive;

const MAX_DOCX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TABLE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ZIP_ENTRY_BYTES: usize = 32 * 1024 * 1024;
const MAX_TABLE_ROWS: usize = 50_000;
const MAX_TABLE_COLUMNS: usize = 512;
const MAX_HEX_CHUNK_BYTES: usize = 64 * 1024;
const DEFAULT_HEX_CHUNK_BYTES: usize = 4096;
const MAX_STYLE_DEPTH: usize = 16;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TableMergeArea {
    pub top: usize,
    pub left: usize,
    pub bottom: usize,
    pub right: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TableSheetPayload {
    pub name: String,
    pub columns: usize,
    pub row_count: usize,
    pub rows: Vec<Vec<String>>,
    pub merges: Vec<TableMergeArea>,
    pub truncated: bool,
    pub delimiter: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TableDocumentPayload {
    pub path: String,
    pub name: String,
    pub sheets: Vec<TableSheetPayload>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DocxPreviewPayload {
    pub path: String,
    pub name: String,
    pub markdown: String,
    pub media: HashMap<String, String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HexChunkPayload {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_at_ms: Option<u64>,
    pub offset: u64,
    pub length: usize,
    pub data_base64: String,
}

#[tauri::command]
pub async fn parse_project_table(
    project_path: String,
    path: String,
) -> Result<TableDocumentPayload, String> {
    crate::commands::run_background_task("parse_project_table", move || {
        parse_project_table_blocking(project_path, path)
    })
    .await
}

#[tauri::command]
pub async fn parse_project_docx(
    project_path: String,
    path: String,
) -> Result<DocxPreviewPayload, String> {
    crate::commands::run_background_task("parse_project_docx", move || {
        parse_project_docx_blocking(project_path, path)
    })
    .await
}

#[tauri::command]
pub async fn read_project_hex_chunk(
    project_path: String,
    path: String,
    offset: u64,
    length: Option<usize>,
) -> Result<HexChunkPayload, String> {
    crate::commands::run_background_task("read_project_hex_chunk", move || {
        read_project_hex_chunk_blocking(project_path, path, offset, length)
    })
    .await
}

pub fn read_project_hex_chunk_blocking(
    project_path: String,
    path: String,
    offset: u64,
    length: Option<usize>,
) -> Result<HexChunkPayload, String> {
    let target_path = resolve_canonical_project_file(&project_path, &path)?;
    let mut file = File::open(&target_path).map_err(|e| format!("打开文件失败: {e}"))?;
    let metadata = file
        .metadata()
        .map_err(|e| format!("读取文件元数据失败: {e}"))?;
    let size_bytes = metadata.len();
    let modified_at_ms = metadata_modified_at_ms(&metadata);
    let clamped_offset = offset.min(size_bytes);
    let requested = length.unwrap_or(DEFAULT_HEX_CHUNK_BYTES).min(MAX_HEX_CHUNK_BYTES);
    let remaining = size_bytes.saturating_sub(clamped_offset);
    let to_read = (requested as u64).min(remaining) as usize;
    let mut buf = vec![0u8; to_read];
    if to_read > 0 {
        file.seek(SeekFrom::Start(clamped_offset))
            .map_err(|e| format!("定位文件失败: {e}"))?;
        let mut filled = 0usize;
        while filled < to_read {
            match file.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("读取字节失败: {e}")),
            }
        }
        buf.truncate(filled);
    }
    let name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();

    Ok(HexChunkPayload {
        path: crate::path_utils::display_path(&target_path),
        name,
        size_bytes,
        modified_at_ms,
        offset: clamped_offset,
        length: buf.len(),
        data_base64: encode_base64(&buf),
    })
}

pub fn parse_project_table_blocking(
    project_path: String,
    path: String,
) -> Result<TableDocumentPayload, String> {
    let target_path = resolve_canonical_project_file(&project_path, &path)?;
    let metadata = std::fs::metadata(&target_path).map_err(|e| format!("读取文件元数据失败: {e}"))?;
    if metadata.len() > MAX_TABLE_FILE_BYTES {
        return Err("表格文件超过 64 MB，请使用系统默认应用打开".to_string());
    }
    let bytes = std::fs::read(&target_path).map_err(|e| format!("读取表格文件失败: {e}"))?;
    let ext = extension_lower(&target_path);
    let sheets = match ext.as_str() {
        "csv" => vec![parse_delimited_bytes(&bytes, None)],
        "tsv" => vec![parse_delimited_bytes(&bytes, Some('\t'))],
        "xlsx" | "xlsm" => parse_xlsx_bytes(&bytes)?,
        "ods" => parse_ods_bytes(&bytes)?,
        _ => return Err("不支持的表格格式".to_string()),
    };
    let name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();

    Ok(TableDocumentPayload {
        path: crate::path_utils::display_path(&target_path),
        name,
        sheets,
    })
}

pub fn parse_project_docx_blocking(
    project_path: String,
    path: String,
) -> Result<DocxPreviewPayload, String> {
    let target_path = resolve_canonical_project_file(&project_path, &path)?;
    let metadata = std::fs::metadata(&target_path).map_err(|e| format!("读取文件元数据失败: {e}"))?;
    if metadata.len() > MAX_DOCX_FILE_BYTES {
        return Err("Word 文档超过 64 MB，请使用系统默认应用打开".to_string());
    }
    let bytes = std::fs::read(&target_path).map_err(|e| format!("读取 Word 文档失败: {e}"))?;
    let ext = extension_lower(&target_path);
    if !matches!(ext.as_str(), "docx" | "docm" | "dotx" | "dotm") {
        return Err("当前文件不是 DOCX 格式".to_string());
    }
    let (markdown, media) = convert_docx_bytes(&bytes)?;
    let name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();

    Ok(DocxPreviewPayload {
        path: crate::path_utils::display_path(&target_path),
        name,
        markdown,
        media,
    })
}

fn extension_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// 轻量 XML DOM（忽略命名空间前缀，保留文本与属性）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct XmlNode {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<XmlNode>,
}

impl XmlNode {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name || k.rsplit(':').next() == Some(name))
            .map(|(_, v)| v.as_str())
    }

    fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.name == name)
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
        self.children.iter().filter(move |c| c.name == name)
    }

    fn collect_text(&self, out: &mut String) {
        out.push_str(&self.text);
        for child in &self.children {
            child.collect_text(out);
        }
    }

    fn text_content(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }
}

fn local_name(bytes: &[u8]) -> String {
    let raw = String::from_utf8_lossy(bytes);
    raw.rsplit(':').next().unwrap_or(&raw).to_string()
}

fn parse_xml(xml: &str) -> Result<XmlNode, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<XmlNode> = vec![XmlNode {
        name: "__root__".to_string(),
        attrs: Vec::new(),
        text: String::new(),
        children: Vec::new(),
    }];

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = local_name(e.local_name().as_ref());
                let mut attrs = Vec::new();
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
                    let val = attr
                        .unescape_value()
                        .map(|v| v.into_owned())
                        .unwrap_or_default();
                    attrs.push((key, val));
                }
                stack.push(XmlNode {
                    name,
                    attrs,
                    text: String::new(),
                    children: Vec::new(),
                });
            }
            Ok(Event::Empty(e)) => {
                let name = local_name(e.local_name().as_ref());
                let mut attrs = Vec::new();
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
                    let val = attr
                        .unescape_value()
                        .map(|v| v.into_owned())
                        .unwrap_or_default();
                    attrs.push((key, val));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlNode {
                        name,
                        attrs,
                        text: String::new(),
                        children: Vec::new(),
                    });
                }
            }
            Ok(Event::Text(e)) => {
                if let Ok(decoded) = e.decode() {
                    if let Ok(unescaped) = quick_xml::escape::unescape(&decoded) {
                        if let Some(top) = stack.last_mut() {
                            top.text.push_str(&unescaped);
                        }
                    }
                }
            }
            Ok(Event::CData(e)) => {
                let text = String::from_utf8_lossy(e.as_ref()).into_owned();
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&text);
                }
            }
            Ok(Event::End(_)) => {
                if stack.len() > 1 {
                    let node = stack.pop().expect("non-empty xml stack");
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("XML 解析失败: {e}")),
            _ => {}
        }
    }

    let root = stack.into_iter().next().ok_or_else(|| "XML 为空".to_string())?;
    root.children
        .into_iter()
        .next()
        .ok_or_else(|| "XML 缺少根元素".to_string())
}

fn read_zip_entry(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Option<Vec<u8>>, String> {
    let normalized = name.trim_start_matches('/');
    let mut entry = match archive.by_name(normalized) {
        Ok(file) => file,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(format!("读取压缩条目 {normalized} 失败: {e}")),
    };
    let mut out = Vec::new();
    let mut limited = (&mut entry).take((MAX_ZIP_ENTRY_BYTES + 1) as u64);
    limited
        .read_to_end(&mut out)
        .map_err(|e| format!("解压条目 {normalized} 失败: {e}"))?;
    if out.len() > MAX_ZIP_ENTRY_BYTES {
        return Err(format!("压缩条目 {normalized} 超过大小上限"));
    }
    Ok(Some(out))
}

fn resolve_ooxml_target(base_part: &str, target: &str) -> String {
    if let Some(stripped) = target.strip_prefix('/') {
        return stripped.to_string();
    }
    let dir = base_part
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("");
    let mut parts: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn parse_rels(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    part_path: &str,
) -> Result<HashMap<String, (String, String)>, String> {
    let rels_path = match part_path.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part_path}.rels"),
    };
    let Some(bytes) = read_zip_entry(archive, &rels_path)? else {
        return Ok(HashMap::new());
    };
    let text = String::from_utf8_lossy(&bytes);
    let root = parse_xml(&text)?;
    let mut map = HashMap::new();
    for node in root.children_named("Relationship") {
        let Some(id) = node.attr("Id") else { continue };
        let rel_type = node.attr("Type").unwrap_or("");
        let target = node.attr("Target").unwrap_or("");
        let mode = node.attr("TargetMode").unwrap_or("");
        let resolved = if mode.eq_ignore_ascii_case("External") {
            target.to_string()
        } else {
            resolve_ooxml_target(part_path, target)
        };
        map.insert(id.to_string(), (rel_type.to_string(), resolved));
    }
    Ok(map)
}

// ---------------------------------------------------------------------------
// CSV / TSV 解析（对齐 Winc winc-preview/src/table.rs）
// ---------------------------------------------------------------------------

fn sniff_delimiter(text: &str) -> char {
    let mut counts = [(',', 0usize), ('\t', 0), (';', 0)];
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' | '\r' if !quoted => break,
            _ if !quoted => {
                if let Some(slot) = counts.iter_mut().find(|(d, _)| *d == c) {
                    slot.1 += 1;
                }
            }
            _ => {}
        }
    }
    counts
        .iter()
        .fold((',', 0), |best, &(d, n)| if n > best.1 { (d, n) } else { best })
        .0
}

fn parse_delimited_bytes(bytes: &[u8], forced_delimiter: Option<char>) -> TableSheetPayload {
    let (decoded, _) = decode_text_bytes(bytes);
    let text = decoded.strip_prefix('\u{feff}').unwrap_or(&decoded);
    let delimiter = forced_delimiter.unwrap_or_else(|| sniff_delimiter(text));

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut closing = false;
    let mut after_cr = false;
    let mut truncated = false;
    let mut max_cols = 0usize;

    for c in text.chars() {
        if closing {
            closing = false;
            if c == '"' {
                field.push('"');
                continue;
            }
            quoted = false;
        }
        if quoted {
            if c == '"' {
                closing = true;
            } else {
                field.push(c);
            }
            continue;
        }
        if after_cr {
            after_cr = false;
            if c == '\n' {
                continue;
            }
        }
        if rows.len() >= MAX_TABLE_ROWS {
            truncated = true;
            break;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            '\n' | '\r' => {
                after_cr = c == '\r';
                if current_row.len() < MAX_TABLE_COLUMNS {
                    current_row.push(std::mem::take(&mut field));
                } else {
                    field.clear();
                    truncated = true;
                }
                while current_row.last().is_some_and(String::is_empty) {
                    current_row.pop();
                }
                max_cols = max_cols.max(current_row.len());
                rows.push(std::mem::take(&mut current_row));
            }
            ch if ch == delimiter => {
                if current_row.len() < MAX_TABLE_COLUMNS {
                    current_row.push(std::mem::take(&mut field));
                } else {
                    field.clear();
                    truncated = true;
                }
            }
            _ => field.push(c),
        }
    }

    if !truncated && (!field.is_empty() || !current_row.is_empty()) {
        if current_row.len() < MAX_TABLE_COLUMNS {
            current_row.push(field);
        } else {
            truncated = true;
        }
        while current_row.last().is_some_and(String::is_empty) {
            current_row.pop();
        }
        max_cols = max_cols.max(current_row.len());
        rows.push(current_row);
    }

    TableSheetPayload {
        name: String::new(),
        columns: max_cols,
        row_count: rows.len(),
        rows,
        merges: Vec::new(),
        truncated,
        delimiter: Some(delimiter.to_string()),
    }
}

// ---------------------------------------------------------------------------
// XLSX / ODS 解析
// ---------------------------------------------------------------------------

fn parse_cell_ref(cell_ref: &str) -> Option<(usize, usize)> {
    let mut col = 0usize;
    let mut row_start = None;
    for (idx, b) in cell_ref.bytes().enumerate() {
        if b.is_ascii_alphabetic() {
            col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
        } else if b.is_ascii_digit() {
            row_start = Some(idx);
            break;
        } else {
            return None;
        }
    }
    let row: usize = cell_ref[row_start?..].parse().ok()?;
    if col == 0 || row == 0 {
        return None;
    }
    Some((row - 1, col - 1))
}

fn parse_merge_ref(range: &str) -> Option<TableMergeArea> {
    let (start, end) = range.split_once(':')?;
    let (r1, c1) = parse_cell_ref(start)?;
    let (r2, c2) = parse_cell_ref(end)?;
    Some(TableMergeArea {
        top: r1.min(r2),
        left: c1.min(c2),
        bottom: r1.max(r2),
        right: c1.max(c2),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellNumFormat {
    General,
    Integer,
    Percent,
    Date,
}

fn classify_format_code(code: &str) -> CellNumFormat {
    if code.contains('%') {
        return CellNumFormat::Percent;
    }
    let lower = code.to_ascii_lowercase();
    if lower.contains("yy") || lower.contains("mm") && lower.contains("dd") {
        return CellNumFormat::Date;
    }
    if code == "0" || code == "#,##0" {
        return CellNumFormat::Integer;
    }
    CellNumFormat::General
}

fn format_excel_serial_date(serial: f64) -> Option<String> {
    if !serial.is_finite() || serial < 0.0 || serial > 2_958_465.0 {
        return None;
    }
    let days = serial.floor() as i64;
    // Excel 1900 date system (accounts for 1900 leap-year bug at serial 60)
    let adjusted = if days > 59 { days - 1 } else { days };
    let epoch = chrono::NaiveDate::from_ymd_opt(1899, 12, 31)?;
    let date = epoch.checked_add_signed(chrono::Duration::days(adjusted))?;
    Some(date.format("%Y-%m-%d").to_string())
}

fn format_xlsx_number(raw: &str, fmt: CellNumFormat) -> String {
    let Ok(val) = raw.trim().parse::<f64>() else {
        return raw.to_string();
    };
    match fmt {
        CellNumFormat::Percent => {
            let pct = val * 100.0;
            if (pct.fract()).abs() < 1e-6 {
                format!("{pct:.0}%")
            } else {
                format!("{pct:.2}%")
            }
        }
        CellNumFormat::Date => format_excel_serial_date(val).unwrap_or_else(|| raw.to_string()),
        CellNumFormat::Integer => format!("{:.0}", val),
        CellNumFormat::General => {
            if val.fract() == 0.0 && val.abs() < 1e12 {
                format!("{:.0}", val)
            } else {
                raw.to_string()
            }
        }
    }
}

fn parse_xlsx_styles(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Vec<CellNumFormat> {
    let Ok(Some(bytes)) = read_zip_entry(archive, "xl/styles.xml") else {
        return Vec::new();
    };
    let Ok(root) = parse_xml(&String::from_utf8_lossy(&bytes)) else {
        return Vec::new();
    };
    let mut custom_formats: HashMap<u32, CellNumFormat> = HashMap::new();
    if let Some(num_fmts) = root.child("numFmts") {
        for fmt in num_fmts.children_named("numFmt") {
            if let (Some(id), Some(code)) = (fmt.attr("numFmtId").and_then(|v| v.parse::<u32>().ok()), fmt.attr("formatCode")) {
                custom_formats.insert(id, classify_format_code(code));
            }
        }
    }
    let mut xfs = Vec::new();
    if let Some(cell_xfs) = root.child("cellXfs") {
        for xf in cell_xfs.children_named("xf") {
            let fmt_id = xf
                .attr("numFmtId")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0);
            let fmt = custom_formats.get(&fmt_id).copied().unwrap_or(match fmt_id {
                1 | 3 => CellNumFormat::Integer,
                9 | 10 => CellNumFormat::Percent,
                14..=22 | 45..=47 => CellNumFormat::Date,
                _ => CellNumFormat::General,
            });
            xfs.push(fmt);
        }
    }
    xfs
}

fn parse_shared_strings(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Vec<String> {
    let Ok(Some(bytes)) = read_zip_entry(archive, "xl/sharedStrings.xml") else {
        return Vec::new();
    };
    let Ok(root) = parse_xml(&String::from_utf8_lossy(&bytes)) else {
        return Vec::new();
    };
    root.children_named("si")
        .map(|si| {
            let mut text = String::new();
            for node in &si.children {
                if node.name == "t" {
                    node.collect_text(&mut text);
                } else if node.name == "r" {
                    if let Some(t) = node.child("t") {
                        t.collect_text(&mut text);
                    }
                }
            }
            if text.is_empty() {
                si.text_content()
            } else {
                text
            }
        })
        .collect()
}

fn parse_xlsx_bytes(bytes: &[u8]) -> Result<Vec<TableSheetPayload>, String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|_| "无法解析 XLSX 压缩包".to_string())?;
    let rels = parse_rels(&mut archive, "xl/workbook.xml")?;
    let wb_bytes = read_zip_entry(&mut archive, "xl/workbook.xml")?
        .ok_or_else(|| "XLSX 缺少 xl/workbook.xml".to_string())?;
    let wb_root = parse_xml(&String::from_utf8_lossy(&wb_bytes))?;
    let shared = parse_shared_strings(&mut archive);
    let styles = parse_xlsx_styles(&mut archive);

    let mut sheet_entries: Vec<(String, String)> = Vec::new();
    if let Some(sheets_node) = wb_root.child("sheets") {
        for sheet in sheets_node.children_named("sheet") {
            let name = sheet.attr("name").unwrap_or("Sheet").to_string();
            let rid = sheet.attr("id").unwrap_or("");
            if let Some((_, target)) = rels.get(rid) {
                sheet_entries.push((name, target.clone()));
            }
        }
    }
    if sheet_entries.is_empty() {
        sheet_entries.push(("Sheet1".to_string(), "xl/worksheets/sheet1.xml".to_string()));
    }

    let mut sheets = Vec::with_capacity(sheet_entries.len());
    for (name, target) in sheet_entries {
        let Some(ws_bytes) = read_zip_entry(&mut archive, &target)? else {
            continue;
        };
        let ws_root = parse_xml(&String::from_utf8_lossy(&ws_bytes))?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut max_cols = 0usize;
        let mut truncated = false;

        if let Some(sheet_data) = ws_root.child("sheetData") {
            for row_node in sheet_data.children_named("row") {
                let row_idx = row_node
                    .attr("r")
                    .and_then(|r| r.parse::<usize>().ok())
                    .map(|r| r.saturating_sub(1))
                    .unwrap_or(rows.len());
                if row_idx >= MAX_TABLE_ROWS {
                    truncated = true;
                    break;
                }
                while rows.len() <= row_idx {
                    rows.push(Vec::new());
                }
                let mut next_col = 0usize;
                for cell in row_node.children_named("c") {
                    let col_idx = cell
                        .attr("r")
                        .and_then(parse_cell_ref)
                        .map(|(_, c)| c)
                        .unwrap_or(next_col);
                    next_col = col_idx + 1;
                    if col_idx >= MAX_TABLE_COLUMNS {
                        truncated = true;
                        continue;
                    }
                    let cell_type = cell.attr("t").unwrap_or("");
                    let style_idx = cell
                        .attr("s")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    let value = match cell_type {
                        "s" => cell
                            .child("v")
                            .and_then(|v| v.text_content().trim().parse::<usize>().ok())
                            .and_then(|idx| shared.get(idx).cloned())
                            .unwrap_or_default(),
                        "inlineStr" => cell
                            .child("is")
                            .map(|is_node| is_node.text_content())
                            .unwrap_or_default(),
                        "str" | "e" => cell
                            .child("v")
                            .map(|v| v.text_content())
                            .unwrap_or_default(),
                        "b" => match cell.child("v").map(|v| v.text_content()).as_deref() {
                            Some("1") => "TRUE".to_string(),
                            Some("0") => "FALSE".to_string(),
                            Some(other) => other.to_string(),
                            None => String::new(),
                        },
                        _ => {
                            let raw = cell
                                .child("v")
                                .map(|v| v.text_content())
                                .unwrap_or_default();
                            if raw.is_empty() {
                                raw
                            } else {
                                let fmt = styles.get(style_idx).copied().unwrap_or(CellNumFormat::General);
                                format_xlsx_number(&raw, fmt)
                            }
                        }
                    };
                    let row_vec = &mut rows[row_idx];
                    if row_vec.len() <= col_idx {
                        row_vec.resize(col_idx + 1, String::new());
                    }
                    row_vec[col_idx] = value;
                    max_cols = max_cols.max(col_idx + 1);
                }
            }
        }

        let mut merges = Vec::new();
        if let Some(merge_cells) = ws_root.child("mergeCells") {
            for mc in merge_cells.children_named("mergeCell") {
                if let Some(area) = mc.attr("ref").and_then(parse_merge_ref) {
                    if area.top < MAX_TABLE_ROWS && area.left < MAX_TABLE_COLUMNS {
                        max_cols = max_cols.max(area.right.min(MAX_TABLE_COLUMNS - 1) + 1);
                        while rows.len() <= area.bottom.min(MAX_TABLE_ROWS - 1) {
                            rows.push(Vec::new());
                        }
                        merges.push(area);
                    }
                }
            }
        }

        sheets.push(TableSheetPayload {
            name,
            columns: max_cols,
            row_count: rows.len(),
            rows,
            merges,
            truncated,
            delimiter: None,
        });
    }

    Ok(sheets)
}

fn parse_ods_bytes(bytes: &[u8]) -> Result<Vec<TableSheetPayload>, String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|_| "无法解析 ODS 压缩包".to_string())?;
    let content_bytes = read_zip_entry(&mut archive, "content.xml")?
        .ok_or_else(|| "ODS 缺少 content.xml".to_string())?;
    let root = parse_xml(&String::from_utf8_lossy(&content_bytes))?;
    let Some(spreadsheet) = root
        .child("body")
        .and_then(|b| b.child("spreadsheet"))
    else {
        return Ok(Vec::new());
    };
    let mut sheets = Vec::new();
    for table in spreadsheet.children_named("table") {
        let name = table.attr("name").unwrap_or("Sheet").to_string();
        let mut rows = Vec::new();
        let mut max_cols = 0usize;
        let mut truncated = false;
        for row_node in table.children_named("table-row") {
            if rows.len() >= MAX_TABLE_ROWS {
                truncated = true;
                break;
            }
            let mut row = Vec::new();
            for cell in row_node.children_named("table-cell") {
                let repeat = cell
                    .attr("number-columns-repeated")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .min(64);
                let text = cell
                    .children_named("p")
                    .map(|p| p.text_content())
                    .collect::<Vec<_>>()
                    .join("\n");
                for _ in 0..repeat {
                    if row.len() >= MAX_TABLE_COLUMNS {
                        truncated = true;
                        break;
                    }
                    row.push(text.clone());
                }
            }
            while row.last().is_some_and(String::is_empty) {
                row.pop();
            }
            max_cols = max_cols.max(row.len());
            rows.push(row);
        }
        sheets.push(TableSheetPayload {
            name,
            columns: max_cols,
            row_count: rows.len(),
            rows,
            merges: Vec::new(),
            truncated,
            delimiter: None,
        });
    }
    Ok(sheets)
}

// ---------------------------------------------------------------------------
// DOCX -> Markdown + Embedded Media（对齐 Winc winc-preview/src/docx.rs）
// ---------------------------------------------------------------------------

#[derive(Default, Clone)]
struct RunFormat {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

#[derive(Default, Clone)]
struct StyleInfo {
    based_on: Option<String>,
    heading_level: Option<usize>,
    is_quote: bool,
    is_code: bool,
    num_id: Option<String>,
    num_ilvl: usize,
}

fn parse_docx_styles(root: &XmlNode) -> HashMap<String, StyleInfo> {
    let mut raw: HashMap<String, StyleInfo> = HashMap::new();
    for style in root.children_named("style") {
        let Some(id) = style.attr("styleId") else { continue };
        let name = style
            .child("name")
            .and_then(|n| n.attr("val"))
            .unwrap_or("")
            .to_ascii_lowercase();
        let based_on = style
            .child("basedOn")
            .and_then(|b| b.attr("val"))
            .map(str::to_string);
        let outline_lvl = style
            .child("pPr")
            .and_then(|p| p.child("outlineLvl"))
            .and_then(|o| o.attr("val"))
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&v| v < 6)
            .map(|v| v + 1);
        let heading_by_name = if name == "title" {
            Some(1)
        } else if name == "subtitle" {
            Some(2)
        } else if let Some(rest) = name.strip_prefix("heading ") {
            rest.trim().parse::<usize>().ok().filter(|&n| (1..=6).contains(&n))
        } else {
            None
        };
        let num_pr = style.child("pPr").and_then(|p| p.child("numPr"));
        let num_id = num_pr
            .and_then(|n| n.child("numId"))
            .and_then(|v| v.attr("val"))
            .map(str::to_string);
        let num_ilvl = num_pr
            .and_then(|n| n.child("ilvl"))
            .and_then(|v| v.attr("val"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let is_quote = name.contains("quote");
        let is_code = name.contains("code") || name.contains("verbatim");

        raw.insert(
            id.to_string(),
            StyleInfo {
                based_on,
                heading_level: heading_by_name.or(outline_lvl),
                is_quote,
                is_code,
                num_id,
                num_ilvl,
            },
        );
    }

    let mut resolved = HashMap::with_capacity(raw.len());
    for id in raw.keys() {
        let mut info = StyleInfo::default();
        let mut cursor = Some(id.as_str());
        let mut depth = 0usize;
        while let Some(cur) = cursor {
            if depth >= MAX_STYLE_DEPTH {
                break;
            }
            depth += 1;
            let Some(item) = raw.get(cur) else { break };
            if info.heading_level.is_none() {
                info.heading_level = item.heading_level;
            }
            info.is_quote |= item.is_quote;
            info.is_code |= item.is_code;
            if info.num_id.is_none() {
                info.num_id = item.num_id.clone();
                info.num_ilvl = item.num_ilvl;
            }
            cursor = item.based_on.as_deref();
        }
        resolved.insert(id.clone(), info);
    }
    resolved
}

fn parse_docx_numbering(root: &XmlNode) -> HashMap<(String, usize), bool> {
    // Returns (numId, ilvl) -> is_ordered
    let mut abstract_levels: HashMap<(String, usize), bool> = HashMap::new();
    for abs in root.children_named("abstractNum") {
        let Some(abs_id) = abs.attr("abstractNumId") else { continue };
        for lvl in abs.children_named("lvl") {
            let ilvl = lvl
                .attr("ilvl")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let fmt = lvl
                .child("numFmt")
                .and_then(|n| n.attr("val"))
                .unwrap_or("bullet");
            let ordered = !matches!(fmt, "bullet" | "none");
            abstract_levels.insert((abs_id.to_string(), ilvl), ordered);
        }
    }
    let mut num_map = HashMap::new();
    for num in root.children_named("num") {
        let Some(num_id) = num.attr("numId") else { continue };
        let Some(abs_id) = num.child("abstractNumId").and_then(|a| a.attr("val")) else {
            continue;
        };
        for ((a_id, ilvl), ordered) in &abstract_levels {
            if a_id == abs_id {
                num_map.insert((num_id.to_string(), *ilvl), *ordered);
            }
        }
    }
    num_map
}

fn image_mime_for_path(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn is_on(node: Option<&XmlNode>) -> bool {
    let Some(n) = node else { return false };
    !matches!(n.attr("val"), Some("0" | "false" | "off"))
}

fn escape_md_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

struct DocxConverter<'a> {
    archive: &'a mut ZipArchive<Cursor<&'a [u8]>>,
    rels: HashMap<String, (String, String)>,
    styles: HashMap<String, StyleInfo>,
    numbering: HashMap<(String, usize), bool>,
    footnotes: HashMap<String, String>,
    media: HashMap<String, String>,
    used_notes: Vec<(String, String)>,
}

impl<'a> DocxConverter<'a> {
    fn resolve_media(&mut self, rid: &str) -> Option<String> {
        let (_, target) = self.rels.get(rid)?;
        let target = target.clone();
        if self.media.contains_key(&target) {
            return Some(target);
        }
        let mime = image_mime_for_path(&target)?;
        let bytes = read_zip_entry(self.archive, &target).ok()??;
        let data_url = format!("data:{mime};base64,{}", encode_base64(&bytes));
        self.media.insert(target.clone(), data_url);
        Some(target)
    }

    fn convert_run(&mut self, run: &XmlNode) -> String {
        let rpr = run.child("rPr");
        let font = rpr
            .and_then(|r| r.child("rFonts"))
            .and_then(|f| f.attr("ascii").or_else(|| f.attr("hAnsi")))
            .unwrap_or("")
            .to_ascii_lowercase();
        let fmt = RunFormat {
            bold: is_on(rpr.and_then(|r| r.child("b"))),
            italic: is_on(rpr.and_then(|r| r.child("i"))),
            strike: is_on(rpr.and_then(|r| r.child("strike"))),
            code: font.contains("mono")
                || font.contains("consolas")
                || font.contains("courier")
                || font.contains("menlo")
                || rpr
                    .and_then(|r| r.child("rStyle"))
                    .and_then(|s| s.attr("val"))
                    .is_some_and(|v| v.to_ascii_lowercase().contains("code")),
        };

        let mut text = String::new();
        for child in &run.children {
            match child.name.as_str() {
                "t" => text.push_str(&child.text_content()),
                "tab" => text.push('\t'),
                "br" => text.push_str("  \n"),
                "drawing" | "pict" => {
                    if let Some(alt_and_rid) = find_blip_embed(child) {
                        if let Some(media_key) = self.resolve_media(&alt_and_rid.1) {
                            let alt = alt_and_rid.0.replace(['[', ']'], "");
                            return format!("![{alt}](docx-media://{media_key})");
                        }
                    }
                }
                "footnoteReference" | "endnoteReference" => {
                    if let Some(id) = child.attr("id") {
                        if let Some(note_text) = self.footnotes.get(id).cloned() {
                            if !self.used_notes.iter().any(|(k, _)| k == id) {
                                self.used_notes.push((id.to_string(), note_text));
                            }
                            text.push_str(&format!("[^{id}]"));
                        }
                    }
                }
                _ => {}
            }
        }

        if text.is_empty() {
            return String::new();
        }
        if fmt.code {
            let trimmed = text.replace('`', "'");
            return format!("`{trimmed}`");
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return text;
        }
        let leading_ws = &text[..text.len() - text.trim_start().len()];
        let trailing_ws = &text[text.trim_end().len()..];
        let mut inner = escape_md_text(trimmed);
        if fmt.strike {
            inner = format!("~~{inner}~~");
        }
        if fmt.italic {
            inner = format!("*{inner}*");
        }
        if fmt.bold {
            inner = format!("**{inner}**");
        }
        format!("{leading_ws}{inner}{trailing_ws}")
    }

    fn convert_inlines(&mut self, parent: &XmlNode) -> String {
        let mut out = String::new();
        for child in &parent.children {
            match child.name.as_str() {
                "r" => out.push_str(&self.convert_run(child)),
                "hyperlink" => {
                    let label = self.convert_inlines(child);
                    let target = child
                        .attr("id")
                        .and_then(|rid| self.rels.get(rid))
                        .map(|(_, t)| t.clone());
                    if let Some(href) = target {
                        let shown = if label.trim().is_empty() {
                            href.clone()
                        } else {
                            label
                        };
                        out.push_str(&format!("[{}]({})", shown.trim(), href));
                    } else {
                        out.push_str(&label);
                    }
                }
                "ins" | "smartTag" | "sdt" | "sdtContent" => {
                    out.push_str(&self.convert_inlines(child));
                }
                "del" | "moveFrom" => {}
                _ => {}
            }
        }
        out
    }

    fn convert_paragraph(&mut self, p: &XmlNode) -> Option<(String, bool)> {
        let ppr = p.child("pPr");
        let style_id = ppr.and_then(|pr| pr.child("pStyle")).and_then(|s| s.attr("val"));
        let style = style_id.and_then(|id| self.styles.get(id)).cloned().unwrap_or_default();

        if ppr.and_then(|pr| pr.child("pBdr")).and_then(|b| b.child("bottom")).is_some()
            && self.convert_inlines(p).trim().is_empty()
        {
            return Some(("---".to_string(), false));
        }

        let inline = self.convert_inlines(p);
        let text = inline.trim();
        if text.is_empty() {
            return None;
        }

        if let Some(level) = style.heading_level {
            let prefix = "#".repeat(level.clamp(1, 6));
            return Some((format!("{prefix} {text}"), false));
        }
        if style.is_code {
            return Some((format!("```\n{text}\n```"), false));
        }
        if style.is_quote {
            let quoted = text
                .lines()
                .map(|line| format!("> {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            return Some((quoted, false));
        }

        let num_pr = ppr.and_then(|pr| pr.child("numPr"));
        let num_id = num_pr
            .and_then(|n| n.child("numId"))
            .and_then(|v| v.attr("val"))
            .map(str::to_string)
            .or(style.num_id);
        let ilvl = num_pr
            .and_then(|n| n.child("ilvl"))
            .and_then(|v| v.attr("val"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(style.num_ilvl);

        if let Some(nid) = num_id.filter(|id| id != "0") {
            let ordered = self
                .numbering
                .get(&(nid, ilvl))
                .copied()
                .unwrap_or(false);
            let indent = "  ".repeat(ilvl.min(6));
            let marker = if ordered { "1." } else { "-" };
            return Some((format!("{indent}{marker} {text}"), true));
        }

        Some((text.to_string(), false))
    }

    fn convert_table(&mut self, tbl: &XmlNode) -> Option<String> {
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut cols = 0usize;
        for tr in tbl.children_named("tr") {
            let mut row = Vec::new();
            for tc in tr.children_named("tc") {
                let mut cell_lines = Vec::new();
                for p in tc.children_named("p") {
                    let line = self.convert_inlines(p).trim().replace('|', "\\|");
                    if !line.is_empty() {
                        cell_lines.push(line);
                    }
                }
                row.push(cell_lines.join("<br>"));
            }
            if !row.is_empty() {
                cols = cols.max(row.len());
                rows.push(row);
            }
        }
        if rows.is_empty() || cols == 0 {
            return None;
        }
        let mut out = String::new();
        for (idx, row) in rows.iter().enumerate() {
            out.push('|');
            for c in 0..cols {
                out.push(' ');
                out.push_str(row.get(c).map(String::as_str).unwrap_or(""));
                out.push_str(" |");
            }
            out.push('\n');
            if idx == 0 {
                out.push('|');
                out.push_str(&" --- |".repeat(cols));
                out.push('\n');
            }
        }
        out.pop();
        Some(out)
    }

    fn convert_blocks(&mut self, container: &XmlNode) -> String {
        let mut blocks: Vec<(String, bool)> = Vec::new();
        for node in &container.children {
            match node.name.as_str() {
                "p" => {
                    if let Some(block) = self.convert_paragraph(node) {
                        blocks.push(block);
                    }
                }
                "tbl" => {
                    if let Some(table) = self.convert_table(node) {
                        blocks.push((table, false));
                    }
                }
                "sdt" | "sdtContent" => {
                    let nested = self.convert_blocks(node);
                    if !nested.trim().is_empty() {
                        blocks.push((nested.trim().to_string(), false));
                    }
                }
                _ => {}
            }
        }

        let mut markdown = String::new();
        let mut prev_list = false;
        for (text, is_list) in blocks {
            if !markdown.is_empty() {
                markdown.push_str(if is_list && prev_list { "\n" } else { "\n\n" });
            }
            markdown.push_str(&text);
            prev_list = is_list;
        }
        for (id, note) in &self.used_notes {
            markdown.push_str(&format!("\n\n[^{id}]: {note}"));
        }
        if !markdown.is_empty() {
            markdown.push('\n');
        }
        markdown
    }
}

fn find_blip_embed(node: &XmlNode) -> Option<(String, String)> {
    let mut alt = String::new();
    let mut rid = None;
    let mut stack = vec![node];
    while let Some(cur) = stack.pop() {
        if cur.name == "docPr" {
            if let Some(descr) = cur.attr("descr").or_else(|| cur.attr("name")) {
                alt = descr.to_string();
            }
        } else if cur.name == "blip" {
            if let Some(embed) = cur.attr("embed") {
                rid = Some(embed.to_string());
                break;
            }
        }
        for child in cur.children.iter().rev() {
            stack.push(child);
        }
    }
    rid.map(|id| (alt, id))
}

fn convert_docx_bytes(bytes: &[u8]) -> Result<(String, HashMap<String, String>), String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|_| "无效的 DOCX 压缩包".to_string())?;
    let main_part = "word/document.xml";
    let doc_bytes = read_zip_entry(&mut archive, main_part)?
        .ok_or_else(|| "DOCX 缺少主文档内容".to_string())?;
    let doc_root = parse_xml(&String::from_utf8_lossy(&doc_bytes))?;
    let rels = parse_rels(&mut archive, main_part)?;

    let styles = match read_zip_entry(&mut archive, "word/styles.xml")? {
        Some(b) => parse_xml(&String::from_utf8_lossy(&b))
            .map(|r| parse_docx_styles(&r))
            .unwrap_or_default(),
        None => HashMap::new(),
    };
    let numbering = match read_zip_entry(&mut archive, "word/numbering.xml")? {
        Some(b) => parse_xml(&String::from_utf8_lossy(&b))
            .map(|r| parse_docx_numbering(&r))
            .unwrap_or_default(),
        None => HashMap::new(),
    };
    let mut footnotes = HashMap::new();
    for part in ["word/footnotes.xml", "word/endnotes.xml"] {
        if let Ok(Some(b)) = read_zip_entry(&mut archive, part) {
            if let Ok(root) = parse_xml(&String::from_utf8_lossy(&b)) {
                for note in &root.children {
                    if let Some(id) = note.attr("id") {
                        let note_text = note.text_content().trim().to_string();
                        if !note_text.is_empty() && !matches!(id, "0" | "-1") {
                            footnotes.insert(id.to_string(), note_text);
                        }
                    }
                }
            }
        }
    }

    let body = doc_root
        .child("body")
        .ok_or_else(|| "DOCX 缺少 body 节点".to_string())?;

    let mut converter = DocxConverter {
        archive: &mut archive,
        rels,
        styles,
        numbering,
        footnotes,
        media: HashMap::new(),
        used_notes: Vec::new(),
    };
    let markdown = converter.convert_blocks(body);
    Ok((markdown, converter.media))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_utils::display_path;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            for (name, data) in entries {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn parses_csv_with_quoted_multiline_and_delimiter_sniffing() {
        let dir = tempfile::tempdir().unwrap();
        let csv_path = dir.path().join("metrics.csv");
        std::fs::write(&csv_path, "\u{feff}name,notes,score\n\"Alice\",\"line 1\nline 2\",98.5\nBob,ok,100\n").unwrap();

        let doc = parse_project_table_blocking(display_path(dir.path()), display_path(&csv_path)).unwrap();
        assert_eq!(doc.sheets.len(), 1);
        assert_eq!(doc.sheets[0].delimiter.as_deref(), Some(","));
        assert_eq!(doc.sheets[0].columns, 3);
        assert_eq!(doc.sheets[0].rows[1], vec!["Alice", "line 1\nline 2", "98.5"]);
    }

    #[test]
    fn parses_xlsx_shared_strings_dates_percents_and_merges() {
        let workbook = br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Summary" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
        let rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships>
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
        let shared = br#"<?xml version="1.0" encoding="UTF-8"?>
<sst><si><t>Report Title</t></si><si><t>Done</t></si></sst>"#;
        let styles = br#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet><cellXfs><xf numFmtId="0"/><xf numFmtId="9"/></cellXfs></styleSheet>"#;
        let sheet = br#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet>
  <sheetData>
    <row r="1"><c r="A1" t="s"><v>0</v></c></row>
    <row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" s="1"><v>0.75</v></c></row>
  </sheetData>
  <mergeCells><mergeCell ref="A1:B1"/></mergeCells>
</worksheet>"#;
        let bytes = build_zip(&[
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/sharedStrings.xml", shared),
            ("xl/styles.xml", styles),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let xlsx_path = dir.path().join("book.xlsx");
        std::fs::write(&xlsx_path, bytes).unwrap();

        let doc = parse_project_table_blocking(display_path(dir.path()), display_path(&xlsx_path)).unwrap();
        assert_eq!(doc.sheets[0].name, "Summary");
        assert_eq!(doc.sheets[0].rows[0], vec!["Report Title"]);
        assert_eq!(doc.sheets[0].rows[1], vec!["Done", "75%"]);
        assert_eq!(
            doc.sheets[0].merges,
            vec![TableMergeArea { top: 0, left: 0, bottom: 0, right: 1 }]
        );
    }

    #[test]
    fn converts_docx_to_reflowable_markdown_with_tables_and_media() {
        let styles = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>
</w:styles>"#;
        let rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships>
  <Relationship Id="rImg1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/logo.png"/>
</Relationships>"#;
        let document = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">
  <w:body>
    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Spec Overview</w:t></w:r></w:p>
    <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Ready</w:t></w:r><w:r><w:t> for review</w:t></w:r></w:p>
    <w:p><w:r><w:drawing><wp:docPr id="1" name="Logo"/><a:blip r:embed="rImg1"/></w:drawing></w:r></w:p>
    <w:tbl>
      <w:tr><w:tc><w:p><w:r><w:t>Key</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Val</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
  </w:body>
</w:document>"#;
        let bytes = build_zip(&[
            ("word/styles.xml", styles),
            ("word/_rels/document.xml.rels", rels),
            ("word/document.xml", document),
            ("word/media/logo.png", b"\x89PNG\r\n\x1a\n"),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let docx_path = dir.path().join("spec.docx");
        std::fs::write(&docx_path, bytes).unwrap();

        let payload = parse_project_docx_blocking(display_path(dir.path()), display_path(&docx_path)).unwrap();
        assert!(payload.markdown.contains("# Spec Overview"));
        assert!(payload.markdown.contains("**Ready** for review"));
        assert!(payload.markdown.contains("![Logo](docx-media://word/media/logo.png)"));
        assert!(payload.markdown.contains("| Key | Val |"));
        assert!(payload.media.contains_key("word/media/logo.png"));
    }

    #[test]
    fn reads_hex_chunks_with_offset_and_clamped_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let bin_path = dir.path().join("sample.bin");
        std::fs::write(&bin_path, b"0123456789ABCDEF").unwrap();

        let chunk = read_project_hex_chunk_blocking(
            display_path(dir.path()),
            display_path(&bin_path),
            10,
            Some(32),
        )
        .unwrap();
        assert_eq!(chunk.size_bytes, 16);
        assert_eq!(chunk.offset, 10);
        assert_eq!(chunk.length, 6);
        assert_eq!(chunk.data_base64, encode_base64(b"ABCDEF"));
    }
}
