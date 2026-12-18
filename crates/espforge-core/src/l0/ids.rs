//! Interned string ids, node ids, spans and slices.
//!
//! `StrId` equality is integer equality. A `StringTable` holds the bundled
//! static text first and appends runtime-interned text after it. One table
//! belongs to one board or session.

use std::fmt;
use std::ops::Range;
use std::str::from_utf8;

/// An interned string id. Valid only with the `StringTable` that made it.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StrId(pub u32);

impl StrId {
    /// An id from its table index.
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The table index as a number.
    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

/// An index into `Board.nodes`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

impl NodeId {
    /// An id from its node index.
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The node index as a number.
    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

/// A byte range into the original source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl From<Range<usize>> for Span {
    fn from(range: Range<usize>) -> Self {
        Span::new(range.start as u32, range.end as u32)
    }
}

impl Span {
    /// A span from its byte offsets.
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }

    /// The number of bytes the span covers.
    pub const fn len(self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    /// Whether the span covers no bytes.
    pub const fn is_empty(self) -> bool {
        self.start >= self.end
    }

    /// The span as a standard range.
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// A range of entries in a board arena: `start` is the first index and `len`
/// is the number of entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Slice {
    pub start: u32,
    pub len: u32,
}

impl Slice {
    /// An empty slice at index zero.
    pub const EMPTY: Self = Self { start: 0, len: 0 };

    /// A slice from its start index and length.
    pub const fn new(start: u32, len: u32) -> Self {
        Self { start, len }
    }

    /// Whether the slice holds no entries.
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }

    /// The slice as a standard index range.
    pub fn range(self) -> Range<usize> {
        let start = self.start as usize;
        start..start.saturating_add(self.len as usize)
    }

    /// Borrow the entries from an arena. Out-of-bounds ranges clamp to the
    /// arena end; an out-of-bounds start yields an empty slice.
    pub fn get<T>(self, arena: &[T]) -> &[T] {
        let start = self.start as usize;
        let end = start.saturating_add(self.len as usize);
        if start >= arena.len() {
            return &[];
        }
        &arena[start..end.min(arena.len())]
    }
}

static EMPTY_OFFSETS: [u32; 1] = [0];

/// Bundled and runtime-interned text for one board or session.
///
/// The static part is generated at build time: `static_offsets` has `N + 1`
/// byte offsets into `static_blob`. Runtime strings are appended in insertion
/// order after the static ids. Interning the same text twice returns the same
/// id, and interning a string that is already bundled returns its static id.
#[derive(Clone)]
pub struct StringTable {
    static_blob: &'static [u8],
    static_offsets: &'static [u32],
    dynamic: Vec<u8>,
    dynamic_offsets: Vec<u32>,
}

impl StringTable {
    /// A table over a bundled blob and its `N + 1` byte offsets.
    pub fn new(static_blob: &'static [u8], static_offsets: &'static [u32]) -> Self {
        Self {
            static_blob,
            static_offsets,
            dynamic: Vec::new(),
            dynamic_offsets: vec![0],
        }
    }

    /// A table with no bundled strings.
    pub fn empty() -> Self {
        Self::new(&[], &EMPTY_OFFSETS)
    }

    /// The number of bundled strings.
    pub fn static_len(&self) -> usize {
        self.static_offsets.len().saturating_sub(1)
    }

    /// The number of runtime-interned strings.
    pub fn dynamic_len(&self) -> usize {
        self.dynamic_offsets.len().saturating_sub(1)
    }

    /// The total number of strings.
    pub fn len(&self) -> usize {
        self.static_len() + self.dynamic_len()
    }

    /// Whether the table has no strings.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn static_text(&self, index: usize) -> Option<&str> {
        if index >= self.static_len() {
            return None;
        }
        let start = *self.static_offsets.get(index)? as usize;
        let end = *self.static_offsets.get(index + 1)? as usize;
        from_utf8(self.static_blob.get(start..end)?).ok()
    }

    fn dynamic_text(&self, index: usize) -> Option<&str> {
        if index >= self.dynamic_len() {
            return None;
        }
        let start = *self.dynamic_offsets.get(index)? as usize;
        let end = *self.dynamic_offsets.get(index + 1)? as usize;
        from_utf8(self.dynamic.get(start..end)?).ok()
    }

    /// The text for `id`, or `None` when the id is not in this table.
    pub fn get(&self, id: StrId) -> Option<&str> {
        let index = id.0 as usize;
        let static_len = self.static_len();
        if index < static_len {
            self.static_text(index)
        } else {
            self.dynamic_text(index - static_len)
        }
    }

    /// The id for `text` if it is already in the table.
    pub fn lookup(&self, text: &str) -> Option<StrId> {
        let bytes = text.as_bytes();
        for index in 0..self.static_len() {
            if self
                .static_text(index)
                .is_some_and(|s| s.as_bytes() == bytes)
            {
                return Some(StrId(index as u32));
            }
        }
        let static_len = self.static_len();
        for index in 0..self.dynamic_len() {
            if self
                .dynamic_text(index)
                .is_some_and(|s| s.as_bytes() == bytes)
            {
                return Some(StrId((static_len + index) as u32));
            }
        }
        None
    }

    /// Intern `text` and return its stable id.
    pub fn intern(&mut self, text: &str) -> StrId {
        if let Some(id) = self.lookup(text) {
            return id;
        }
        let static_len = self.static_len();
        let dynamic_index = self.dynamic_len();
        self.dynamic.extend_from_slice(text.as_bytes());
        let end = self.dynamic.len();
        debug_assert!(end <= u32::MAX as usize);
        self.dynamic_offsets.push(end as u32);
        let index = static_len + dynamic_index;
        debug_assert!(index <= u32::MAX as usize);
        StrId(index as u32)
    }
}

impl Default for StringTable {
    fn default() -> Self {
        Self::empty()
    }
}

impl fmt::Debug for StringTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StringTable")
            .field("static_len", &self.static_len())
            .field("dynamic_len", &self.dynamic_len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOB: &str = "blinkesp32c3gpio";
    const OFFSETS: &[u32] = &[0, 5, 12, 16];

    #[test]
    fn static_ids_are_stable() {
        let table = StringTable::new(BLOB.as_bytes(), OFFSETS);
        assert_eq!(table.static_len(), 3);
        assert_eq!(table.dynamic_len(), 0);
        assert_eq!(table.len(), 3);
        assert_eq!(table.get(StrId(0)), Some("blink"));
        assert_eq!(table.get(StrId(1)), Some("esp32c3"));
        assert_eq!(table.get(StrId(2)), Some("gpio"));
        assert_eq!(table.get(StrId(3)), None);
        assert_eq!(table.lookup("esp32c3"), Some(StrId(1)));
        assert_eq!(StrId(1), StrId::new(1));
    }

    #[test]
    fn interning_is_deterministic_and_reuses_ids() {
        let mut first = StringTable::new(BLOB.as_bytes(), OFFSETS);
        let mut second = StringTable::new(BLOB.as_bytes(), OFFSETS);
        for table in [&mut first, &mut second] {
            assert_eq!(table.intern("red"), StrId(3));
            assert_eq!(table.intern("gpio"), StrId(2), "static text keeps its id");
            assert_eq!(table.intern("red"), StrId(3), "repeat returns the same id");
            assert_eq!(table.intern("blue"), StrId(4));
            assert_eq!(table.intern(""), StrId(5));
        }
        assert_eq!(first.len(), 6);
        assert_eq!(first.get(StrId(3)), Some("red"));
        assert_eq!(first.get(StrId(4)), Some("blue"));
        assert_eq!(first.get(StrId(5)), Some(""));
        assert_eq!(first.get(StrId(6)), None);
        assert_eq!(first.len(), second.len());
        for index in 0..first.len() as u32 {
            assert_eq!(first.get(StrId(index)), second.get(StrId(index)));
        }
    }

    #[test]
    fn an_empty_table_interns_from_zero() {
        let mut table = StringTable::empty();
        assert!(table.is_empty());
        assert_eq!(table.intern("first"), StrId(0));
        assert_eq!(table.intern("second"), StrId(1));
        assert_eq!(table.get(StrId(0)), Some("first"));
        assert_eq!(table.get(StrId(1)), Some("second"));
        assert_eq!(table.get(StrId(2)), None);
    }

    #[test]
    fn invalid_static_offsets_do_not_panic() {
        const BAD: &[u32] = &[0, 99];
        let table = StringTable::new(b"short".as_slice(), BAD);
        assert_eq!(table.get(StrId(0)), None);
        assert_eq!(table.lookup("short"), None);
    }

    #[test]
    fn spans_and_slices_report_their_shape() {
        let span = Span::new(4, 10);
        assert_eq!(span.len(), 6);
        assert!(!span.is_empty());
        assert_eq!(span.range(), 4..10);
        assert!(Span::new(3, 3).is_empty());
        assert_eq!(Span::new(5, 2).len(), 0);

        let slice = Slice::new(2, 2);
        assert_eq!(slice.range(), 2..4);
        assert!(!slice.is_empty());
        assert!(Slice::EMPTY.is_empty());
        let arena = [10, 20, 30, 40];
        assert_eq!(slice.get(&arena), &[30, 40]);
        assert_eq!(Slice::new(3, 9).get(&arena), &[40]);
        assert_eq!(Slice::new(9, 1).get(&arena), &[] as &[i32]);
    }
}
