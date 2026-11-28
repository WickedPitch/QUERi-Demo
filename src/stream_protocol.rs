//! Bounded Server-Sent Events framing for remote generation.
//!
//! This module decodes transport frames only. It does not interpret
//! model output, authorize execution, or publish partial completions.

use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub enum StreamFrame {
    Data(Vec<u8>),
    Done,
}

// Never print model-generated content through Debug.
impl fmt::Debug for StreamFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Data(bytes) => f.debug_struct("Data").field("bytes", &bytes.len()).finish(),
            Self::Done => f.write_str("Done"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamError {
    InvalidLimits,
    SizeLimit,
    InvalidUtf8,
    MalformedFrame,
    EmptyBody,
    UnterminatedLine,
    UnterminatedEvent,
    /// EOF on an event boundary without a dispatched `[DONE]` event.
    IncompleteStream,
    DataAfterDone,
    DecoderFailed,
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidLimits => "invalid streaming limits",
            Self::SizeLimit => "streaming byte limit exceeded",
            Self::InvalidUtf8 => "invalid streaming text encoding",
            Self::MalformedFrame => "malformed streaming frame",
            Self::EmptyBody => "stream body was empty",
            Self::UnterminatedLine => "stream ended within a line",
            Self::UnterminatedEvent => "stream ended before an event delimiter",
            Self::IncompleteStream => "stream ended without a done event",
            Self::DataAfterDone => "data received after stream completion",
            Self::DecoderFailed => "stream decoder is permanently invalid",
        };

        f.write_str(message)
    }
}

impl std::error::Error for StreamError {}

/// Incremental, bounded SSE frame decoder.
///
/// Accepts arbitrary network boundaries and all standard SSE
/// line endings: LF, CRLF, and CR.
///
/// The total stream and individual encoded events are bounded.
///
/// Completion requires an explicit `[DONE]` event.
///
/// After any error, the decoder permanently rejects further input
/// and cannot report successful completion.
pub struct SseDecoder {
    max_stream_bytes: usize,
    max_event_bytes: usize,
    total_bytes: usize,
    event_bytes: usize,
    pending: Vec<u8>,
    event_data: Vec<u8>,
    has_data: bool,
    skip_next_lf: bool,
    done: bool,
    failed: bool,
}

impl SseDecoder {
    pub fn new(max_stream_bytes: usize, max_event_bytes: usize) -> Result<Self, StreamError> {
        if max_stream_bytes == 0 || max_event_bytes == 0 || max_event_bytes > max_stream_bytes {
            return Err(StreamError::InvalidLimits);
        }

        Ok(Self {
            max_stream_bytes,
            max_event_bytes,
            total_bytes: 0,
            event_bytes: 0,
            pending: Vec::new(),
            event_data: Vec::new(),
            has_data: false,
            skip_next_lf: false,
            done: false,
            failed: false,
        })
    }

    #[cfg(test)]
    pub fn is_done(&self) -> bool {
        self.done && !self.failed
    }

    #[cfg(test)]
    pub fn received_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Ingest an arbitrary portion of the HTTP response body.
    ///
    /// Returns only fully delimited SSE events.
    ///
    /// Any error permanently invalidates this decoder.
    pub fn push(&mut self, input: &[u8]) -> Result<Vec<StreamFrame>, StreamError> {
        if self.failed {
            return Err(StreamError::DecoderFailed);
        }

        match self.push_inner(input) {
            Ok(frames) => Ok(frames),
            Err(error) => {
                self.failed = true;
                self.done = false;
                self.has_data = false;
                self.pending.clear();
                self.event_data.clear();
                Err(error)
            }
        }
    }

    fn push_inner(&mut self, input: &[u8]) -> Result<Vec<StreamFrame>, StreamError> {
        if self.done && !input.iter().all(u8::is_ascii_whitespace) {
            return Err(StreamError::DataAfterDone);
        }

        self.total_bytes = self
            .total_bytes
            .checked_add(input.len())
            .ok_or(StreamError::SizeLimit)?;

        if self.total_bytes > self.max_stream_bytes {
            return Err(StreamError::SizeLimit);
        }

        let mut frames = Vec::new();
        // Visit each new byte once. `pending` holds only the incomplete line;
        // completed lines never drain/shift an unread suffix or get rescanned.
        for &byte in input {
            if self.skip_next_lf {
                self.skip_next_lf = false;
                if byte == b'\n' {
                    if self.event_bytes > 0 {
                        self.event_bytes = self
                            .event_bytes
                            .checked_add(1)
                            .ok_or(StreamError::SizeLimit)?;
                        if self.event_bytes > self.max_event_bytes {
                            return Err(StreamError::SizeLimit);
                        }
                    }
                    continue;
                }
            }
            if matches!(byte, b'\n' | b'\r') {
                self.skip_next_lf = byte == b'\r';
                if self.pending.is_empty() {
                    self.event_bytes = 0;
                } else {
                    self.event_bytes = self
                        .event_bytes
                        .checked_add(self.pending.len())
                        .and_then(|n| n.checked_add(1))
                        .ok_or(StreamError::SizeLimit)?;
                    if self.event_bytes > self.max_event_bytes {
                        return Err(StreamError::SizeLimit);
                    }
                }
                let mut line = std::mem::take(&mut self.pending);
                let frame = if self.done {
                    if !line.iter().all(u8::is_ascii_whitespace) {
                        return Err(StreamError::DataAfterDone);
                    }
                    None
                } else {
                    self.process_line(&line)?
                };
                line.clear();
                self.pending = line; // reuse capacity, no per-heartbeat allocation
                if let Some(frame) = frame {
                    frames.push(frame);
                }
            } else {
                if self.done && !byte.is_ascii_whitespace() {
                    return Err(StreamError::DataAfterDone);
                }
                self.pending.push(byte);
                if !self.done
                    && self
                        .event_bytes
                        .checked_add(self.pending.len())
                        .is_none_or(|n| n > self.max_event_bytes)
                {
                    return Err(StreamError::SizeLimit);
                }
            }
        }
        if self.done {
            self.pending.clear();
        }

        Ok(frames)
    }

    fn process_line(&mut self, line: &[u8]) -> Result<Option<StreamFrame>, StreamError> {
        std::str::from_utf8(line).map_err(|_| StreamError::InvalidUtf8)?;

        if line.is_empty() {
            if !self.has_data {
                return Ok(None);
            }

            self.has_data = false;

            let data = std::mem::take(&mut self.event_data);

            if data == b"[DONE]" {
                self.done = true;
                return Ok(Some(StreamFrame::Done));
            }

            return Ok(Some(StreamFrame::Data(data)));
        }

        // SSE comments and heartbeat lines.
        if line.starts_with(b":") {
            return Ok(None);
        }

        // Only ordinary message events are supported by this
        // chat-completions transport. Reject named error events
        // rather than silently treating them as normal content.
        if let Some(value) = line.strip_prefix(b"event:") {
            let value = value.strip_prefix(b" ").unwrap_or(value);

            return if value == b"message" {
                Ok(None)
            } else {
                Err(StreamError::MalformedFrame)
            };
        }

        // Metadata does not contribute to model-generated content.
        if line.starts_with(b"id:") || line.starts_with(b"retry:") {
            return Ok(None);
        }

        let data = if line == b"data" {
            &b""[..]
        } else if let Some(data) = line.strip_prefix(b"data:") {
            data.strip_prefix(b" ").unwrap_or(data)
        } else {
            return Err(StreamError::MalformedFrame);
        };

        let separator_bytes = usize::from(self.has_data);

        let additional = data
            .len()
            .checked_add(separator_bytes)
            .ok_or(StreamError::SizeLimit)?;

        let next_size = self
            .event_data
            .len()
            .checked_add(additional)
            .ok_or(StreamError::SizeLimit)?;

        if next_size > self.max_event_bytes {
            return Err(StreamError::SizeLimit);
        }

        if self.has_data {
            self.event_data.push(b'\n');
        }

        self.event_data.extend_from_slice(data);
        self.has_data = true;

        Ok(None)
    }

    /// Finalize after the HTTP response body reaches EOF.
    ///
    /// EOF alone does not establish successful completion.
    ///
    /// An incomplete finalization permanently invalidates the decoder.
    pub fn finish(&mut self) -> Result<(), StreamError> {
        self.finish_inner(true)
    }

    /// Framing-only EOF finalization for an explicitly configured backend.
    /// Does not infer DONE or validate completion semantics. The caller must
    /// independently validate stop, role, content and terminal token usage.
    #[cfg(test)]
    pub(crate) fn finish_at_event_boundary(&mut self) -> Result<(), StreamError> {
        self.finish_inner(false)
    }

    fn finish_inner(&mut self, require_done: bool) -> Result<(), StreamError> {
        if self.failed {
            return Err(StreamError::DecoderFailed);
        }

        if (require_done && !self.done)
            || self.has_data
            || !self.pending.is_empty()
            || (!self.done && (self.total_bytes == 0 || self.event_bytes > 0))
        {
            // Classify only framing state, never inspect or expose payload text.
            // Do not flush an unfinished line/event or infer DONE at EOF.
            let error = if self.total_bytes == 0 {
                StreamError::EmptyBody
            } else if !self.pending.is_empty() {
                StreamError::UnterminatedLine
            } else if self.has_data || self.event_bytes > 0 {
                StreamError::UnterminatedEvent
            } else {
                StreamError::IncompleteStream
            };
            self.failed = true;
            self.done = false;
            return Err(error);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoder() -> SseDecoder {
        SseDecoder::new(1024, 512).unwrap()
    }

    #[test]
    fn fragmented_network_reads_reassemble_events() {
        let mut stream = decoder();

        assert!(stream.push(b"data: {\"text\":").unwrap().is_empty());

        let frames = stream.push(b"\"hello\"}\r\n\r\n").unwrap();

        assert_eq!(
            frames,
            vec![StreamFrame::Data(br#"{"text":"hello"}"#.to_vec())]
        );

        assert_eq!(
            stream.push(b"data: [DONE]\n\n").unwrap(),
            vec![StreamFrame::Done]
        );

        assert!(stream.is_done());
        assert!(stream.finish().is_ok());
    }

    #[test]
    fn multiline_data_preserves_order() {
        let mut stream = decoder();

        let frames = stream.push(b"data: first\ndata: second\n\n").unwrap();

        assert_eq!(frames, vec![StreamFrame::Data(b"first\nsecond".to_vec())]);
    }

    #[test]
    fn comments_and_metadata_are_not_content() {
        let mut stream = decoder();

        let frames = stream
            .push(
                b": heartbeat\n\
                  event: message\n\
                  id: 7\n\
                  data: hello\n\n",
            )
            .unwrap();

        assert_eq!(frames, vec![StreamFrame::Data(b"hello".to_vec())]);
    }

    #[test]
    fn incomplete_stream_is_rejected() {
        let mut stream = decoder();

        stream.push(b"data: partial\n\n").unwrap();

        assert_eq!(stream.finish(), Err(StreamError::IncompleteStream));
    }

    #[test]
    fn boundary_finalization_is_not_done_and_cannot_recover_failed_decoders() {
        for ending in ["\n", "\r", "\r\n"] {
            let mut stream = decoder();
            for byte in format!("data: provisional{ending}{ending}").bytes() {
                stream.push(&[byte]).unwrap();
            }
            stream.finish_at_event_boundary().unwrap();
            assert!(!stream.is_done()); // no fabricated DONE
            assert_eq!(stream.finish(), Err(StreamError::IncompleteStream));
            assert_eq!(
                stream.finish_at_event_boundary(),
                Err(StreamError::DecoderFailed)
            );
        }
        for (body, error) in [
            ("", StreamError::EmptyBody),
            ("data: [DONE]", StreamError::UnterminatedLine),
            ("data: [DONE]\n", StreamError::UnterminatedEvent),
            ("id: metadata\n", StreamError::UnterminatedEvent),
        ] {
            let mut stream = decoder();
            stream.push(body.as_bytes()).unwrap();
            assert_eq!(stream.finish_at_event_boundary(), Err(error));
            assert_eq!(
                stream.finish_at_event_boundary(),
                Err(StreamError::DecoderFailed)
            );
        }
    }

    #[test]
    fn eof_diagnostics_describe_framing_without_flushing_partial_data() {
        for ending in ["\n", "\r", "\r\n"] {
            for (body, expected) in [
                (String::new(), StreamError::EmptyBody),
                (
                    "data: PRIVATE-PARTIAL".into(),
                    StreamError::UnterminatedLine,
                ),
                ("data: [DONE]".into(), StreamError::UnterminatedLine),
                (
                    format!("data: [DONE]{ending}"),
                    StreamError::UnterminatedEvent,
                ),
                (
                    format!("data: PRIVATE-PARTIAL{ending}"),
                    StreamError::UnterminatedEvent,
                ),
                (
                    format!("id: PRIVATE-METADATA{ending}"),
                    StreamError::UnterminatedEvent,
                ),
                (
                    format!(": heartbeat{ending}{ending}"),
                    StreamError::IncompleteStream,
                ),
                (
                    format!("data: PRIVATE-PARTIAL{ending}{ending}"),
                    StreamError::IncompleteStream,
                ),
                (
                    format!("data: PRIVATE-PARTIAL{ending}data: unfinished"),
                    StreamError::UnterminatedLine,
                ),
            ] {
                for chunk_size in [1, 2, 8192] {
                    let mut stream = decoder();
                    for bytes in body.as_bytes().chunks(chunk_size) {
                        stream.push(bytes).unwrap();
                    }
                    assert_eq!(stream.received_bytes(), body.len());
                    assert_eq!(stream.finish(), Err(expected));
                    assert!(!stream.is_done());
                    assert_eq!(stream.finish(), Err(StreamError::DecoderFailed));
                    assert_eq!(
                        stream.push(b"\n\ndata: [DONE]\n\n"),
                        Err(StreamError::DecoderFailed)
                    );
                    assert!(!format!("{expected} {expected:?}").contains("PRIVATE"));
                }
            }
            let mut stream = decoder();
            for byte in format!("data: [DONE]{ending}{ending}").bytes() {
                stream.push(&[byte]).unwrap();
            }
            stream.finish().unwrap();
        }
        // Do not repair or disclose an incomplete UTF-8 sequence at EOF.
        let mut stream = decoder();
        stream.push(b"data: \xf0\x9f").unwrap();
        assert_eq!(stream.finish(), Err(StreamError::UnterminatedLine));
    }

    #[test]
    fn event_size_limit_is_enforced() {
        let mut stream = SseDecoder::new(100, 4).unwrap();

        assert_eq!(
            stream.push(b"data: oversized\n\n"),
            Err(StreamError::SizeLimit)
        );
    }

    #[test]
    fn total_stream_limit_is_enforced() {
        let mut stream = SseDecoder::new(8, 4).unwrap();

        assert_eq!(stream.push(b"data: 12345\n\n"), Err(StreamError::SizeLimit));
    }

    #[test]
    fn malformed_fields_are_rejected() {
        let mut stream = decoder();

        assert_eq!(
            stream.push(b"unknown: value\n\n"),
            Err(StreamError::MalformedFrame)
        );
    }

    #[test]
    fn data_after_done_is_rejected() {
        let mut stream = decoder();

        assert_eq!(
            stream.push(b"data: [DONE]\n\n").unwrap(),
            vec![StreamFrame::Done]
        );

        assert_eq!(
            stream.push(b"data: extra\n\n"),
            Err(StreamError::DataAfterDone)
        );
    }

    #[test]
    fn utf8_can_span_network_reads() {
        let mut stream = decoder();
        let message = "data: café\n\n";

        let bytes = message.as_bytes();
        let split = 10;

        assert!(stream.push(&bytes[..split]).unwrap().is_empty());

        let frames = stream.push(&bytes[split..]).unwrap();

        assert_eq!(frames, vec![StreamFrame::Data("café".as_bytes().to_vec())]);
    }

    #[test]
    fn invalid_utf8_is_rejected() {
        let mut stream = decoder();

        assert_eq!(
            stream.push(b"data: \xff\n\n"),
            Err(StreamError::InvalidUtf8)
        );
    }

    #[test]
    fn debug_does_not_expose_generated_content() {
        let frame = StreamFrame::Data(b"private text".to_vec());

        let debug = format!("{frame:?}");

        assert!(!debug.contains("private text"));
        assert!(debug.contains("12"));
    }

    #[test]
    fn failed_push_permanently_invalidates_decoder() {
        let mut stream = decoder();

        assert_eq!(
            stream.push(b"unknown: value\n"),
            Err(StreamError::MalformedFrame)
        );

        assert_eq!(
            stream.push(b"data: [DONE]\n\n"),
            Err(StreamError::DecoderFailed)
        );

        assert_eq!(stream.finish(), Err(StreamError::DecoderFailed));
        assert!(!stream.is_done());
    }

    #[test]
    fn failure_after_done_cannot_be_reported_as_success() {
        let mut stream = decoder();

        assert_eq!(
            stream.push(b"data: [DONE]\n\ninvalid\n"),
            Err(StreamError::DataAfterDone)
        );

        assert_eq!(stream.finish(), Err(StreamError::DecoderFailed));
        assert!(!stream.is_done());
    }

    #[test]
    fn cr_only_line_endings_are_supported() {
        let mut stream = decoder();

        assert_eq!(
            stream.push(b"data: hello\r\r").unwrap(),
            vec![StreamFrame::Data(b"hello".to_vec())]
        );

        assert_eq!(
            stream.push(b"data: [DONE]\r\r").unwrap(),
            vec![StreamFrame::Done]
        );

        assert!(stream.finish().is_ok());
    }

    #[test]
    fn fragmented_crlf_does_not_create_extra_events() {
        let mut stream = decoder();

        assert!(stream.push(b"data: hello\r").unwrap().is_empty());

        assert_eq!(
            stream.push(b"\n\r\n").unwrap(),
            vec![StreamFrame::Data(b"hello".to_vec())]
        );

        assert_eq!(
            stream.push(b"data: [DONE]\r").unwrap(),
            Vec::<StreamFrame>::new()
        );

        assert_eq!(stream.push(b"\n\r\n").unwrap(), vec![StreamFrame::Done]);

        assert!(stream.finish().is_ok());
    }

    #[test]
    fn oversized_metadata_is_rejected() {
        let mut stream = SseDecoder::new(256, 16).unwrap();

        assert_eq!(
            stream.push(b"id: 12345678901234567890\n\n"),
            Err(StreamError::SizeLimit)
        );

        assert_eq!(stream.finish(), Err(StreamError::DecoderFailed));
    }

    #[test]
    fn unsupported_named_events_are_rejected() {
        let mut stream = decoder();

        assert_eq!(
            stream.push(b"event: error\ndata: [DONE]\n\n"),
            Err(StreamError::MalformedFrame)
        );

        assert_eq!(stream.finish(), Err(StreamError::DecoderFailed));
    }

    #[test]
    fn incomplete_finish_permanently_invalidates_decoder() {
        let mut stream = decoder();

        assert_eq!(stream.finish(), Err(StreamError::EmptyBody));

        assert_eq!(
            stream.push(b"data: [DONE]\n\n"),
            Err(StreamError::DecoderFailed)
        );

        assert!(!stream.is_done());
    }

    #[test]
    fn crlf_counts_both_bytes_against_event_limit() {
        let mut lf = SseDecoder::new(100, 8).unwrap();

        assert!(lf.push(b"data: x\n").is_ok());

        let mut crlf = SseDecoder::new(100, 8).unwrap();

        assert_eq!(crlf.push(b"data: x\r\n"), Err(StreamError::SizeLimit));

        assert_eq!(crlf.finish(), Err(StreamError::DecoderFailed));
    }
    #[test]
    fn single_byte_long_line_and_alternating_boundaries_are_bounded() {
        let payload = format!(
            "data: {}café\r\n\r\ndata: second\r\rdata: third\n\ndata: [DONE]\r\n\r\n",
            "x".repeat(60_000)
        );
        let mut decoder = SseDecoder::new(65_536, 65_536).unwrap();
        let mut frames = Vec::new();
        for byte in payload.as_bytes() {
            frames.extend(decoder.push(&[*byte]).unwrap());
        }
        assert_eq!(frames.len(), 4);
        assert_eq!(frames[1], StreamFrame::Data(b"second".to_vec()));
        assert_eq!(frames[2], StreamFrame::Data(b"third".to_vec()));
        assert_eq!(frames[3], StreamFrame::Done);
        assert_eq!(decoder.received_bytes(), payload.len());
        decoder.finish().unwrap();
        let mut limited = SseDecoder::new(100, 8).unwrap();
        for byte in b"data: xx" {
            limited.push(&[*byte]).unwrap();
        }
        assert_eq!(limited.push(b"x"), Err(StreamError::SizeLimit));
        assert_eq!(
            limited.push(b"\n\ndata: [DONE]\n\n"),
            Err(StreamError::DecoderFailed)
        );
    }

    #[test]
    fn heartbeat_volume_and_metadata_do_not_accumulate_or_escape_limits() {
        let heartbeat = ": beat\r\n\r\n";
        let mut payload = heartbeat.repeat(40_000);
        payload.push_str("id: a\r\nretry: 1\r\nevent: message\r\ndata: ok\r\n\r\ndata: [DONE]\n\n");
        for size in [1, 17, payload.len()] {
            let mut decoder = SseDecoder::new(payload.len(), 128).unwrap();
            let frames: Vec<_> = payload
                .as_bytes()
                .chunks(size)
                .flat_map(|c| decoder.push(c).unwrap())
                .collect();
            assert_eq!(
                frames,
                vec![StreamFrame::Data(b"ok".to_vec()), StreamFrame::Done]
            );
            assert_eq!(decoder.received_bytes(), payload.len());
            decoder.finish().unwrap();
        }
        let mut decoder = SseDecoder::new(1024, 64).unwrap();
        assert_eq!(
            decoder.push("id: a\n".repeat(11).as_bytes()),
            Err(StreamError::SizeLimit)
        );
        assert_eq!(decoder.finish(), Err(StreamError::DecoderFailed));
    }
}
