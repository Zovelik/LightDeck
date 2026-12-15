//! The bridge's event stream (`/eventstream/clip/v2`, server-sent events): what
//! changed, at most one batch a second.

use serde::Deserialize;
use serde_json::Value;

/// What happened to the resources of an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Add,
    Update,
    Delete,
    Error,
    #[serde(other)]
    Other,
}

/// One event: resources added, changed (only what changed) or deleted.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Event {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "type")]
    pub kind: EventKind,
    #[serde(default)]
    pub data: Vec<Value>,
}

/// Reads server-sent events from chunks of bytes, as they arrive.
#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    data: String,
}

/// Longest line kept: a bridge's batch is a few kilobytes; anything far larger is not
/// a bridge talking.
const MAX_LINE: usize = 4 * 1024 * 1024;

impl SseParser {
    /// Feeds a chunk; returns the events completed by it. A batch that does not read is
    /// skipped (the next full read of the state repairs what it would have changed).
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<Event> {
        let mut out = Vec::new();
        for &b in chunk {
            if b == b'\n' {
                let line = std::mem::take(&mut self.line);
                let line = String::from_utf8_lossy(&line);
                let line = line.strip_suffix('\r').unwrap_or(&line);
                self.line_done(line, &mut out);
            } else if self.line.len() < MAX_LINE {
                self.line.push(b);
            }
        }
        out
    }

    fn line_done(&mut self, line: &str, out: &mut Vec<Event>) {
        if line.is_empty() {
            let data = std::mem::take(&mut self.data);
            if !data.is_empty()
                && let Ok(batch) = serde_json::from_str::<Vec<Event>>(&data)
            {
                out.extend(batch);
            }
        } else if let Some(rest) = line.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n');
            }
            self.data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        }
        // "id:", "event:", "retry:" and ": comments" are not needed.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_split_across_chunks() {
        let text = ": hi\n\nid: 1:0\ndata: [{\"creationtime\":\"x\",\"id\":\"e1\",\"type\":\"update\",\
                    \"data\":[{\"id\":\"l1\",\"type\":\"light\",\"on\":{\"on\":true}}]}]\n\n\
                    id: 2:0\r\ndata: [{\"id\":\"e2\",\"type\":\"delete\",\"data\":[]},\
                    {\"id\":\"e3\",\"type\":\"future\",\"data\":[]}]\r\n\r\n";
        let mut p = SseParser::default();
        let mut events = Vec::new();
        for chunk in text.as_bytes().chunks(7) {
            events.extend(p.feed(chunk));
        }
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].kind, EventKind::Update);
        assert_eq!(events[0].data[0]["id"], "l1");
        assert_eq!(events[1].kind, EventKind::Delete);
        assert_eq!(events[2].kind, EventKind::Other);
    }

    #[test]
    fn a_broken_batch_is_skipped() {
        let mut p = SseParser::default();
        assert!(p.feed(b"data: [not json\n\n").is_empty());
        let e = p.feed(b"data: [{\"id\":\"e\",\"type\":\"add\",\"data\":[]}]\n\n");
        assert_eq!(e.len(), 1);
    }
}
