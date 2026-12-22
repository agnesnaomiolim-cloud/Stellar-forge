// Copyright 2024 Stellar-K8s Contributors
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Async log parser for Soroban RPC invocation streams.
//!
//! Extracts contract execution metadata from structured log lines using
//! zero-copy string slicing to minimise heap allocations. The parser is
//! designed for high-throughput streams where every allocation matters.
//!
//! # Log format
//!
//! The parser expects JSON-structured log lines produced by Soroban RPC nodes:
//!
//! ```json
//! {"timestamp":"2025-01-15T10:30:00Z","level":"info","msg":"contract_invocation",
//!  "contract_id":"CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC",
//!  "cpu_instructions":142000,"memory_bytes":524288,
//!  "wasm_execution_duration_us":1500,"storage_fee_stroops":100,
//!  "host_function":"invoke","success":true}
//! ```

use thiserror::Error;
use tokio::io::AsyncBufReadExt;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Errors that can occur during log line parsing.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    /// A required JSON field is missing.
    #[error("missing field: {0}")]
    MissingField(&'static str),
    /// A numeric field could not be parsed.
    #[error("invalid number for field {field}: {raw}")]
    InvalidNumber { field: &'static str, raw: String },
    /// The JSON structure is malformed.
    #[error("malformed JSON: {0}")]
    MalformedJson(&'static str),
}

// ---------------------------------------------------------------------------
// Parsed record
// ---------------------------------------------------------------------------

/// A single parsed contract invocation record.
///
/// All string fields borrow directly from the source log line where possible,
/// keeping allocations to a minimum.
#[derive(Debug, Clone, PartialEq)]
pub struct InvocationRecord<'a> {
    /// ISO-8601 timestamp from the log entry.
    pub timestamp: &'a str,
    /// Soroban contract identifier (hex-encoded StrKey).
    pub contract_id: &'a str,
    /// CPU instructions consumed by this invocation.
    pub cpu_instructions: u64,
    /// Peak memory usage in bytes.
    pub memory_bytes: u64,
    /// Wasm execution duration in microseconds.
    pub wasm_execution_duration_us: u64,
    /// Contract storage fee in stroops.
    pub storage_fee_stroops: u64,
    /// Host function name (e.g. "invoke", "upload_wasm").
    pub host_function: &'a str,
    /// Whether the invocation succeeded.
    pub success: bool,
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

/// A numeric field may be encoded as a JSON integer or decimal string.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Number<'a> {
    Integer(u64),
    Text(&'a str),
}

impl Number<'_> {
    fn value(self, field: &'static str) -> Result<u64, ParseError> {
        match self {
            Self::Integer(value) => Ok(value),
            Self::Text(raw) => raw.parse().map_err(|_| ParseError::InvalidNumber {
                field,
                raw: raw.to_owned(),
            }),
        }
    }
}

#[derive(serde::Deserialize)]
struct Fields<'a> {
    #[serde(borrow, default)]
    timestamp: &'a str,
    #[serde(borrow, default)]
    contract_id: &'a str,
    #[serde(borrow)]
    cpu_instructions: Option<Number<'a>>,
    #[serde(borrow)]
    memory_bytes: Option<Number<'a>>,
    #[serde(borrow)]
    wasm_execution_duration_us: Option<Number<'a>>,
    #[serde(borrow)]
    storage_fee_stroops: Option<Number<'a>>,
    #[serde(borrow, default = "unknown_host")]
    host_function: &'a str,
    #[serde(default = "default_success")]
    success: bool,
}

fn unknown_host() -> &'static str {
    "unknown"
}

fn default_success() -> bool {
    true
}

/// Parse a single Soroban RPC JSON log line into a borrowed record.
///
/// JSON validation prevents key-like text inside other fields from being
/// mistaken for telemetry. Malformed or invalid records return an error.
pub fn parse_invocation_line(line: &str) -> Result<InvocationRecord<'_>, ParseError> {
    let fields: Fields<'_> =
        serde_json::from_str(line).map_err(|_| ParseError::MalformedJson("invalid invocation"))?;
    let required = |number: Option<Number<'_>>, field| {
        number.ok_or(ParseError::MissingField(field))?.value(field)
    };
    let optional = |number: Option<Number<'_>>, field| {
        number
            .map(|n| n.value(field))
            .transpose()
            .map(|n| n.unwrap_or(0))
    };

    Ok(InvocationRecord {
        timestamp: fields.timestamp,
        contract_id: fields.contract_id,
        cpu_instructions: required(fields.cpu_instructions, "cpu_instructions")?,
        memory_bytes: required(fields.memory_bytes, "memory_bytes")?,
        wasm_execution_duration_us: optional(
            fields.wasm_execution_duration_us,
            "wasm_execution_duration_us",
        )?,
        storage_fee_stroops: optional(fields.storage_fee_stroops, "storage_fee_stroops")?,
        host_function: fields.host_function,
        success: fields.success,
    })
}

// ---------------------------------------------------------------------------
// Async streaming parser
// ---------------------------------------------------------------------------

/// Asynchronously process log lines from an [`AsyncBufRead`] source and
/// invoke `callback` for each successfully parsed [`InvocationRecord`].
///
/// Malformed lines are counted but otherwise skipped, ensuring the stream
/// processing is never blocked by bad input.
pub async fn parse_log_stream<R, F>(
    mut reader: R,
    mut callback: F,
) -> Result<StreamStats, std::io::Error>
where
    R: tokio::io::AsyncBufRead + Unpin,
    F: FnMut(InvocationRecord<'_>),
{
    let mut stats = StreamStats::default();
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }

        stats.lines_total += 1;

        let trimmed = line.trim();
        if trimmed.is_empty() {
            stats.lines_skipped += 1;
            continue;
        }

        match parse_invocation_line(trimmed) {
            Ok(record) => {
                stats.lines_parsed += 1;
                callback(record);
            }
            Err(_) => {
                stats.lines_skipped += 1;
            }
        }
    }

    Ok(stats)
}

// ---------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------

/// Aggregate statistics from a parsed log stream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Total lines read (including blank lines).
    pub lines_total: u64,
    /// Lines successfully parsed into [`InvocationRecord`].
    pub lines_parsed: u64,
    /// Lines skipped due to parse errors or blank content.
    pub lines_skipped: u64,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_LOG: &str = r#"{"timestamp":"2025-01-15T10:30:00Z","level":"info","msg":"contract_invocation","contract_id":"CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC","cpu_instructions":142000,"memory_bytes":524288,"wasm_execution_duration_us":1500,"storage_fee_stroops":100,"host_function":"invoke","success":true}"#;

    #[test]
    fn test_parse_valid_line() {
        let record = parse_invocation_line(SAMPLE_LOG).unwrap();
        assert_eq!(record.timestamp, "2025-01-15T10:30:00Z");
        assert_eq!(
            record.contract_id,
            "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC"
        );
        assert_eq!(record.cpu_instructions, 142000);
        assert_eq!(record.memory_bytes, 524288);
        assert_eq!(record.wasm_execution_duration_us, 1500);
        assert_eq!(record.storage_fee_stroops, 100);
        assert_eq!(record.host_function, "invoke");
        assert!(record.success);
    }

    #[test]
    fn test_parse_minimal_line() {
        let line = r#"{"contract_id":"CAAA","cpu_instructions":100,"memory_bytes":256}"#;
        let record = parse_invocation_line(line).unwrap();
        assert_eq!(record.contract_id, "CAAA");
        assert_eq!(record.cpu_instructions, 100);
        assert_eq!(record.memory_bytes, 256);
        assert_eq!(record.timestamp, "");
        assert_eq!(record.host_function, "unknown");
    }

    #[test]
    fn test_parse_missing_required_field() {
        let line = r#"{"timestamp":"2025-01-15T10:30:00Z","contract_id":"C123"}"#;
        let err = parse_invocation_line(line).unwrap_err();
        assert!(matches!(err, ParseError::MissingField("cpu_instructions")));
    }

    #[test]
    fn test_parse_invalid_number() {
        let line = r#"{"contract_id":"C123","cpu_instructions":"not_a_number","memory_bytes":100}"#;
        let err = parse_invocation_line(line).unwrap_err();
        assert!(matches!(
            err,
            ParseError::InvalidNumber {
                field: "cpu_instructions",
                ..
            }
        ));
    }

    #[test]
    fn test_parse_failed_invocation() {
        let line = r#"{"timestamp":"2025-01-15T10:30:00Z","contract_id":"C123","cpu_instructions":0,"memory_bytes":0,"success":false}"#;
        let record = parse_invocation_line(line).unwrap();
        assert!(!record.success);
    }

    #[test]
    fn test_malformed_and_nested_fields_rejected() {
        assert!(parse_invocation_line(r#"{"cpu_instructions":1,"memory_bytes":2"#).is_err());
        assert!(
            parse_invocation_line(r#"{"nested":{"cpu_instructions":1},"memory_bytes":2}"#).is_err()
        );
        assert!(parse_invocation_line(
            r#"{"cpu_instructions":1,"memory_bytes":2,"success":"invalid"}"#
        )
        .is_err());
    }

    #[test]
    fn test_zero_copy_borrowing() {
        let line = SAMPLE_LOG.to_string();
        let record = parse_invocation_line(&line).unwrap();
        let record_start = record.contract_id.as_ptr() as usize;
        let line_start = line.as_ptr() as usize;
        let line_end = line_start + line.len();
        assert!(
            record_start >= line_start && record_start < line_end,
            "contract_id should borrow from source line"
        );
    }

    #[tokio::test]
    async fn test_parse_log_stream() {
        let input = format!("{SAMPLE_LOG}\n{}\n", SAMPLE_LOG);
        let reader = tokio::io::BufReader::new(input.as_bytes());
        let mut records = Vec::new();
        let stats = parse_log_stream(reader, |r| records.push(r.cpu_instructions))
            .await
            .unwrap();
        assert_eq!(stats.lines_parsed, 2);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0], 142000);
    }

    #[tokio::test]
    async fn test_parse_log_stream_skips_bad_lines() {
        let input = format!("{SAMPLE_LOG}\nnot json at all\n{SAMPLE_LOG}\n");
        let reader = tokio::io::BufReader::new(input.as_bytes());
        let stats = parse_log_stream(reader, |_| {}).await.unwrap();
        assert_eq!(stats.lines_total, 3);
        assert_eq!(stats.lines_parsed, 2);
        assert_eq!(stats.lines_skipped, 1);
    }

    #[test]
    fn test_stream_stats_default() {
        let stats = StreamStats::default();
        assert_eq!(stats.lines_total, 0);
        assert_eq!(stats.lines_parsed, 0);
        assert_eq!(stats.lines_skipped, 0);
    }

    #[test]
    fn test_parse_field_ordering_independent() {
        let line = r#"{"memory_bytes":1024,"contract_id":"CX","cpu_instructions":500}"#;
        let record = parse_invocation_line(line).unwrap();
        assert_eq!(record.contract_id, "CX");
        assert_eq!(record.cpu_instructions, 500);
        assert_eq!(record.memory_bytes, 1024);
    }

    #[test]
    fn test_parse_large_numbers() {
        let line = r#"{"contract_id":"C1","cpu_instructions":18446744073709551615,"memory_bytes":4294967295}"#;
        let record = parse_invocation_line(line).unwrap();
        assert_eq!(record.cpu_instructions, u64::MAX);
        assert_eq!(record.memory_bytes, u32::MAX as u64);
    }

    #[test]
    fn test_parse_quoted_numbers() {
        let line = r#"{"contract_id":"C1","cpu_instructions":"200","memory_bytes":"300"}"#;
        let record = parse_invocation_line(line).unwrap();
        assert_eq!(record.cpu_instructions, 200);
        assert_eq!(record.memory_bytes, 300);
    }
}
