use std::collections::BTreeMap;

use crate::kernel::{AgentEventItem, HistoryMetrics};

/// The original event payload is only needed while projecting a batch. Keep a
/// small fingerprint per event to detect server-side history compaction, even
/// when the replacement batch ends at the same sequence number.
#[derive(Clone, Default)]
pub struct EventIndex {
    fingerprints: Vec<u64>,
    pub head: Option<i64>,
    pub tail: Option<i64>,
    pub high_water: Option<i64>,
    pub turn_start_time: Option<i64>,
    pub last_time: Option<i64>,
    pub turn_end_time: Option<i64>,
    /// Per-turn start/end timestamps used to render historical duration badges.
    pub turn_ranges: BTreeMap<usize, (i64, Option<i64>)>,
    pub(super) has_session_metrics: bool,
}

fn hash_event(event: &AgentEventItem) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    event.hash(&mut h);
    h.finish()
}

impl EventIndex {
    pub fn new(events: &[AgentEventItem]) -> Self {
        let fingerprints = events.iter().map(hash_event).collect();
        let head = events.first().map(|event| event.seq);
        let tail = events.last().map(|event| event.seq);
        let mut index = Self {
            fingerprints,
            head,
            tail,
            high_water: tail,
            ..Default::default()
        };
        for event in events {
            index.note_time(event);
        }
        index
    }

    fn note_turn_range(&mut self, event: &AgentEventItem) {
        let Some(turn) = event
            .data
            .get("turn")
            .and_then(|value| value.as_u64())
            .map(|value| value as usize)
        else {
            return;
        };
        match event.event_type.as_str() {
            "turn/start" | "user/message" => {
                let range = self.turn_ranges.entry(turn).or_insert((event.time, None));
                if range.0 <= 0 {
                    range.0 = event.time;
                }
            }
            "turn/end" => {
                let range = self.turn_ranges.entry(turn).or_insert((0, None));
                range.1 = Some(event.time);
            }
            _ => {}
        }
    }

    fn note_time(&mut self, event: &AgentEventItem) {
        self.note_turn_range(event);
        match event.event_type.as_str() {
            "turn/start" | "user/message" => {
                self.turn_start_time = Some(event.time);
                self.turn_end_time = None;
            }
            "turn/end" => self.turn_end_time = Some(event.time),
            _ => {}
        }
        self.last_time = Some(event.time);
    }

    /// A tail window may start halfway through a long turn. Its first event is
    /// never a substitute for the actual turn boundary.
    pub fn restore_metrics(&mut self, metrics: HistoryMetrics) {
        self.turn_start_time = metrics.turn_start_time;
        self.turn_end_time = metrics.turn_end_time;
        self.has_session_metrics = true;
    }

    /// Return a completed duration for a historical turn when both boundaries are known.
    pub fn turn_duration_ms(&self, turn: usize) -> Option<i64> {
        let (start, end) = self.turn_ranges.get(&turn).copied()?;
        let end = end?;
        (end > start && start > 0).then_some(end - start)
    }

    /// Best known server sequence cursor for incremental `?after_seq=` / SSE `since=` sync.
    pub fn cursor(&self) -> Option<i64> {
        match (self.tail, self.high_water) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn note_high_water(&mut self, high_water: Option<i64>) {
        if let Some(hw) = high_water {
            self.high_water = Some(self.high_water.map_or(hw, |cur| cur.max(hw)));
        }
    }

    /// Incrementally append strictly newer events without re-hashing existing history.
    pub fn extend(&mut self, delta: &[AgentEventItem], high_water: Option<i64>) {
        self.note_high_water(high_water);
        for event in delta {
            self.fingerprints.push(hash_event(event));
            if self.head.is_none() {
                self.head = Some(event.seq);
            }
            self.tail = Some(self.tail.map_or(event.seq, |cur| cur.max(event.seq)));
            self.high_water = Some(self.high_water.map_or(event.seq, |cur| cur.max(event.seq)));
            self.note_time(event);
        }
    }

    /// Prepend strictly older history events (backward pagination) while preserving the
    /// current tail and `high_water` cursor for uninterrupted incremental SSE/polling.
    pub fn prepend(&mut self, older: &[AgentEventItem]) {
        if older.is_empty() {
            return;
        }
        let mut prefix: Vec<u64> = older.iter().map(hash_event).collect();
        prefix.extend_from_slice(&self.fingerprints);
        self.fingerprints = prefix;
        if let Some(first) = older.first() {
            self.head = Some(self.head.map_or(first.seq, |cur| cur.min(first.seq)));
        }
        if self.tail.is_none()
            && let Some(last) = older.last()
        {
            self.tail = Some(last.seq);
            self.last_time = Some(last.time);
        }
        for event in older {
            self.note_turn_range(event);
        }
        if self.turn_start_time.is_none() && !self.has_session_metrics {
            for event in older.iter().rev() {
                match event.event_type.as_str() {
                    "turn/end" => {
                        self.turn_end_time.get_or_insert(event.time);
                    }
                    "turn/start" | "user/message" => {
                        self.turn_start_time = Some(event.time);
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn fingerprint(&self) -> (usize, i64) {
        (self.fingerprints.len(), self.tail.unwrap_or(-1))
    }

    pub(super) fn extends(&self, old: &Self) -> bool {
        self.fingerprints.starts_with(&old.fingerprints)
    }

    /// `None` is an unchanged or stale poll; `Some(0)` means rebuild.
    pub fn changed_from(&self, previous: &Self) -> Option<usize> {
        if self.tail < previous.tail || self.fingerprints == previous.fingerprints {
            return None;
        }
        Some(if self.fingerprints.starts_with(&previous.fingerprints) {
            previous.fingerprints.len()
        } else {
            0
        })
    }
}
