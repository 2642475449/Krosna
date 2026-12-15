#[derive(Clone, Copy, Default)]
pub(super) enum Locale {
    #[default]
    English,
    Chinese,
    Japanese,
}

impl Locale {
    pub fn from_tag(tag: &str) -> Self {
        match tag.split('-').next() {
            Some("zh") => Self::Chinese,
            Some("ja") => Self::Japanese,
            _ => Self::English,
        }
    }

    pub fn text(self, en: &'static str) -> &'static str {
        let (zh, ja) = match en {
            "Revert change"=>("回滚此更改","この変更を元に戻す"),
            "Stage change"=>("暂存此更改","この変更をステージ"),
            "Unstage change"=>("取消暂存此更改","この変更のステージを解除"),
            "Add next occurrence"=>("选中下一处相同内容","次の一致箇所を選択に追加"),
            "Show suggestions"=>("显示补全建议","補完候補を表示"),
            "No suggestions"=>("当前位置没有补全建议","補完候補がありません"),
            "Cut"=>("剪切","切り取り"),
            "Copy"=>("复制","コピー"),
            "Paste"=>("粘贴","貼り付け"),
            "Select all"=>("全选","すべて選択"),
            "Replace"=>("替换","置換"),
            "Save"=>("保存","保存"),
            "Save or discard changes before reloading."=>("请先保存或放弃更改，再重新加载。","再読み込みする前に変更を保存または破棄してください。"),
            "Preview · Preparing full document…" => ("预览 · 正在准备完整文档…", "プレビュー · ファイル全体を読み込み中…"),
            "Restore unsaved changes? Choose No to discard them, or Cancel to keep the recovery file."=>(
                "要恢复未保存的更改吗？选择“否”将丢弃更改，选择“取消”会保留恢复文件。",
                "未保存の変更を復元しますか？「いいえ」で変更を破棄し、「キャンセル」で復元ファイルを保持します。"),
            "The file on disk has changed. Discard the recovery data and open the disk version?"=>(
                "磁盘上的文件已更改。要丢弃恢复数据并打开磁盘版本吗？",
                "ディスク上のファイルが変更されました。復元データを破棄してディスク上のファイルを開きますか？"),
            "Opening cancelled. Recovery data kept."=>("已取消打开，恢复数据已保留。","開く操作をキャンセルし、復元データを保持しました。"),
            "Save changes before closing?" => {
                ("关闭前保存更改吗？", "変更を保存してから閉じますか？")
            }
            "Cannot start search timer" => ("无法开始搜索", "検索を開始できません"),
            "Saved" => ("已保存", "保存済み"),
            "No match" => ("未找到匹配项", "一致する項目がありません"),
            "Wrapped to end" => ("已从末尾继续查找", "末尾から検索を続けました"),
            "Wrapped to start" => ("已从开头继续查找", "先頭から検索を続けました"),
            "Searching…   Esc · Cancel" => {
                ("搜索中…   Esc · 取消", "検索中…   Esc · キャンセル")
            }
            "Line outside document" => ("请输入文件内的有效行号", "有効な行番号を入力してください"),
            "Type a search string" => ("请输入查找内容", "検索する文字列を入力してください"),
            "Search input exceeds 64 KiB" => {
                ("查找内容超过 64 KiB", "検索文字列が 64 KiB を超えています")
            }
            "Selection exceeds 16 MiB clipboard limit" => (
                "选区超过剪贴板的 16 MiB 限制",
                "選択範囲がクリップボードの上限 16 MiB を超えています",
            ),
            "Find" => ("查找", "検索"),
            "Go to definition" => ("转到定义", "定義へ移動"),
            "Find references" => ("查找引用", "参照を検索"),
            "Go to line" => ("转到行", "行へ移動"),
            "Find to replace" => ("查找替换目标", "置換する文字列を検索"),
            "Replace with" => ("替换为", "置換後の文字列"),
            "Enter · Apply     Esc · Cancel" => (
                "Enter · 确定     Esc · 取消",
                "Enter · 適用     Esc · キャンセル",
            ),
            _ => return en,
        };
        match self {
            Self::English => en,
            Self::Chinese => zh,
            Self::Japanese => ja,
        }
    }
}
