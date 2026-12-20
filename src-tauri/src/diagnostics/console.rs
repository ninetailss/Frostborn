use std::collections::VecDeque;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::core::time::now_rfc3339;

pub const CONSOLE_BUFFER_CAPACITY: usize = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub seq: u64,
    pub stream: String,
    pub level: String,
    pub line: String,
    pub timestamp: String,
}

pub struct ConsoleBuffer {
    lines: VecDeque<LogLine>,
    next_seq: u64,
    capacity: usize,
}

impl ConsoleBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            lines: VecDeque::with_capacity(capacity.min(1024)),
            next_seq: 1,
            capacity: capacity.max(1),
        }
    }

    pub fn push(&mut self, stream: &str, raw_line: &str) -> LogLine {
        let seq = self.next_seq;
        self.next_seq += 1;
        let item = LogLine {
            seq,
            stream: stream.to_string(),
            level: classify_level(raw_line, stream).to_string(),
            line: raw_line.to_string(),
            timestamp: now_rfc3339(),
        };
        if self.lines.len() >= self.capacity {
            self.lines.pop_front();
        }
        self.lines.push_back(item.clone());
        item
    }

    pub fn lines(&self) -> Vec<LogLine> {
        self.lines.iter().cloned().collect()
    }
}

/// Определяет уровень строки лога: INFO / WARN / ERROR / OTHER (FATAL → ERROR).
pub fn classify_level(raw: &str, stream: &str) -> &'static str {
    if let Ok(regex) = Regex::new(r"(?i)\[[^\]]*/(FATAL|ERROR|WARN|INFO)\]") {
        if let Some(captures) = regex.captures(raw) {
            return match captures[1].to_ascii_uppercase().as_str() {
                "INFO" => "INFO",
                "WARN" => "WARN",
                _ => "ERROR",
            };
        }
    }
    let upper = raw.to_ascii_uppercase();
    let trimmed = upper.trim_start();
    for level in ["WARN", "ERROR", "FATAL", "INFO"] {
        if trimmed.starts_with(&format!("[{level}]"))
            || trimmed.starts_with(&format!("{level}:"))
            || trimmed.starts_with(&format!("{level} "))
        {
            return if level == "INFO" {
                "INFO"
            } else if level == "WARN" {
                "WARN"
            } else {
                "ERROR"
            };
        }
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("exception") || lower.contains("error") || lower.contains("fatal") {
        return "ERROR";
    }
    if lower.contains("warn") {
        return "WARN";
    }
    if stream == "stderr" {
        return "OTHER";
    }
    "OTHER"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_log_levels() {
        assert_eq!(
            classify_level("[12:00:00] [main/INFO]: Loading Minecraft", "stdout"),
            "INFO"
        );
        assert_eq!(
            classify_level("[12:00:00] [Render thread/WARN]: Slow render", "stdout"),
            "WARN"
        );
        assert_eq!(
            classify_level("[12:00:00] [main/ERROR]: Crash", "stdout"),
            "ERROR"
        );
        assert_eq!(
            classify_level("[12:00:00] [main/FATAL]: Fatal issue", "stdout"),
            "ERROR"
        );
        assert_eq!(classify_level("java.lang.RuntimeException: boom", "stderr"), "ERROR");
        assert_eq!(classify_level("plain line", "stdout"), "OTHER");
    }

    #[test]
    fn buffer_keeps_sequence_and_trims_to_capacity() {
        let mut buffer = ConsoleBuffer::new(3);
        for index in 0..5 {
            let line = buffer.push("stdout", &format!("[12:00:00] [main/INFO]: line {index}"));
            assert_eq!(line.seq, index as u64 + 1);
            assert_eq!(line.level, "INFO");
        }
        let lines = buffer.lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines.first().map(|l| l.seq), Some(3));
        assert_eq!(lines.last().map(|l| l.seq), Some(5));
        assert!(lines.last().map(|l| l.line.contains("line 4")).unwrap_or(false));
    }
}
