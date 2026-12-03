use std::path::PathBuf;

use mc_workbench::safe_io::{read_text_bounded, write_text_atomic_bounded, MAX_SESSION_BYTES};

use mc_editor::{Buffer, SessionRecorder};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let input = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("usage: mc-replay <session.json> [--out <file> | --print | --timeline | --stats | --cursor <n>]"))?;

    let mut out_path: Option<PathBuf> = None;
    let mut print = false;
    let mut show_timeline = false;
    let mut show_stats = false;
    let mut cursor: Option<usize> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                let p = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--out requires a path"))?;
                out_path = Some(PathBuf::from(p));
            }
            "--print" => {
                print = true;
            }
            "--timeline" => {
                show_timeline = true;
            }
            "--stats" => {
                show_stats = true;
            }
            "--cursor" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--cursor requires an integer index"))?;
                cursor = value.parse::<usize>().ok().map(|n| n.saturating_sub(1));
            }
            _ => {}
        }
    }

    let raw = read_text_bounded(&input, MAX_SESSION_BYTES)?;
    let recorder = SessionRecorder::from_json(&raw)?;

    if show_stats {
        let count = recorder.records().len();
        let first = recorder.records().first().map(|r| r.ts_ms).unwrap_or(0);
        let last = recorder.records().last().map(|r| r.ts_ms).unwrap_or(0);
        println!("records: {}", count);
        if first > 0 && last >= first {
            println!("duration_ms: {}", last - first);
        }
    }

    if show_timeline {
        let records = recorder.records();
        let total = records.len().max(1);
        let cursor_idx = cursor.unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1));
        for (idx, record) in records.iter().enumerate() {
            let marker = if idx == cursor_idx { ">" } else { " " };
            println!("{} {:04} {} @{}", marker, idx + 1, record.label, record.ts_ms);
        }
        let pct = recorder.timeline_percent(cursor_idx);
        let width = 32usize;
        let fill = (pct * width) / 100;
        let mut bar = String::new();
        bar.push('[');
        for i in 0..width {
            bar.push(if i < fill { '=' } else { '-' });
        }
        bar.push(']');
        println!("timeline {} {}%", bar, pct);
        if let Some(rec) = records.get(cursor_idx) {
            println!(
                "current: #{} '{}' ts={} ops={}",
                cursor_idx + 1,
                rec.label,
                rec.ts_ms,
                rec.transaction.changes().changes().len()
            );
        }
    }

    let mut buffer = Buffer::new("");
    if let Some(max_idx) = cursor {
        recorder.replay_into_until(&mut buffer, max_idx)?;
    } else {
        recorder.replay_into(&mut buffer)?;
    }
    let content = buffer.text();

    if print || out_path.is_none() {
        println!("{}", content);
    }
    if let Some(out) = out_path {
        write_text_atomic_bounded(&out, &content, MAX_SESSION_BYTES)?;
    }

    Ok(())
}
