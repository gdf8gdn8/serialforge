use crate::types::TerminalEntry;
use std::collections::VecDeque;

/// Bounded byte ring buffer that enforces both maximum byte capacity and maximum line count
/// in amortized O(1) per byte without `Vec::drain` memory shifts.
#[derive(Debug, Clone)]
pub struct TerminalByteRing {
    buf: VecDeque<u8>,
    newline_count: usize,
    max_bytes: usize,
    max_lines: usize,
}

impl TerminalByteRing {
    #[must_use]
    pub fn new(max_bytes: usize, max_lines: usize) -> Self {
        let max_bytes = max_bytes.max(1);
        let max_lines = max_lines.max(1);
        Self {
            buf: VecDeque::with_capacity(max_bytes.min(64 * 1024)),
            newline_count: 0,
            max_bytes,
            max_lines,
        }
    }

    pub fn set_limits(&mut self, max_bytes: usize, max_lines: usize) {
        self.max_bytes = max_bytes.max(1);
        self.max_lines = max_lines.max(1);
        self.enforce_limits();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    #[must_use]
    pub fn newline_count(&self) -> usize {
        self.newline_count
    }

    pub fn clear(&mut self) {
        self.buf.clear();
        self.newline_count = 0;
    }

    #[cfg(test)]
    pub fn replace_with(&mut self, bytes: &[u8]) {
        self.clear();
        self.push_slice(bytes);
    }

    pub fn push_slice(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }

        let slice = if bytes.len() >= self.max_bytes {
            self.clear();
            &bytes[bytes.len() - self.max_bytes..]
        } else {
            bytes
        };

        for &b in slice {
            if b == b'\n' {
                self.newline_count += 1;
            }
            self.buf.push_back(b);
        }

        self.enforce_limits();
    }

    fn enforce_limits(&mut self) {
        while self.buf.len() > self.max_bytes {
            if let Some(b) = self.buf.pop_front()
                && b == b'\n'
            {
                self.newline_count = self.newline_count.saturating_sub(1);
            }
        }

        while self.newline_count > self.max_lines {
            if let Some(b) = self.buf.pop_front() {
                if b == b'\n' {
                    self.newline_count = self.newline_count.saturating_sub(1);
                }
            } else {
                break;
            }
        }
    }

    #[must_use]
    pub fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.buf.len());
        let (front, back) = self.buf.as_slices();
        out.extend_from_slice(front);
        out.extend_from_slice(back);
        out
    }
}

/// Bounded ring buffer of [`TerminalEntry`] packets enforcing both entry count and payload byte caps.
#[derive(Debug, Clone)]
pub struct TerminalEntryRing {
    entries: VecDeque<TerminalEntry>,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl TerminalEntryRing {
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let max_entries = max_entries.max(1);
        let max_bytes = max_bytes.max(1);
        Self {
            entries: VecDeque::with_capacity(max_entries.min(1024)),
            total_bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    pub fn set_limits(&mut self, max_entries: usize, max_bytes: usize) {
        self.max_entries = max_entries.max(1);
        self.max_bytes = max_bytes.max(1);
        self.enforce_limits();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    pub fn push(&mut self, entry: TerminalEntry) {
        self.total_bytes += entry.data.len();
        self.entries.push_back(entry);
        self.enforce_limits();
    }

    fn enforce_limits(&mut self) {
        while self.entries.len() > self.max_entries
            || (self.total_bytes > self.max_bytes && self.entries.len() > 1)
        {
            if let Some(evicted) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.data.len());
            } else {
                break;
            }
        }
    }

    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, TerminalEntry> {
        self.entries.iter()
    }

    #[must_use]
    pub fn to_vec(&self) -> Vec<TerminalEntry> {
        self.entries.iter().cloned().collect()
    }
}

impl<'a> IntoIterator for &'a TerminalEntryRing {
    type IntoIter = std::collections::vec_deque::Iter<'a, TerminalEntry>;
    type Item = &'a TerminalEntry;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::EntryDirection;
    use chrono::Local;

    #[test]
    fn test_byte_ring_enforces_byte_cap() {
        let mut ring = TerminalByteRing::new(10, 100);
        ring.push_slice(b"012345");
        ring.push_slice(b"6789AB");
        assert_eq!(ring.len(), 10);
        assert_eq!(ring.to_vec(), b"23456789AB");

        // Oversized single push keeps only tail max_bytes
        ring.push_slice(b"0123456789XYZ");
        assert_eq!(ring.len(), 10);
        assert_eq!(ring.to_vec(), b"3456789XYZ");
    }

    #[test]
    fn test_byte_ring_enforces_line_cap_cleanly() {
        let mut ring = TerminalByteRing::new(1024, 3);
        ring.push_slice(b"line1\nline2\nline3\nline4\n");
        assert_eq!(ring.newline_count(), 3);
        assert_eq!(ring.to_vec(), b"line2\nline3\nline4\n");

        ring.push_slice(b"line5\n");
        assert_eq!(ring.newline_count(), 3);
        assert_eq!(ring.to_vec(), b"line3\nline4\nline5\n");
    }

    #[test]
    fn test_byte_ring_set_limits_shrinks_existing_data() {
        let mut ring = TerminalByteRing::new(1024, 100);
        ring.push_slice(b"a\nb\nc\nd\ne\n");
        ring.set_limits(1024, 2);
        assert_eq!(ring.newline_count(), 2);
        assert_eq!(ring.to_vec(), b"d\ne\n");
    }

    #[test]
    fn test_entry_ring_enforces_count_and_byte_caps() {
        let mut ring = TerminalEntryRing::new(5, 12);
        for i in 0..4 {
            ring.push(TerminalEntry {
                timestamp: Local::now(),
                data: vec![i; 4],
                direction: EntryDirection::Rx,
                elapsed_since_prev_ms: None,
            });
        }
        // 4 entries * 4 bytes = 16 > 12 bytes, so oldest entry evicted -> 3 entries (12 bytes)
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.total_bytes(), 12);
        assert_eq!(ring.iter().next().unwrap().data, vec![1; 4]);

        // Now push 3 tiny 1-byte entries -> total 6 entries > max_entries 5 -> 5 entries left
        for i in 10..13 {
            ring.push(TerminalEntry {
                timestamp: Local::now(),
                data: vec![i],
                direction: EntryDirection::Rx,
                elapsed_since_prev_ms: None,
            });
        }
        assert_eq!(ring.len(), 5);
        assert!(ring.total_bytes() <= 12);
    }
}
