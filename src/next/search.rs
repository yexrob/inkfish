//! Finds text in a feed a piece at a time, nearest items first.

use std::collections::BTreeMap;
use std::ops::Range;

use super::feed::Source;
use super::text::Text;

/// Text and items looked at before the interface gets its turn again.
const BYTES_PER_STEP: usize = 256 * 1024;
const ITEMS_PER_STEP: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hit {
    pub(super) text: u32,
    pub(super) range: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Toward {
    Start,
    End,
}

pub(super) struct Search {
    pub(super) query: String,
    /// A query without capitals matches either case.
    any_case: bool,
    hits: BTreeMap<i64, Vec<Hit>>,
    total: usize,
    /// Items with these ids have been looked at.
    scanned: Range<i64>,
    /// The feed's revision when they were.
    revision: u64,
    /// The search starts at this item.
    origin: i64,
    current: Option<(i64, usize)>,
    /// Where the next current hit is to come from.
    wanted: Option<Toward>,
    done: bool,
}

/// How a search goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchInfo {
    /// The text searched for.
    pub query: String,
    /// Which match is current, from one.
    pub current: Option<usize>,
    /// How many matches are known.
    pub total: usize,
    /// Whether every item has been looked at.
    pub done: bool,
}

impl Search {
    /// Starts at the item `from`, towards the start of the feed.
    pub(super) fn new(query: String, from: i64, revision: u64) -> Self {
        let any_case = !query.chars().any(char::is_uppercase)
            && query.chars().any(|c| c.to_uppercase().next() != Some(c));
        Self {
            query,
            any_case,
            hits: BTreeMap::new(),
            total: 0,
            scanned: from + 1..from + 1,
            revision,
            origin: from,
            current: None,
            wanted: Some(Toward::Start),
            done: false,
        }
    }

    /// Where a search for a longer or shorter query starts.
    pub(super) fn origin(&self) -> i64 {
        self.current.map_or(self.origin, |(id, _)| id)
    }

    pub(super) fn want(&mut self, toward: Toward) {
        self.wanted = Some(toward);
    }

    pub(super) fn hits(&self, item: i64) -> &[Hit] {
        self.hits.get(&item).map_or(&[], Vec::as_slice)
    }

    pub(super) fn is_current(&self, item: i64, index: usize) -> bool {
        self.current == Some((item, index))
    }

    pub(super) fn info(&self) -> SearchInfo {
        SearchInfo {
            query: self.query.clone(),
            current: self.current.map(|(id, index)| {
                self.hits.range(..id).map(|(_, h)| h.len()).sum::<usize>() + index + 1
            }),
            total: self.total,
            done: self.done,
        }
    }

    /// Looks at more items. Returns the hit that became current; the search
    /// goes on until [`Self::is_done`].
    pub(super) fn step(
        &mut self,
        source: &dyn Source,
        mut texts: impl FnMut(usize) -> Vec<Text>,
    ) -> Option<(i64, Hit)> {
        self.refresh(source, &mut texts);
        let (mut bytes, mut items) = (0, 0);
        while bytes < BYTES_PER_STEP && items < ITEMS_PER_STEP {
            let before = source.position(self.scanned.start).unwrap_or_else(|i| i);
            let after = source.position(self.scanned.end).unwrap_or_else(|i| i);
            let up = before > 0;
            let down = after < source.len();
            let index = match (up, down) {
                (false, false) => break,
                (true, true) if self.wanted == Some(Toward::End) => after,
                (true, _) => before - 1,
                (false, true) => after,
            };
            let id = source.meta(index).id;
            bytes += self.scan(id, &texts(index));
            items += 1;
            self.scanned.start = self.scanned.start.min(id);
            self.scanned.end = self.scanned.end.max(id + 1);
        }
        self.done = source.len() == 0
            || (source.meta(0).id >= self.scanned.start
                && source.meta(source.len() - 1).id < self.scanned.end);
        self.advance()
    }

    pub(super) fn is_done(&self) -> bool {
        self.done && self.wanted.is_none()
    }

    /// Whether the feed changed since the last step.
    pub(super) fn is_behind(&self, source: &dyn Source) -> bool {
        self.revision != source.revision()
    }

    /// Looks again at items that changed after they were looked at.
    fn refresh(&mut self, source: &dyn Source, texts: &mut impl FnMut(usize) -> Vec<Text>) {
        if !self.is_behind(source) {
            return;
        }
        let gone: Vec<i64> = self
            .hits
            .keys()
            .copied()
            .filter(|&id| source.position(id).is_err())
            .collect();
        for id in gone {
            self.scan(id, &[]);
        }
        for index in 0..source.len() {
            let meta = source.meta(index);
            if meta.version > self.revision && self.scanned.contains(&meta.id) {
                self.scan(meta.id, &texts(index));
            }
        }
        self.revision = source.revision();
        if let Some((id, index)) = self.current {
            let count = self.hits(id).len();
            self.current = (count > 0).then(|| (id, index.min(count - 1)));
        }
    }

    fn scan(&mut self, id: i64, texts: &[Text]) -> usize {
        let mut bytes = 0;
        let mut hits = Vec::new();
        for (ordinal, text) in texts.iter().enumerate() {
            bytes += text.content().len();
            hits.extend(self.matches(text.content()).into_iter().map(|range| Hit {
                text: ordinal as u32,
                range,
            }));
        }
        self.total += hits.len();
        let previous = if hits.is_empty() {
            self.hits.remove(&id)
        } else {
            self.hits.insert(id, hits)
        };
        self.total -= previous.map_or(0, |hits| hits.len());
        bytes
    }

    fn matches(&self, content: &str) -> Vec<Range<usize>> {
        let query = self.query.as_str();
        if !self.any_case {
            return content
                .match_indices(query)
                .map(|(start, found)| start..start + found.len())
                .collect();
        }
        let mut found = Vec::new();
        let mut start = 0;
        while start < content.len() {
            match matches_at(&content[start..], query) {
                Some(length) => {
                    found.push(start..start + length);
                    start += length;
                }
                None => {
                    start += 1;
                    while !content.is_char_boundary(start) {
                        start += 1;
                    }
                }
            }
        }
        found
    }

    /// Moves to the wanted hit once it is certain which one that is.
    fn advance(&mut self) -> Option<(i64, Hit)> {
        let toward = self.wanted?;
        let next = match (toward, self.current) {
            (Toward::Start, Some((id, index))) if index > 0 => Some((id, index - 1)),
            (Toward::Start, current) => {
                let before = current.map_or(self.origin + 1, |(id, _)| id);
                let found = self.hits.range(..before).next_back();
                found.map(|(&id, hits)| (id, hits.len() - 1))
            }
            (Toward::End, Some((id, index))) if index + 1 < self.hits(id).len() => {
                Some((id, index + 1))
            }
            (Toward::End, current) => {
                let after = current.map_or(self.origin, |(id, _)| id) + 1;
                self.hits.range(after..).next().map(|(&id, _)| (id, 0))
            }
        };
        // Past the last hit comes the first one, but only a finished search
        // knows which it is.
        let next = next.or_else(|| {
            let wrapped = match toward {
                Toward::Start => self.hits.last_key_value().map(|(&id, h)| (id, h.len() - 1)),
                Toward::End => self.hits.first_key_value().map(|(&id, _)| (id, 0)),
            };
            wrapped.filter(|_| self.done)
        });
        if next.is_some() || self.done {
            self.wanted = None;
        }
        self.current = next.or(self.current);
        next.map(|(id, index)| (id, self.hits(id)[index].clone()))
    }
}

/// The length of the match at the start of `content`. `query` is lower case.
fn matches_at(content: &str, query: &str) -> Option<usize> {
    let mut wanted = query.chars();
    let mut expected = wanted.next();
    for (index, c) in content.char_indices() {
        expected?;
        for lower in c.to_lowercase() {
            if Some(lower) != expected {
                return (expected.is_none()).then_some(index);
            }
            expected = wanted.next();
        }
        if expected.is_none() {
            return Some(index + c.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(query: &str, content: &'a str) -> Vec<&'a str> {
        Search::new(query.into(), 0, 0)
            .matches(content)
            .into_iter()
            .map(|range| &content[range])
            .collect()
    }

    #[test]
    fn lower_case_queries_match_either_case() {
        assert_eq!(
            found("error", "Error: ERROR error"),
            ["Error", "ERROR", "error"]
        );
        assert_eq!(found("Error", "Error: ERROR error"), ["Error"]);
        assert_eq!(found("straße", "Die STRAßE"), ["STRAßE"]);
        assert_eq!(found("错误", "有错误，还是错误"), ["错误", "错误"]);
        assert_eq!(found("aa", "aaaa"), ["aa", "aa"]);
        assert!(found("abc", "ab").is_empty());
    }
}
