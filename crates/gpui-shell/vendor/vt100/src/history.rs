//! 内存回滚。热区保留原始行，冷区按页共享，解码范围仅限当前可见历史。
use crate::{attrs::Attrs, row::Row, Cell};
use std::{collections::VecDeque, mem::size_of, sync::Arc};

const HOT: usize = 256;
const PAGE: usize = 256;
const BUDGET: usize = 96 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default)]
struct Index {
    text: u32,
    styles: u32,
    flags: u32,
    cols: u16,
    wrapped: bool,
}
#[derive(Debug, Default, Clone)]
struct Page {
    rows: Vec<Index>,
    text: String,
    styles: Vec<(u16, Attrs)>,
    flags: Vec<(u16, u8)>,
}
impl Page {
    fn bytes(&self) -> usize {
        self.text.capacity()
            + self.rows.capacity() * size_of::<Index>()
            + self.styles.capacity() * size_of::<(u16, Attrs)>()
            + self.flags.capacity() * size_of::<(u16, u8)>()
            + size_of::<Page>()
    }
    fn tail(&self) -> Index {
        Index {
            text: self.text.len() as u32,
            styles: self.styles.len() as u32,
            flags: self.flags.len() as u32,
            ..Default::default()
        }
    }
    fn push(&mut self, row: &Row) {
        self.rows.push(Index {
            cols: row.cells.len() as u16,
            wrapped: row.wrapped(),
            ..self.tail()
        });
        let mut style = Attrs::default();
        // 仅裁掉真正的空格位，保留写入的空格、背景色及宽字符续格。
        let end = row
            .cells
            .iter()
            .rposition(|c| c != &Cell::new())
            .map_or(0, |x| x + 1);
        for (i, c) in row.cells[..end].iter().enumerate() {
            let (flags, attrs) = c.packed();
            if attrs != style {
                self.styles.push((i as u16, attrs));
                style = attrs;
            }
            if flags != 1 {
                self.flags.push((i as u16, flags));
            }
            if c.has_contents() {
                self.text.push_str(c.contents())
            } else if !c.is_wide_continuation() {
                self.text.push(' ')
            }
        }
    }
    fn range(&self, i: usize) -> (Index, Index) {
        (
            self.rows[i],
            self.rows.get(i + 1).copied().unwrap_or_else(|| self.tail()),
        )
    }
    fn text(&self, i: usize) -> &str {
        let (a, b) = self.range(i);
        &self.text[a.text as usize..b.text as usize]
    }
    fn decode(&self, i: usize) -> Row {
        let (a, b) = self.range(i);
        let mut row = Row::new(a.cols);
        let mut styles = self.styles[a.styles as usize..b.styles as usize]
            .iter()
            .peekable();
        let mut markers = self.flags[a.flags as usize..b.flags as usize]
            .iter()
            .peekable();
        let mut bytes = self.text(i).as_bytes();
        let mut attrs = Attrs::default();
        for (x, cell) in row.cells.iter_mut().enumerate() {
            if bytes.is_empty() && markers.peek().is_none() {
                break;
            }
            if let Some((_, v)) = styles.next_if(|v| usize::from(v.0) == x) {
                attrs = *v
            }
            let flags = markers
                .next_if(|v| usize::from(v.0) == x)
                .map_or(1, |v| v.1);
            let consumed = cell.restore(flags, attrs, bytes);
            bytes = &bytes[consumed..];
        }
        row.wrap(a.wrapped);
        row
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    hot: VecDeque<Arc<Row>>,
    pages: VecDeque<Arc<Page>>,
    skipped: usize,
    cold: usize,
    pub bytes: usize,
    pub total: u64,
    start: u64,
    window: VecDeque<Arc<Row>>,
}
impl History {
    pub fn len(&self) -> usize {
        self.hot.len() + self.cold
    }
    fn pop_page(&mut self) {
        if let Some(p) = self.pages.pop_front() {
            self.bytes -= p.bytes();
            self.cold -= p.rows.len() - self.skipped;
            self.skipped = 0;
        }
    }
    pub fn truncate_front(&mut self, limit: usize) {
        let mut excess = self.len().saturating_sub(limit);
        while excess > 0 {
            let Some(page) = self.pages.front() else {
                self.hot.drain(..excess);
                break;
            };
            let remaining = page.rows.len() - self.skipped;
            if remaining > excess {
                self.skipped += excess;
                self.cold -= excess;
                break;
            }
            excess -= remaining;
            self.pop_page();
        }
    }

    fn pack(&mut self, row: &Row) {
        if self.pages.back().map_or(true, |p| p.rows.len() == PAGE) {
            self.bytes += size_of::<Page>();
            self.pages.push_back(Arc::default());
        }
        if let Some(page) = self.pages.back_mut() {
            self.bytes -= page.bytes();
            Arc::make_mut(page).push(row);
            self.bytes += page.bytes();
            self.cold += 1;
        }
    }
    // 后台终端无需为最近的行长期保留整行单元格。只试写末页与新页，
    // 若压缩不能节省空间或超出预算，则不改变原历史。
    pub fn compact(&mut self) {
        if self.hot.len() < 8 {
            return;
        }
        let mut packed = Self::default();
        let tail = self.pages.back().filter(|page| page.rows.len() < PAGE);
        let old = tail.map_or(0, |page| page.bytes());
        if let Some(page) = tail {
            packed.pages.push_back(page.clone());
            packed.bytes = old;
        }
        let mut raw = 0;
        for row in &self.hot {
            raw += row.cells.capacity() * size_of::<Cell>();
            packed.pack(row);
        }
        let bytes = self.bytes - old + packed.bytes;
        if bytes > BUDGET || bytes >= self.bytes + raw {
            return;
        }
        if old > 0 {
            self.pages.pop_back();
        }
        self.pages.append(&mut packed.pages);
        self.cold += self.hot.len();
        self.bytes = bytes;
        self.hot = VecDeque::new();
    }

    pub fn push(&mut self, row: Row, limit: usize) {
        self.total += 1;
        self.hot.push_back(Arc::new(row));
        if self.hot.len() > HOT.min(limit) {
            if let Some(row) = self.hot.pop_front().filter(|_| limit > HOT) {
                self.pack(&row);
            }
        }
        // 压缩后的末页允许不满 PAGE，淘汰时按实际行数处理。
        self.truncate_front(limit);
        while self.bytes > BUDGET {
            self.pop_page()
        }
    }
    pub fn candidate(&self, index: usize, query: &str) -> bool {
        if index >= self.cold {
            return true;
        }
        let n = index + self.skipped;
        self.pages[n / PAGE].text(n % PAGE).contains(query)
    }
    fn get(&self, index: usize) -> Arc<Row> {
        if index >= self.cold {
            return self.hot[index - self.cold].clone();
        }
        let n = index + self.skipped;
        Arc::new(self.pages[n / PAGE].decode(n % PAGE))
    }
    pub fn position(&mut self, offset: usize, height: usize) {
        let start = self.total - offset as u64;
        let count = height.min(offset);
        if start >= self.start {
            let drop = (start - self.start).min(self.window.len() as u64) as usize;
            self.window.drain(..drop);
        } else {
            let gap = (self.start - start).min(count as u64) as usize;
            self.window.truncate(count - gap);
            for i in (0..gap).rev() {
                self.window.push_front(self.get(self.len() - offset + i));
            }
        }
        self.start = start;
        self.window.truncate(count);
        while self.window.len() < count {
            self.window
                .push_back(self.get(self.len() - offset + self.window.len()));
        }
    }
    pub fn visible(&self) -> impl Iterator<Item = &Row> {
        self.window.iter().map(AsRef::as_ref)
    }
}
