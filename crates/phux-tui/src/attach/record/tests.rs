//! What a recording holds, and what a disk that fails does to it.

use super::*;
use phux_record::cast::{EventCode, read_cast};

/// Shared in-memory `Seek` sink; `fail` makes it error like a full disk.
#[derive(Clone, Default)]
struct MemSink(Rc<RefCell<MemState>>);

#[derive(Default)]
struct MemState {
    buf: Vec<u8>,
    pos: usize,
    fail: bool,
}

impl MemSink {
    fn contents(&self) -> Vec<u8> {
        self.0.borrow().buf.clone()
    }

    fn set_failing(&self, failing: bool) {
        self.0.borrow_mut().fail = failing;
    }
}

impl Write for MemSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut state = self.0.borrow_mut();
        if state.fail {
            return Err(io::Error::other("simulated full disk"));
        }
        let pos = state.pos;
        let end = pos + buf.len();
        if state.buf.len() < end {
            state.buf.resize(end, 0);
        }
        state.buf[pos..end].copy_from_slice(buf);
        state.pos = end;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.0.borrow().fail {
            return Err(io::Error::other("simulated full disk"));
        }
        Ok(())
    }
}

impl Seek for MemSink {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        match from {
            SeekFrom::Start(at) => {
                let pos = usize::try_from(at).map_err(io::Error::other)?;
                self.0.borrow_mut().pos = pos;
                Ok(at)
            }
            // The recorder only ever seeks to the header; anything else is
            // a bug we want to see loudly rather than emulate.
            _ => Err(io::Error::other("MemSink supports SeekFrom::Start only")),
        }
    }
}

/// A sink that accepts at most `limit` bytes per call — the short-write
/// terminal the tee must not desynchronize against.
struct ShortWriter {
    got: Vec<u8>,
    limit: usize,
}

impl Write for ShortWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let take = buf.len().min(self.limit);
        self.got.extend_from_slice(&buf[..take]);
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn recorder(sink: MemSink) -> SessionRecorder<MemSink> {
    SessionRecorder::with_writer(sink, 80, 24, Some("t"), CastVersion::V2).expect("recorder opens")
}

/// Concatenate every `o` event's payload from a finished cast.
fn output_text(bytes: &[u8]) -> String {
    let (_, events) = read_cast(bytes).expect("cast parses");
    events
        .iter()
        .filter(|e| e.code == EventCode::Output)
        .map(|e| e.data.clone())
        .collect()
}

#[test]
fn tee_records_exactly_the_bytes_the_inner_sink_accepted() {
    let sink = MemSink::default();
    let rec = Rc::new(RefCell::new(recorder(sink.clone())));
    let mut inner = ShortWriter {
        got: Vec::new(),
        limit: 3,
    };
    {
        let mut tee = TeeSink {
            inner: &mut inner,
            rec: Rc::clone(&rec),
        };
        // One raw `write` of 10 bytes: the inner sink takes 3, so exactly
        // 3 must reach the recording.
        let taken = tee.write(b"abcdefghij").expect("tee write");
        assert_eq!(taken, 3, "short write is reported honestly");
    }
    Rc::try_unwrap(rec)
        .expect("sole owner")
        .into_inner()
        .finish()
        .expect("finish");
    assert_eq!(
        output_text(&sink.contents()),
        "abc",
        "the recording must hold the accepted prefix, never the whole buffer"
    );
    assert_eq!(inner.got, b"abc");
}

#[test]
fn flush_emits_a_resize_event_when_the_probe_reports_new_dims() {
    let sink = MemSink::default();
    // Popped from the end: first probe agrees with the header, second
    // reports a genuine resize.
    let mut scripted = vec![(100_u16, 30_u16), (80, 24)];
    let rec = Rc::new(RefCell::new(
        recorder(sink.clone()).with_size_probe(Box::new(move || scripted.pop())),
    ));
    let mut inner = Vec::new();
    {
        let mut tee = TeeSink {
            inner: &mut inner,
            rec: Rc::clone(&rec),
        };
        tee.flush().expect("first flush");
        tee.flush().expect("second flush");
    }
    Rc::try_unwrap(rec)
        .expect("sole owner")
        .into_inner()
        .finish()
        .expect("finish");
    let (_, events) = read_cast(sink.contents().as_slice()).expect("cast parses");
    let resizes: Vec<_> = events
        .iter()
        .filter(|e| e.code == EventCode::Resize)
        .collect();
    assert_eq!(resizes.len(), 1, "only the real size change is recorded");
    assert_eq!(resizes[0].data, "100x30");
}

#[test]
fn recorder_writes_a_parsable_v2_header_with_the_initial_dims() {
    let sink = MemSink::default();
    let mut rec =
        SessionRecorder::with_writer(sink.clone(), 120, 40, Some("demo"), CastVersion::V2)
            .expect("recorder opens");
    rec.record(b"hi");
    rec.finish().expect("finish");

    let (header, events) = read_cast(sink.contents().as_slice()).expect("cast parses");
    assert_eq!(header.cols, 120);
    assert_eq!(header.rows, 40);
    assert_eq!(header.title.as_deref(), Some("demo"));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "hi");
}

#[test]
fn finish_writes_a_duration_field() {
    let sink = MemSink::default();
    let mut rec = recorder(sink.clone());
    rec.record(b"x");
    rec.finish().expect("finish");

    let raw = sink.contents();
    let text = String::from_utf8(raw).expect("utf-8");
    let head = text.lines().next().expect("header line");
    assert!(
        head.contains("\"duration\":"),
        "header must be backfilled in place: {head}"
    );
    // The rewrite must not have eaten into the first event line.
    let (_, events) = read_cast(text.as_bytes()).expect("cast still parses");
    assert_eq!(events.len(), 1, "the event stream survives the rewrite");
    assert_eq!(events[0].data, "x");
}

#[test]
fn finish_in_place_is_idempotent_and_stops_future_writes() {
    let sink = MemSink::default();
    let mut rec = recorder(sink.clone());
    rec.record(b"complete");

    rec.finish_in_place().expect("first finish");
    let finished = sink.contents();
    let text = String::from_utf8(finished.clone()).expect("utf-8");
    assert_eq!(
        text.matches("\"duration\":").count(),
        1,
        "duration is backfilled exactly once"
    );

    rec.record(b"must not be appended");
    rec.finish_in_place().expect("repeated finish");
    assert_eq!(
        sink.contents(),
        finished,
        "writes and finalization after finish must leave the cast unchanged"
    );
    let (_, events) = read_cast(finished.as_slice()).expect("cast still parses");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "complete");
}

#[test]
fn recorder_write_failure_is_logged_once_and_then_silent() {
    let sink = MemSink::default();
    let rec = Rc::new(RefCell::new(recorder(sink.clone())));
    let mut inner = Vec::new();
    {
        let mut tee = TeeSink {
            inner: &mut inner,
            rec: Rc::clone(&rec),
        };
        tee.write_all(b"before").expect("write before failure");
        sink.set_failing(true);
        tee.write_all(b"during")
            .expect("a full disk must not fail the glass");
        // Even once the sink recovers, the recording stays abandoned: the
        // cast on disk would otherwise have a hole in the middle.
        sink.set_failing(false);
        tee.write_all(b"after").expect("write after failure");
    }
    assert_eq!(
        inner, b"beforeduringafter",
        "the user's terminal keeps receiving every byte"
    );
    assert!(
        rec.borrow().failure().is_some(),
        "the failure latch fires so the warn is emitted exactly once"
    );
    Rc::try_unwrap(rec)
        .expect("sole owner")
        .into_inner()
        .finish()
        .expect("finish on an abandoned recording is not an error");
}

#[test]
fn abandoned_recording_leaves_a_playable_prefix() {
    let sink = MemSink::default();
    let mut rec = recorder(sink.clone());
    rec.record(b"kept");
    sink.set_failing(true);
    rec.record(b"lost");
    sink.set_failing(false);
    rec.finish().expect("finish");

    let (header, events) = read_cast(sink.contents().as_slice()).expect("prefix parses");
    assert_eq!(header.cols, 80);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "kept");
}

#[test]
fn v3_recording_omits_the_duration_rewrite() {
    let sink = MemSink::default();
    let mut rec = SessionRecorder::with_writer(sink.clone(), 80, 24, None, CastVersion::V3)
        .expect("recorder opens");
    rec.record(b"x");
    rec.finish().expect("finish");

    let text = String::from_utf8(sink.contents()).expect("utf-8");
    let head = text.lines().next().expect("header line");
    assert!(!head.contains("duration"), "v3 has no duration key: {head}");
    assert!(
        !head.ends_with(' '),
        "v3 reserves no slack, so no padding is written: {head:?}"
    );
}

#[test]
fn a_virtual_viewport_is_fixed_and_never_emits_a_resize() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("virtual.cast");
    let mut rec = SessionRecorder::create_virtual(&path, 240, 67, Some("work"), CastVersion::V2)
        .expect("virtual recorder");
    rec.record(b"frame");
    for _ in 0..4 {
        rec.poll_resize();
    }
    rec.finish().expect("finish");

    let bytes = std::fs::read(&path).expect("read back");
    let (header, events) = read_cast(bytes.as_slice()).expect("cast parses");
    assert_eq!((header.cols, header.rows), (240, 67));
    assert!(header.env.is_empty(), "a virtual capture claims no TERM");
    assert!(
        events.iter().all(|event| event.code != EventCode::Resize),
        "the virtual probe must not record a resize: {events:?}"
    );
    assert!(
        SessionRecorder::create_virtual(
            &dir.path().join("unused.cast"),
            0,
            24,
            None,
            CastVersion::V2,
        )
        .is_err()
    );
}

#[test]
fn a_posted_label_becomes_a_marker_event() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sink = MemSink::default();
    let mut rec = recorder(sink.clone());
    rec.bind_inbox(dir.path());
    phux_record::post_mark_in(dir.path(), "intro").expect("post");
    rec.poll_marks();
    rec.marker("direct");
    rec.finish().expect("finish");

    let (_, events) = read_cast(sink.contents().as_slice()).expect("cast parses");
    let markers: Vec<_> = events
        .iter()
        .filter(|event| event.code == EventCode::Marker)
        .map(|event| event.data.as_str())
        .collect();
    assert_eq!(markers, ["intro", "direct"]);
}
