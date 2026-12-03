//! Append-only transaction recorder and deterministic replayer.

use crate::{Buffer, Selection, Transaction};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub ts_ms: u64,
    pub label: String,
    pub transaction: Transaction,
    pub selection_after: Option<Selection>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct SessionRecorder {
    records: Vec<SessionRecord>,
}

impl SessionRecorder {
    pub fn new() -> Self {
        Self { records: Vec::new() }
    }

    pub fn records(&self) -> &[SessionRecord] {
        &self.records
    }

    pub fn clear(&mut self) {
        self.records.clear();
    }

    pub fn append(
        &mut self,
        label: impl Into<String>,
        transaction: Transaction,
        selection_after: Option<Selection>,
    ) {
        self.records.push(SessionRecord {
            ts_ms: now_ms(),
            label: label.into(),
            transaction,
            selection_after,
        });
    }

    pub fn to_json(&self) -> anyhow::Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(json: &str) -> anyhow::Result<Self> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn replay_into(&self, buffer: &mut Buffer) -> anyhow::Result<()> {
        for record in &self.records {
            let ok = buffer.apply_transaction(&record.transaction);
            if !ok {
                anyhow::bail!("replay failed at '{}': invalid transaction", record.label);
            }
            if let Some(sel) = &record.selection_after {
                buffer.selection = sel.clone();
            }
        }
        Ok(())
    }

    pub fn replay_into_until(&self, buffer: &mut Buffer, cursor: usize) -> anyhow::Result<()> {
        if self.records.is_empty() {
            return Ok(());
        }
        let end = cursor.min(self.records.len().saturating_sub(1));
        for record in self.records.iter().take(end.saturating_add(1)) {
            let ok = buffer.apply_transaction(&record.transaction);
            if !ok {
                anyhow::bail!("replay failed at '{}': invalid transaction", record.label);
            }
            if let Some(sel) = &record.selection_after {
                buffer.selection = sel.clone();
            }
        }
        Ok(())
    }

    pub fn timeline_percent(&self, cursor: usize) -> usize {
        if self.records.len() <= 1 {
            return 100;
        }
        ((cursor.min(self.records.len() - 1) * 100) / (self.records.len() - 1)).min(100)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_record_and_replay()  -> Result<(), Box<dyn std::error::Error>> {
        let mut source = Buffer::new("hello");
        let mut recorder = SessionRecorder::new();

        let t1 = Transaction::change(&source.doc, std::iter::once((5, 5, Some(" world".to_string()))));
        assert!(source.apply_transaction(&t1));
        recorder.append("append-world", t1, Some(source.selection.clone()));

        let mut replay = Buffer::new("hello");
        recorder.replay_into(&mut replay)?;

        assert_eq!(source.text(), replay.text());
    
        Ok(())}

    #[test]
    fn test_replay_until_cursor()  -> Result<(), Box<dyn std::error::Error>> {
        let mut base = Buffer::new("a");
        let mut recorder = SessionRecorder::new();

        let t1 = Transaction::change(&base.doc, std::iter::once((1, 1, Some("b".to_string()))));
        assert!(base.apply_transaction(&t1));
        recorder.append("append-b", t1, Some(base.selection.clone()));

        let t2 = Transaction::change(&base.doc, std::iter::once((2, 2, Some("c".to_string()))));
        assert!(base.apply_transaction(&t2));
        recorder.append("append-c", t2, Some(base.selection.clone()));

        let mut replay = Buffer::new("a");
        recorder.replay_into_until(&mut replay, 0)?;
        assert_eq!(replay.text(), "ab");
        assert_eq!(recorder.timeline_percent(0), 0);
        assert_eq!(recorder.timeline_percent(1), 100);
    
        Ok(())}

    #[test]
    fn test_timeline_percent_clamps_to_tail()  -> Result<(), Box<dyn std::error::Error>> {
        let mut source = Buffer::new("x");
        let mut recorder = SessionRecorder::new();

        source.insert("y");
        let txn = source
            .history
            .current_transaction()
            .cloned()
            ?;
        recorder.append("insert-y", txn, Some(source.selection.clone()));

        source.insert("z");
        let txn = source
            .history
            .current_transaction()
            .cloned()
            ?;
        recorder.append("insert-z", txn, Some(source.selection.clone()));

        assert_eq!(recorder.timeline_percent(usize::MAX), 100);
        assert_eq!(recorder.timeline_percent(999), 100);
    
        Ok(())}
}
