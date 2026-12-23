//! The bytes of a media file as they arrive. Playback reads anywhere in it.

use std::collections::BTreeMap;

/// Bytes behind the position being read that are kept, for small seeks back.
const KEEP_BEHIND: u64 = 16 << 20;
/// Bytes to have ahead of the position being read before pausing the download.
const AHEAD: u64 = 24 << 20;
/// The same for a file that nobody has played yet.
const AHEAD_BEFORE_PLAYING: u64 = 2 << 20;
/// How far the download can be from what is needed to wait for it.
const NEAR: u64 = 1 << 20;

#[derive(Default)]
pub struct Bytes {
    /// Parts of the file by where they start. They do not overlap or touch.
    parts: BTreeMap<u64, Vec<u8>>,
    /// Where the next bytes that arrive belong.
    arriving_at: u64,
    pub length: Option<u64>,
    /// Whether the server can send any part of the file.
    pub seekable: bool,
    /// Whether the download was paused because there is enough.
    pub paused: bool,
    /// Whether the download reached the end.
    pub complete: bool,
    /// Whether playback was started.
    pub played: bool,
    /// Where the last read ended.
    read_to: u64,
}

impl Bytes {
    pub fn push(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let start = self.arriving_at;
        self.arriving_at += data.len() as u64;
        // Most often this continues a part.
        if let Some((&at, part)) = self.parts.range_mut(..=start).next_back() {
            let end = at + part.len() as u64;
            if end >= start {
                let known = (end - start).min(data.len() as u64) as usize;
                part.extend_from_slice(&data[known..]);
                self.join(at);
                self.trim();
                return;
            }
        }
        self.parts.insert(start, data.to_vec());
        self.join(start);
        self.trim();
    }

    /// Joins the part at `at` with those that it reaches now.
    fn join(&mut self, at: u64) {
        while let Some((&next, _)) = self.parts.range(at + 1..).next() {
            let end = at + self.parts[&at].len() as u64;
            if next > end {
                break;
            }
            let other = self.parts.remove(&next).unwrap_or_default();
            let known = (end - next) as usize;
            if known < other.len() &&
                let Some(part) = self.parts.get_mut(&at)
            {
                part.extend_from_slice(&other[known..]);
            }
        }
    }

    /// Drops what was read long ago. Only when it can be asked for again.
    fn trim(&mut self) {
        if !self.seekable || self.held() < KEEP_BEHIND + AHEAD {
            return;
        }
        let keep = self.read_to.saturating_sub(KEEP_BEHIND);
        let Some((&at, part)) = self.parts.range(..keep).next_back() else {
            return;
        };
        let end = at + part.len() as u64;
        // The start has the index of most files.
        if at == 0 && end > keep {
            let rest = part[keep as usize..].to_vec();
            self.parts.insert(keep, rest);
            let start = (keep as usize).min(1 << 20);
            let mut head = self.parts.remove(&0).unwrap_or_default();
            head.truncate(start);
            head.shrink_to_fit();
            if keep as usize > start {
                self.parts.insert(0, head);
            }
        } else if end > keep {
            let rest = part[(keep - at) as usize..].to_vec();
            self.parts.remove(&at);
            self.parts.insert(keep, rest);
        } else if at != 0 {
            self.parts.remove(&at);
        }
    }

    pub fn held(&self) -> u64 {
        self.parts.values().map(|part| part.len() as u64).sum()
    }

    /// How many bytes there are from `at` on without a gap.
    fn available(&self, at: u64) -> u64 {
        self.parts
            .range(..=at)
            .next_back()
            .map_or(0, |(&start, part)| (start + part.len() as u64).saturating_sub(at))
    }

    /// Copies what is at `at`, if all of it is there. The end of the file cuts
    /// it short.
    pub fn read(&mut self, at: u64, into: &mut [u8]) -> Option<usize> {
        let end = self.length.or(self.complete.then_some(self.arriving_at));
        let wanted = end.map_or(into.len() as u64, |end| {
            end.saturating_sub(at).min(into.len() as u64)
        });
        if wanted == 0 {
            return (end.is_some() || into.is_empty()).then_some(0);
        }
        if self.available(at) < wanted {
            return None;
        }
        let (&start, part) = self.parts.range(..=at).next_back()?;
        let offset = (at - start) as usize;
        into[..wanted as usize].copy_from_slice(&part[offset..offset + wanted as usize]);
        self.read_to = at + wanted;
        Some(wanted as usize)
    }

    /// Where the download has to go on for a read at `at`, if that is not
    /// where it is about to be anyway.
    pub fn missing(&self, at: u64) -> Option<u64> {
        let first_missing = at + self.available(at);
        let arrives_soon = !self.paused &&
            !self.complete &&
            first_missing >= self.arriving_at &&
            first_missing - self.arriving_at <= NEAR;
        (self.seekable && !arrives_soon).then_some(first_missing)
    }

    fn ahead(&self) -> u64 {
        if self.played { AHEAD } else { AHEAD_BEFORE_PLAYING }
    }

    pub fn has_enough(&self) -> bool {
        self.seekable && self.arriving_at.saturating_sub(self.read_to) > self.ahead()
    }

    /// Where to go on with a paused download, when it is time to.
    pub fn resume_at(&self) -> Option<u64> {
        let end = self.read_to + self.available(self.read_to);
        (self.paused && self.seekable && end - self.read_to < self.ahead() / 3 && Some(end) != self.length)
            .then_some(end)
    }

    /// The response ended.
    pub fn finish(&mut self) {
        self.complete = true;
        self.length.get_or_insert(self.arriving_at);
    }

    pub fn arrive_at(&mut self, at: u64) {
        self.arriving_at = at;
        self.paused = false;
        self.complete = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_join_and_overlap() {
        let mut bytes = Bytes { length: Some(10), seekable: true, ..Default::default() };
        bytes.push(&[0, 1, 2]);
        bytes.arrive_at(6);
        bytes.push(&[6, 7]);
        let mut buffer = [0; 4];
        assert_eq!(bytes.read(0, &mut buffer), None);
        assert_eq!(bytes.missing(0), Some(3));
        bytes.arrive_at(2);
        bytes.push(&[2, 3, 4, 5, 6]);
        assert_eq!(bytes.read(2, &mut buffer), Some(4));
        assert_eq!(buffer, [2, 3, 4, 5]);
        assert_eq!(bytes.read(5, &mut buffer), None);
        bytes.arrive_at(8);
        bytes.push(&[8, 9]);
        assert_eq!(bytes.read(8, &mut buffer), Some(2));
        assert_eq!(bytes.read(10, &mut buffer), Some(0));
        assert_eq!(bytes.parts.len(), 1);
    }

    #[test]
    fn long_files_do_not_stay_in_memory() {
        let mut bytes = Bytes { length: Some(200 << 20), seekable: true, ..Default::default() };
        let chunk = vec![7; 1 << 20];
        let mut buffer = vec![0; 1 << 20];
        for i in 0..150u64 {
            bytes.push(&chunk);
            assert_eq!(bytes.read(i << 20, &mut buffer), Some(1 << 20));
        }
        assert!(bytes.held() < KEEP_BEHIND + AHEAD + (2 << 20));
        assert_eq!(bytes.read(0, &mut buffer[..16]), Some(16));
    }
}
