//! Remuxing concatenated HLS segments into a downloadable MP4.
//!
//! An offline download is just the HLS media playlist fetched as a byte stream: a
//! long run of 188-byte MPEG-TS packets that a player could have consumed directly,
//! but that cannot be handed to the OS media gallery, moved to another device, or
//! seeked reliably. This module turns that stream into a plain ISO-BMFF file while
//! it is still arriving, so a download never needs the whole movie in memory and
//! never needs a second pass over the data.
//!
//! The container writer is deliberately hand-rolled. `muxide` (the crate this app
//! originally declared for the job) queues *every* sample payload in RAM and only
//! emits `mdat` from `finish()`, so a two-hour VOD would need gigabytes of memory
//! and a failed download would lose the lot. It also insists that the first frame
//! carry SPS/PPS and that timestamps increase strictly, which real Chinese VOD
//! clouds routinely violate at segment joins. The writer below streams sample bytes
//! to a scratch file as they arrive, keeps only the per-sample index tables in RAM
//! (a few bytes per frame), and then lays the file out as `ftyp` + `moov` + `mdat`
//! so the result is fast-start: a player can read the index before the whole file
//! has arrived.
//!
//! The transport stream itself is demultiplexed with `mpeg2ts-reader`, which gives
//! us PAT/PMT discovery and PES PTS/DTS parsing. Access units, however, are put
//! together here: an H.264 picture may be spread over several PES packets and a PES
//! may carry more than one picture, which the crate's elementary-stream layer does
//! not attempt to resolve.
//!
//! Limitations, since they are easy to miss:
//!
//! * Only H.264 (stream type `0x1B`) video and AAC-ADTS (`0x0F`) audio are accepted.
//!   An HEVC stream is reported as [`RemuxError::UnsupportedCodec`] rather than
//!   written out as an unplayable file.
//! * Audio is optional; a video-only segment set produces a video-only MP4.
//! * `#EXT-X-MAP` / fragmented-MP4 sources never reach this code: they are not TS.

use std::fmt;
use std::io::{self, Read, Write};

use log::{debug, warn};
use mpeg2ts_reader::demultiplex::{
    Demultiplex, DemuxContext, FilterChangeset, FilterRequest, NullPacketFilter, PacketFilter,
    PatPacketFilter, PmtPacketFilter,
};
use mpeg2ts_reader::packet::{Packet, Pid};
use mpeg2ts_reader::pes::{
    ElementaryStreamConsumer, PesContents, PesHeader, PesPacketFilter, PtsDts,
};
use mpeg2ts_reader::psi;
use mpeg2ts_reader::StreamType;

/// H.264 and the MP4 sample tables keep time in 90 kHz units.
const VIDEO_TIMESCALE: u32 = 90_000;
/// The movie header's timebase, in units per second.
const MOVIE_TIMESCALE: u32 = 1_000;
/// The PES clock is 33 bits wide and wraps roughly every 26.5 hours.
const CLOCK_WRAP: i64 = 1 << 33;
/// One AAC frame is 1024 PCM samples per raw data block.
const AAC_FRAME_SAMPLES: u32 = 1024;
/// Fallback picture duration (40 ms) until the stream tells us its real cadence.
const DEFAULT_FRAME_DURATION: i64 = 3_600;
/// Shortest and longest believable spacing between two pictures (100..10 fps).
const MIN_FRAME_DURATION: i64 = 900;
const MAX_FRAME_DURATION: i64 = 9_000;
/// A bigger jump than this is a discontinuity, not a frame duration.
const MAX_TIME_GAP: i64 = 2 * VIDEO_TIMESCALE as i64;
/// How much data is read from the source in one go.
const READ_CHUNK: usize = 64 * 1024;

/// What the downloader reports once a stream has been remuxed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RemuxStats {
    pub video_frames: u64,
    pub audio_frames: u64,
    pub duration_secs: f64,
}

/// Why a stream could not be turned into an MP4.
#[derive(Debug)]
pub enum RemuxError {
    /// The stream is not H.264/AAC and cannot be written as a playable MP4.
    UnsupportedCodec(String),
    /// The stream carried no H.264 pictures at all.
    NoVideo,
    /// Reading the source or writing the result failed.
    Io(io::Error),
    /// The stream was understood but not enough of it arrived to build a valid file.
    Mux(String),
}

impl fmt::Display for RemuxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RemuxError::UnsupportedCodec(detail) => write!(f, "unsupported stream: {detail}"),
            RemuxError::NoVideo => write!(f, "the stream contains no H.264 video"),
            RemuxError::Io(err) => write!(f, "I/O error: {err}"),
            RemuxError::Mux(detail) => write!(f, "cannot mux this stream: {detail}"),
        }
    }
}

impl std::error::Error for RemuxError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RemuxError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for RemuxError {
    fn from(err: io::Error) -> Self {
        RemuxError::Io(err)
    }
}

/// Streams a complete MPEG-TS byte stream into a progressive MP4 at `out`.
///
/// The input is consumed sequentially in [`READ_CHUNK`]-sized pieces and nothing
/// larger than one access unit (plus the per-sample index tables) is held in
/// memory. The output is written only once the whole stream has been parsed, so an
/// error leaves `out` untouched rather than half-muxed.
pub fn ts_to_mp4<R: Read, W: Write>(input: R, out: W) -> Result<RemuxStats, RemuxError> {
    // The output writer stays out of the demultiplexer context: `mpeg2ts-reader`
    // requires that context to be `'static`, and a borrowed writer is not. Nothing
    // is written until `finish`, so this costs nothing.
    let mut ctx = RemuxContext::new(Mp4Builder::new()?);
    let mut demux = Demultiplex::new(&mut ctx);
    let mut feeder = TsFeeder::default();
    let mut source = input;
    let mut chunk = vec![0u8; READ_CHUNK];

    loop {
        let read = match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(RemuxError::Io(err)),
        };
        feeder.feed(&chunk[..read], &mut demux, &mut ctx)?;
        if ctx.aborted() {
            break;
        }
    }

    feeder.feed(&[], &mut demux, &mut ctx)?;
    ctx.finish(out)
}

// ---------------------------------------------------------------------------
// Transport stream feeding
// ---------------------------------------------------------------------------

/// Re-aligns the byte stream to 188-byte packets before handing them to the demuxer.
///
/// `Demultiplex::push` assumes a packet-aligned buffer and stops consuming at the
/// first packet whose sync byte is wrong, so one corrupt packet in the middle of a
/// chunk would silently discard the rest of that chunk. Feeding one verified packet
/// at a time both survives that and keeps resynchronisation under our control.
#[derive(Default)]
struct TsFeeder {
    pending: Vec<u8>,
}

impl TsFeeder {
    fn feed(
        &mut self,
        data: &[u8],
        demux: &mut Demultiplex<RemuxContext>,
        ctx: &mut RemuxContext,
    ) -> Result<(), RemuxError> {
        self.pending.extend_from_slice(data);
        let mut pos = 0;

        while self.pending.len() - pos >= Packet::SIZE {
            if self.pending[pos] != Packet::SYNC_BYTE {
                match find_sync(&self.pending[pos..]) {
                    Some(skip) => {
                        warn!("MPEG-TS: skipping {skip} bytes looking for a packet boundary");
                        pos += skip;
                    }
                    None => {
                        // Only a possible packet prefix is left: keep the tail so
                        // the next chunk can complete it.
                        let tail = &self.pending[pos..];
                        let keep = tail
                            .iter()
                            .rposition(|&byte| byte == Packet::SYNC_BYTE)
                            .map_or(0, |index| tail.len() - index);
                        pos = self.pending.len() - keep;
                        break;
                    }
                }
                continue;
            }
            demux.push(ctx, &self.pending[pos..pos + Packet::SIZE]);
            pos += Packet::SIZE;
            if ctx.aborted() {
                return Ok(());
            }
        }

        self.pending.drain(..pos);
        if self.pending.len() > 4 * READ_CHUNK {
            warn!("MPEG-TS: no packet boundary found, dropping buffered bytes");
            self.pending.clear();
        }
        Ok(())
    }
}

/// Index of the next plausible packet start: a sync byte followed by another one
/// 188 bytes later.
fn find_sync(buf: &[u8]) -> Option<usize> {
    let last = buf.len().checked_sub(Packet::SIZE + 1)?;
    (0..=last).find(|&i| buf[i] == Packet::SYNC_BYTE && buf[i + Packet::SIZE] == Packet::SYNC_BYTE)
}

// ---------------------------------------------------------------------------
// Demux context
// ---------------------------------------------------------------------------

/// Demultiplexer context: owns the output muxer and the per-stream state.
///
/// Media state lives here rather than inside the packet filters because the PMT is
/// usually re-sent at every segment boundary and each retransmission replaces the
/// filter for that PID. If the access-unit buffers lived in those filters they
/// would be thrown away mid-picture.
struct RemuxContext {
    changeset: FilterChangeset<TsFilter>,
    muxer: Mp4Builder,
    video: Option<VideoStream>,
    audio: Option<AudioStream>,
    /// Codec problems and I/O failures, which cannot be returned from a filter.
    fatal: Option<RemuxError>,
    seen_pmt: bool,
}

impl RemuxContext {
    fn new(muxer: Mp4Builder) -> Self {
        Self {
            changeset: FilterChangeset::default(),
            muxer,
            video: None,
            audio: None,
            fatal: None,
            seen_pmt: false,
        }
    }

    /// True once a fatal error has been recorded; the feeder stops early.
    fn aborted(&self) -> bool {
        self.fatal.is_some()
    }

    fn fail(&mut self, err: RemuxError) {
        if self.fatal.is_none() {
            self.fatal = Some(err);
        }
    }

    /// Decides which elementary streams to follow, or why we cannot.
    fn on_stream(&mut self, stream_type: StreamType, pid: Pid) -> TsFilter {
        match stream_type.0 {
            0x1B => {
                if self.video.is_some() {
                    debug!("MPEG-TS: ignoring extra H.264 stream on PID {pid:?}");
                    return TsFilter::Null(NullPacketFilter::default());
                }
                debug!("MPEG-TS: H.264 video on PID {pid:?}");
                self.video = Some(VideoStream::default());
                TsFilter::Pes(PesPacketFilter::new(EsConsumer::Video))
            }
            0x0F => {
                if self.audio.is_some() {
                    debug!("MPEG-TS: ignoring extra AAC stream on PID {pid:?}");
                    return TsFilter::Null(NullPacketFilter::default());
                }
                debug!("MPEG-TS: AAC audio on PID {pid:?}");
                self.audio = Some(AudioStream::default());
                TsFilter::Pes(PesPacketFilter::new(EsConsumer::Audio))
            }
            0x24 => {
                self.fail(RemuxError::UnsupportedCodec(
                    "HEVC (H.265) video is not supported; only H.264 can be remuxed".to_owned(),
                ));
                TsFilter::Null(NullPacketFilter::default())
            }
            other if is_other_video(other) => {
                self.fail(RemuxError::UnsupportedCodec(format!(
                    "video stream type 0x{other:02X} ({}) is not supported; only H.264 can be \
                     remuxed",
                    codec_label(other)
                )));
                TsFilter::Null(NullPacketFilter::default())
            }
            other => {
                debug!("MPEG-TS: ignoring stream type 0x{other:02X} on PID {pid:?}");
                TsFilter::Null(NullPacketFilter::default())
            }
        }
    }

    fn video_begin(&mut self, header: &PesHeader<'_>) {
        let (timestamps, payload) = pes_payload(header);
        let Some(video) = self.video.as_mut() else {
            return;
        };

        if let Err(err) = video.begin(timestamps, payload, &mut self.muxer) {
            self.fail(RemuxError::Io(err));
        }
    }

    fn video_continue(&mut self, data: &[u8]) {
        let Some(video) = self.video.as_mut() else {
            return;
        };
        if let Err(err) = video.push(data, &mut self.muxer) {
            self.fail(RemuxError::Io(err));
        }
    }

    fn audio_begin(&mut self, header: &PesHeader<'_>) {
        let (timestamps, payload) = pes_payload(header);
        let Some(audio) = self.audio.as_mut() else {
            return;
        };

        if let Err(err) = audio.begin(timestamps, payload, &mut self.muxer) {
            self.fail(RemuxError::Io(err));
        }
    }

    fn audio_continue(&mut self, data: &[u8]) {
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        if let Err(err) = audio.push(data, &mut self.muxer) {
            self.fail(RemuxError::Io(err));
        }
    }

    fn finish<W: Write>(mut self, out: W) -> Result<RemuxStats, RemuxError> {
        if let Some(err) = self.fatal {
            return Err(err);
        }
        if !self.seen_pmt {
            return Err(RemuxError::Mux(
                "no PAT/PMT found; the download does not look like MPEG-TS".to_owned(),
            ));
        }
        let Some(video) = self.video.as_mut() else {
            return Err(RemuxError::NoVideo);
        };
        if let Err(err) = video.finish(&mut self.muxer) {
            return Err(RemuxError::Io(err));
        }
        self.muxer.finish(out)
    }
}

impl DemuxContext for RemuxContext {
    type F = TsFilter;

    fn filter_changeset(&mut self) -> &mut FilterChangeset<Self::F> {
        &mut self.changeset
    }

    fn construct(&mut self, req: FilterRequest<'_, '_>) -> Self::F {
        match req {
            FilterRequest::ByPid(pid) if pid == psi::pat::PAT_PID => {
                TsFilter::Pat(PatPacketFilter::default())
            }
            FilterRequest::Pmt {
                pid,
                program_number,
            } => {
                self.seen_pmt = true;
                TsFilter::Pmt(PmtPacketFilter::new(pid, program_number))
            }
            FilterRequest::ByStream {
                stream_type,
                stream_info,
                ..
            } => self.on_stream(stream_type, stream_info.elementary_pid()),
            _ => TsFilter::Null(NullPacketFilter::default()),
        }
    }
}

/// Stream types that announce a video codec.
fn is_other_video(stream_type: u8) -> bool {
    matches!(
        stream_type,
        0x01 | 0x02 | 0x10 | 0x1F | 0x20 | 0x21 | 0x25 | 0x33 | 0x42 | 0xEA
    )
}

/// A human name for a stream type, for the error message.
fn codec_label(stream_type: u8) -> &'static str {
    match stream_type {
        0x01 => "MPEG-1 video",
        0x02 => "MPEG-2 video",
        0x10 => "MPEG-4 part 2 video",
        0x1F => "AVC video carried as SVC",
        0x20 => "MVC video",
        0x21 => "JPEG 2000 video",
        0x24 => "HEVC (H.265) video",
        0x25 => "HEVC video carried as SVC",
        0x33 => "VVC (H.266) video",
        0x42 => "AVS video",
        0xEA => "VC-1 video",
        _ => "unknown video",
    }
}

/// Packet filter variants the demultiplexer can insert.
enum TsFilter {
    Pat(PatPacketFilter<RemuxContext>),
    Pmt(PmtPacketFilter<RemuxContext>),
    Pes(PesPacketFilter<RemuxContext, EsConsumer>),
    Null(NullPacketFilter<RemuxContext>),
}

impl PacketFilter for TsFilter {
    type Ctx = RemuxContext;

    fn consume(&mut self, ctx: &mut Self::Ctx, packet: &Packet<'_>) {
        match self {
            TsFilter::Pat(filter) => filter.consume(ctx, packet),
            TsFilter::Pmt(filter) => filter.consume(ctx, packet),
            TsFilter::Pes(filter) => filter.consume(ctx, packet),
            TsFilter::Null(filter) => filter.consume(ctx, packet),
        }
    }
}

/// Just enough identity for the elementary-stream consumer to route its callbacks.
#[derive(Clone, Copy)]
enum EsConsumer {
    Video,
    Audio,
}

impl ElementaryStreamConsumer<RemuxContext> for EsConsumer {
    fn start_stream(&mut self, _ctx: &mut RemuxContext) {}

    fn begin_packet(&mut self, ctx: &mut RemuxContext, header: PesHeader<'_>) {
        match self {
            EsConsumer::Video => ctx.video_begin(&header),
            EsConsumer::Audio => ctx.audio_begin(&header),
        }
    }

    fn continue_packet(&mut self, ctx: &mut RemuxContext, data: &[u8]) {
        match self {
            EsConsumer::Video => ctx.video_continue(data),
            EsConsumer::Audio => ctx.audio_continue(data),
        }
    }

    fn end_packet(&mut self, _ctx: &mut RemuxContext) {}

    fn continuity_error(&mut self, ctx: &mut RemuxContext) {
        // The demultiplexer abandons the rest of this PES, so whatever an access
        // unit had collected from it is truncated. Half a picture is worse than a
        // missing one: drop it and let the timestamp continuity fixup cover the gap.
        match self {
            EsConsumer::Video => {
                // Segment boundaries restart the continuity counter, and a lost
                // packet truncates a PES. Either way the picture that was being
                // collected is over: close it rather than dropping a whole frame.
                warn!("MPEG-TS: discontinuity, closing the current video frame");
                if let Some(video) = ctx.video.as_mut() {
                    if let Err(err) = video.finish(&mut ctx.muxer) {
                        ctx.fail(RemuxError::Io(err));
                    }
                }
            }
            EsConsumer::Audio => {
                if let Some(audio) = ctx.audio.as_mut() {
                    warn!("MPEG-TS: discontinuity, dropping partial audio data");
                    audio.discard_partial();
                }
            }
        }
    }
}

/// A PES timestamp pair: the presentation time, and the decode time when the
/// stream distinguishes them (B-frames do).
type Timestamps = (u64, Option<u64>);

/// Splits a PES header into its timestamps and the elementary stream payload.
fn pes_payload<'buf>(header: &PesHeader<'buf>) -> (Option<Timestamps>, Option<&'buf [u8]>) {
    match header.contents() {
        PesContents::Parsed(Some(parsed)) => {
            let timestamps = match parsed.pts_dts() {
                Ok(PtsDts::Both { pts, dts }) => match (pts, dts) {
                    (Ok(pts), Ok(dts)) => Some((pts.value(), Some(dts.value()))),
                    _ => None,
                },
                Ok(PtsDts::PtsOnly(pts)) => pts.ok().map(|pts| (pts.value(), None)),
                _ => None,
            };
            (timestamps, Some(parsed.payload()))
        }
        PesContents::Parsed(None) => (None, None),
        PesContents::Payload(data) => (None, Some(data)),
    }
}

// ---------------------------------------------------------------------------
// H.264 access-unit assembly
// ---------------------------------------------------------------------------

/// Collects Annex B NAL units out of PES payloads that may split them anywhere.
#[derive(Default)]
struct NalScanner {
    buf: Vec<u8>,
    scanned: usize,
    inside_nal: bool,
}

impl NalScanner {
    fn push(&mut self, data: &[u8], out: &mut Vec<Vec<u8>>) {
        self.buf.extend_from_slice(data);
        let mut index = self.scanned;
        while index + 3 <= self.buf.len() {
            if self.buf[index] == 0 && self.buf[index + 1] == 0 && self.buf[index + 2] == 1 {
                if self.inside_nal {
                    let end = trim_trailing_zeros(&self.buf[..index]);
                    if end > 0 {
                        out.push(self.buf[..end].to_vec());
                    }
                }
                self.buf.drain(..index + 3);
                self.inside_nal = true;
                index = 0;
                continue;
            }
            index += 1;
        }
        // A start code may straddle the next chunk; re-examine those last two bytes.
        self.scanned = index;
    }

    /// Emits a trailing NAL that no following start code terminated (end of stream).
    fn flush(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.inside_nal {
            let end = trim_trailing_zeros(&self.buf);
            if end > 0 {
                out.push(self.buf[..end].to_vec());
            }
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.scanned = 0;
        self.inside_nal = false;
    }
}

fn trim_trailing_zeros(data: &[u8]) -> usize {
    let mut end = data.len();
    while end > 0 && data[end - 1] == 0 {
        end -= 1;
    }
    end
}

/// A video stream's in-progress access unit, parameter sets and clock.
#[derive(Default)]
struct VideoStream {
    scanner: NalScanner,
    nals: Vec<Vec<u8>>,
    /// The sample being assembled, already in AVCC (length-prefixed) form.
    sample: Vec<u8>,
    sample_has_slice: bool,
    sample_is_key: bool,
    sample_timestamp: Option<Timestamps>,
    pes_timestamp: Option<Timestamps>,
    timeline: Timeline,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    started: bool,
    skipped: u64,
}

impl VideoStream {
    /// Opens a picture: the PES timestamps that came with it and the first
    /// payload, which is where a NAL boundary usually falls.
    fn begin(
        &mut self,
        timestamps: Option<Timestamps>,
        payload: Option<&[u8]>,
        muxer: &mut Mp4Builder,
    ) -> io::Result<()> {
        if let Some(timestamps) = timestamps {
            self.pes_timestamp = Some(timestamps);
        }

        match payload {
            Some(data) => self.push(data, muxer),
            None => Ok(()),
        }
    }

    fn push(&mut self, data: &[u8], muxer: &mut Mp4Builder) -> io::Result<()> {
        let mut nals = std::mem::take(&mut self.nals);
        self.scanner.push(data, &mut nals);
        for nal in nals.drain(..) {
            self.nal(&nal, muxer)?;
            if self.sample.len() > 32 * 1024 * 1024 {
                warn!("MPEG-TS: dropping an oversized video access unit");
                self.discard_partial();
            }
        }
        self.nals = nals;
        Ok(())
    }

    /// Called at end of stream: nothing will complete the pending picture, but if it
    /// has slices it is a real frame, so emit it.
    fn finish(&mut self, muxer: &mut Mp4Builder) -> io::Result<()> {
        let mut nals = std::mem::take(&mut self.nals);
        self.scanner.flush(&mut nals);
        for nal in nals.drain(..) {
            self.nal(&nal, muxer)?;
        }
        self.nals = nals;
        if self.sample_has_slice {
            self.flush_sample(muxer)?;
        }
        Ok(())
    }

    fn flush_sample(&mut self, muxer: &mut Mp4Builder) -> io::Result<()> {
        if !self.sample_has_slice || self.sample.is_empty() {
            self.reset_sample();
            return Ok(());
        }
        let key = self.sample_is_key;
        if !self.started {
            // The first MP4 sample has to be an IDR: nothing before it is decodable
            // on its own, and `stss` would otherwise point at a non-sync sample.
            if !key {
                self.skipped += 1;
                if self.skipped == 1 {
                    warn!("MPEG-TS: stream starts mid-GOP, waiting for the next IDR");
                }
                self.reset_sample();
                return Ok(());
            }
            self.started = true;
        }
        match (&self.sps, &self.pps) {
            (Some(sps), Some(pps)) => muxer.set_avc_config(sps, pps),
            _ => {
                warn!("MPEG-TS: H.264 picture arrived before SPS/PPS, dropping it");
                self.reset_sample();
                return Ok(());
            }
        }

        let (pts_raw, dts_raw) = match self.sample_timestamp.take() {
            Some((pts, Some(dts))) => (pts, dts),
            Some((pts, None)) => (pts, pts),
            None => {
                let next = (self.timeline.last_raw() + self.timeline.step()).max(0);
                (next as u64, next as u64)
            }
        };
        let dts = self.timeline.map(dts_raw);
        let mut cts = clamp_composition_offset(pts_raw as i64 - dts_raw as i64);
        if dts + cts < 0 {
            cts = -dts;
        }
        let pts = (dts + cts).max(dts);

        let sample = std::mem::take(&mut self.sample);
        muxer.write_video(&sample, pts, dts, key, dts_raw as i64)?;
        self.reset_sample();
        Ok(())
    }

    fn reset_sample(&mut self) {
        self.sample.clear();
        self.sample_has_slice = false;
        self.sample_is_key = false;
        self.sample_timestamp = None;
    }

    /// Throws away the picture being assembled (used on a truncated PES).
    fn discard_partial(&mut self) {
        self.scanner.reset();
        self.nals.clear();
        self.reset_sample();
    }

    /// Classifies one NAL and either joins it to the pending picture or starts a
    /// new one. This is the rule the H.264 Annex B byte-stream format rests on: an
    /// access unit is a set of slices that share a picture, introduced by any
    /// parameter sets, SEI or delimiter that precede it.
    fn nal(&mut self, nal: &[u8], muxer: &mut Mp4Builder) -> io::Result<()> {
        let Some(&header) = nal.first() else {
            return Ok(());
        };
        let nal_type = header & 0x1F;
        match nal_type {
            7 | 8 => {
                if nal_type == 7 && self.sps.is_none() {
                    self.sps = Some(nal.to_vec());
                }
                if nal_type == 8 && self.pps.is_none() {
                    self.pps = Some(nal.to_vec());
                }
                if self.sample_has_slice {
                    self.flush_sample(muxer)?;
                }
                self.append(nal);
            }
            9 => {
                // An access unit delimiter exists precisely to mark this boundary.
                if self.sample_has_slice {
                    self.flush_sample(muxer)?;
                }
                self.append(nal);
            }
            1..=5 => {
                let first_slice = first_mb_in_slice(nal) == Some(0);
                if self.sample_has_slice && first_slice {
                    self.flush_sample(muxer)?;
                }
                self.append(nal);
                self.sample_has_slice = true;
                if nal_type == 5 {
                    self.sample_is_key = true;
                }
            }
            _ => {
                // SEI, sequence/frame end, filler, extensions: they belong to the
                // next picture once the current one has a slice.
                if self.sample_has_slice {
                    self.flush_sample(muxer)?;
                }
                self.append(nal);
            }
        }
        Ok(())
    }

    fn append(&mut self, nal: &[u8]) {
        if self.sample.is_empty() {
            self.sample_timestamp = self.pes_timestamp;
            self.sample_is_key = false;
        }
        self.sample
            .extend_from_slice(&(nal.len() as u32).to_be_bytes());
        self.sample.extend_from_slice(nal);
    }
}

/// The clock translation: raw PES ticks in, a monotonic timeline starting at zero out.
#[derive(Debug, Clone, Copy)]
struct Timeline {
    base: Option<i64>,
    last_raw: i64,
    last_out: i64,
    step: i64,
    wrap: i64,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            base: None,
            last_raw: 0,
            last_out: 0,
            step: DEFAULT_FRAME_DURATION,
            wrap: 0,
        }
    }
}

impl Timeline {
    fn step(&self) -> i64 {
        self.step
    }

    fn last_raw(&self) -> i64 {
        self.last_raw
    }

    /// Maps a raw timestamp onto the track timeline. The first call defines zero;
    /// afterwards gaps that are too large (or backwards) collapse to one nominal
    /// frame so `stts` stays sane across `#EXT-X-DISCONTINUITY` joins and across
    /// advert blocks removed from the playlist.
    fn map(&mut self, raw: u64) -> i64 {
        let raw = unwrap_clock(raw, &mut self.wrap, self.last_raw);
        let Some(base) = self.base else {
            self.base = Some(raw);
            self.last_raw = raw;
            self.last_out = 0;
            return 0;
        };
        let delta = raw - self.last_raw;
        let out = if delta > 0 && delta <= MAX_TIME_GAP {
            if (MIN_FRAME_DURATION..=MAX_FRAME_DURATION).contains(&delta) {
                self.step = delta;
            }
            raw - base
        } else {
            let out = self.last_out + self.step;
            debug!("MPEG-TS: jumping {delta} ticks, continuing at {out}");
            // Re-anchor so later samples keep their own spacing.
            self.base = Some(raw - out);
            out
        };
        self.last_raw = raw;
        self.last_out = out;
        out
    }
}

/// Unwraps the 33-bit PES clock into a monotonically increasing value.
fn unwrap_clock(raw: u64, wrap: &mut i64, last: i64) -> i64 {
    let mut value = raw as i64 + *wrap;
    if value + CLOCK_WRAP / 2 < last {
        *wrap += CLOCK_WRAP;
        value += CLOCK_WRAP;
    }
    value
}

/// B-frames make PTS run ahead of DTS by a couple of frames; anything larger is a
/// broken timestamp and would only confuse the composition offset table.
fn clamp_composition_offset(offset: i64) -> i64 {
    offset.clamp(-(VIDEO_TIMESCALE as i64) / 4, VIDEO_TIMESCALE as i64 / 4)
}

mod mp4;

use mp4::Mp4Builder;

/// `first_mb_in_slice` is the first Exp-Golomb value of a slice header. Its value
/// tells a new picture (0) apart from another slice of the current one.
fn first_mb_in_slice(nal: &[u8]) -> Option<u32> {
    if nal.len() < 2 {
        return None;
    }
    let rbsp = unescape_prefix(&nal[1..], 8);
    BitReader::new(&rbsp).ue()
}

/// Removes emulation-prevention bytes from the start of a payload.
fn unescape_prefix(data: &[u8], limit: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(limit.min(data.len()));
    let mut zeros = 0;
    for &byte in data.iter().take(limit) {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        if byte == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
        out.push(byte);
    }
    out
}

/// A minimal MSB-first bit reader for the few Exp-Golomb fields we need.
struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.bit / 8)?;
        let value = u32::from((byte >> (7 - (self.bit % 8))) & 1);
        self.bit += 1;
        Some(value)
    }

    fn bits(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            value = (value << 1) | self.bit()?;
        }
        Some(value)
    }

    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let suffix = self.bits(zeros)?;
        Some((1u32 << zeros) - 1 + suffix)
    }

    fn se(&mut self) -> Option<i32> {
        let value = i64::from(self.ue()?);
        let signed = if value % 2 == 0 {
            -(value / 2)
        } else {
            (value + 1) / 2
        };
        Some(signed as i32)
    }

    fn skip_scaling_list(&mut self, size: usize) -> Option<()> {
        let mut last_scale: i32 = 8;
        let mut next_scale: i32 = 8;
        for _ in 0..size {
            if next_scale != 0 {
                let delta = self.se()?;
                next_scale = (last_scale + delta + 256) % 256;
            }
            if next_scale != 0 {
                last_scale = next_scale;
            }
        }
        Some(())
    }
}

/// Width and height from an SPS. The decoder re-reads the SPS from `avcC` anyway;
/// these values only size the `avc1` sample entry, so a wrong guess shows up as a
/// wrong display aspect rather than as a broken file.
fn parse_sps_dimensions(nal: &[u8]) -> Option<(u32, u32)> {
    if nal.len() < 4 {
        return None;
    }
    // Everything after the NAL header is RBSP once the emulation bytes are gone.
    let rbsp = unescape_prefix(&nal[1..], nal.len());
    let mut bits = BitReader::new(&rbsp);
    let profile = bits.bits(8)? as u8;
    bits.bits(8)?; // constraint flags
    bits.bits(8)?; // level
    bits.ue()?; // seq_parameter_set_id

    let mut chroma_format_idc = 1;
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma_format_idc = bits.ue()?;
        if chroma_format_idc == 3 {
            bits.bit()?; // separate_colour_plane_flag
        }
        bits.ue()?; // bit_depth_luma_minus8
        bits.ue()?; // bit_depth_chroma_minus8
        bits.bit()?; // qpprime_y_zero_transform_bypass_flag
        if bits.bit()? == 1 {
            let lists = if chroma_format_idc == 3 { 12 } else { 8 };
            for index in 0..lists {
                if bits.bit()? == 1 {
                    bits.skip_scaling_list(if index < 6 { 16 } else { 64 })?;
                }
            }
        }
    }

    bits.ue()?; // log2_max_frame_num_minus4
    match bits.ue()? {
        0 => {
            bits.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            bits.bit()?; // delta_pic_order_always_zero_flag
            bits.se()?; // offset_for_non_ref_pic
            bits.se()?; // offset_for_top_to_bottom_field
            let cycle = bits.ue()?;
            for _ in 0..cycle {
                bits.se()?;
            }
        }
        _ => {}
    }
    bits.ue()?; // max_num_ref_frames
    bits.bit()?; // gaps_in_frame_num_value_allowed_flag
    let width_mbs = bits.ue()? + 1;
    let height_map = bits.ue()? + 1;
    let frame_mbs_only = bits.bit()? == 1;
    if !frame_mbs_only {
        bits.bit()?; // mb_adaptive_frame_field_flag
    }
    bits.bit()?; // direct_8x8_inference_flag
    let (mut crop_left, mut crop_right, mut crop_top, mut crop_bottom) = (0, 0, 0, 0);
    if bits.bit()? == 1 {
        crop_left = bits.ue()?;
        crop_right = bits.ue()?;
        crop_top = bits.ue()?;
        crop_bottom = bits.ue()?;
    }

    let sub_width = if chroma_format_idc == 3 || chroma_format_idc == 0 {
        1
    } else {
        2
    };
    let sub_height = if chroma_format_idc == 1 { 2 } else { 1 };
    let crop_unit_x = if chroma_format_idc == 0 { 1 } else { sub_width };
    let crop_unit_y = if chroma_format_idc == 0 {
        2 - u32::from(frame_mbs_only)
    } else {
        sub_height * (2 - u32::from(frame_mbs_only))
    };
    let frame_height = (2 - u32::from(frame_mbs_only)) * height_map;

    let width = (width_mbs * 16).saturating_sub(crop_unit_x * (crop_left + crop_right));
    let height = (frame_height * 16).saturating_sub(crop_unit_y * (crop_top + crop_bottom));
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}

// ---------------------------------------------------------------------------
// AAC-ADTS audio
// ---------------------------------------------------------------------------

const AAC_SAMPLE_RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];

#[derive(Debug, Clone, Copy)]
struct AdtsHeader {
    header_len: usize,
    frame_len: usize,
    samples: u32,
    sample_rate: u32,
    channels: u16,
    audio_object_type: u8,
    frequency_index: u8,
}

/// Parses the fixed 7-byte ADTS header (plus the CRC half-word when present).
fn parse_adts(frame: &[u8]) -> Option<AdtsHeader> {
    if frame.len() < 7 || frame[0] != 0xFF || frame[1] & 0xF0 != 0xF0 {
        return None;
    }
    let protection_absent = frame[1] & 0x01 != 0;
    let profile = (frame[2] >> 6) & 0x03;
    let frequency_index = (frame[2] >> 2) & 0x0F;
    let channels = u16::from((frame[2] & 0x01) << 2 | (frame[3] >> 6));
    let frame_len = (usize::from(frame[3] & 0x03) << 11)
        | (usize::from(frame[4]) << 3)
        | usize::from(frame[5] >> 5);
    let blocks = u32::from(frame[6] & 0x03) + 1;
    let sample_rate = *AAC_SAMPLE_RATES.get(usize::from(frequency_index))?;
    let header_len = if protection_absent { 7 } else { 9 };
    if frame_len < header_len || frame_len > 8191 {
        return None;
    }
    Some(AdtsHeader {
        header_len,
        frame_len,
        samples: AAC_FRAME_SAMPLES * blocks,
        sample_rate,
        // channel_configuration 7 means 7.1; MP4 wants a plain channel count and
        // every other value maps one-to-one.
        channels: if channels == 7 { 8 } else { channels.max(1) },
        audio_object_type: profile + 1,
        frequency_index,
    })
}

/// The two-byte AudioSpecificConfig that goes into `esds`.
fn audio_specific_config(header: &AdtsHeader) -> [u8; 2] {
    let aot = u16::from(header.audio_object_type & 0x1F);
    let freq = u16::from(header.frequency_index & 0x0F);
    let channels = header.channels & 0x0F;
    ((aot << 11) | (freq << 7) | (channels << 3)).to_be_bytes()
}

#[derive(Default)]
struct AudioStream {
    buffer: Vec<u8>,
    pes_timestamp: Option<u64>,
    /// Raw 90 kHz ticks of the first frame, for drift correction.
    base: Option<i64>,
    wrap: i64,
    last_raw: i64,
    /// Next output timestamp, in samples.
    next: i64,
    rate: u32,
    channels: u16,
    asc: [u8; 2],
    started: bool,
    warned_config: bool,
}

impl AudioStream {
    /// Opens a PES packet: its PTS and the first ADTS bytes that came with it.
    fn begin(
        &mut self,
        timestamps: Option<Timestamps>,
        payload: Option<&[u8]>,
        muxer: &mut Mp4Builder,
    ) -> io::Result<()> {
        if let Some((pts, _)) = timestamps {
            self.pes_timestamp = Some(pts);
        }

        match payload {
            Some(data) => self.push(data, muxer),
            None => Ok(()),
        }
    }

    /// Throws away a half-received frame across a discontinuity.
    fn discard_partial(&mut self) {
        self.buffer.clear();
    }

    fn push(&mut self, data: &[u8], muxer: &mut Mp4Builder) -> io::Result<()> {
        self.buffer.extend_from_slice(data);
        while let Some(first) = self.buffer.first().copied() {
            // A header split across PES packets is normal: wait for the rest
            // instead of throwing away the sync word.
            if self.buffer.len() < 7 {
                break;
            }
            if first != 0xFF || self.buffer.get(1).map(|byte| byte & 0xF0) != Some(0xF0) {
                // ADTS frames are self-delimiting, so one resync is enough.
                let skip = self
                    .buffer
                    .iter()
                    .skip(1)
                    .position(|&byte| byte == 0xFF)
                    .map_or(self.buffer.len(), |position| position + 1);
                warn!("AAC: resynchronising, dropping {skip} bytes");
                self.buffer.drain(..skip);
                continue;
            }
            let Some(header) = parse_adts(&self.buffer) else {
                self.buffer.drain(..1);
                continue;
            };
            if self.buffer.len() < header.frame_len {
                break;
            }
            if !self.started {
                self.rate = header.sample_rate;
                self.channels = header.channels;
                self.asc = audio_specific_config(&header);
                self.started = true;
            } else if header.sample_rate != self.rate && !self.warned_config {
                warn!(
                    "AAC: sample rate changes from {} to {} Hz, keeping the first",
                    self.rate, header.sample_rate
                );
                self.warned_config = true;
            }

            let raw = self.pes_timestamp.take();
            if self.base.is_none() {
                if let Some(raw) = raw {
                    let unwrapped = unwrap_clock(raw, &mut self.wrap, self.last_raw);
                    self.base = Some(unwrapped);
                    self.last_raw = unwrapped;
                }
            }
            let pts = self.frame_timestamp(raw);
            let duration = header.samples;
            muxer.write_audio(
                &self.buffer[..header.frame_len],
                header.header_len,
                pts,
                duration,
                self.base.unwrap_or(0),
                header.sample_rate,
                header.channels,
                self.asc,
            )?;
            self.next = pts + i64::from(duration);
            self.buffer.drain(..header.frame_len);
        }
        Ok(())
    }

    /// Where this frame belongs on the track timeline, in samples.
    ///
    /// The frame count is the authority (90 kHz does not divide evenly into 44.1 kHz
    /// frames, so PES timestamps cannot be used directly), but a PES timestamp that
    /// runs slightly ahead is a cheap way to stop rounding errors accumulating.
    fn frame_timestamp(&mut self, raw: Option<u64>) -> i64 {
        let Some(raw) = raw else {
            return self.next;
        };
        let Some(base) = self.base else {
            return 0;
        };
        let rate = i64::from(self.rate.max(1));
        let target =
            ((raw as i64 - base) as f64 * rate as f64 / f64::from(VIDEO_TIMESCALE)).round() as i64;
        let drift = target - self.next;
        let pts = if drift.abs() > 2 * i64::from(AAC_FRAME_SAMPLES) {
            debug!("AAC: jumping {drift} samples, continuing at {}", self.next);
            // Move the anchor with us so the frames that follow keep their spacing.
            self.base = Some(
                raw as i64
                    - (self.next as f64 * f64::from(VIDEO_TIMESCALE) / rate as f64).round() as i64,
            );
            self.next
        } else if drift > 0 {
            target
        } else {
            self.next
        };
        self.last_raw = raw as i64;
        pts
    }
}

// ---------------------------------------------------------------------------
// MP4 muxer
// ---------------------------------------------------------------------------

/// Sample index tables for the video track. Only these stay in memory; the sample
/// payload goes to the scratch file as soon as it is complete.
#[derive(Default)]
struct VideoTrack {
    sizes: Vec<u32>,
    durations: Vec<u32>,
    composition_offsets: Vec<i32>,
    spill_offsets: Vec<u64>,
    sync_samples: Vec<u32>,
    last_dts: Option<i64>,
    last_duration: u32,
    base_ticks: Option<i64>,
}

#[derive(Default)]
struct AudioTrack {
    sizes: Vec<u32>,
    durations: Vec<u32>,
    spill_offsets: Vec<u64>,
    base_ticks: Option<i64>,
    rate: u32,
    channels: u16,
    asc: [u8; 2],
}

impl AudioTrack {
    fn media_duration(&self) -> u64 {
        self.durations
            .iter()
            .map(|&duration| u64::from(duration))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    use super::*;

    /// The suite is skipped (never failed) when the tools are not installed; CI
    /// images and developer machines differ.
    fn tools_available() -> bool {
        let ok = |name: &str| {
            Command::new(name)
                .arg("-version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        };
        ok("ffmpeg") && ok("ffprobe")
    }

    /// Encodes a short synthetic clip and returns it as MPEG-TS bytes.
    fn generate_ts(offset_secs: Option<u32>, with_audio: bool) -> Option<Vec<u8>> {
        let mut command = Command::new("ffmpeg");
        command.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25",
        ]);
        if with_audio {
            command.args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100"]);
        }
        command.args([
            "-t",
            "3",
            "-c:v",
            "libx264",
            "-profile:v",
            "high",
            "-bf",
            "2",
            "-pix_fmt",
            "yuv420p",
        ]);
        if with_audio {
            command.args(["-c:a", "aac", "-ac", "2"]);
        } else {
            command.arg("-an");
        }
        if let Some(offset) = offset_secs {
            command.args(["-output_ts_offset", &offset.to_string()]);
        }
        command.args(["-f", "mpegts", "-"]);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());

        let output = command.output().ok()?;
        if !output.status.success() {
            eprintln!("ffmpeg failed: {}", String::from_utf8_lossy(&output.stderr));
            return None;
        }
        Some(output.stdout)
    }

    fn temp_path(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(name);
        (dir, path)
    }

    fn probe_streams(path: &PathBuf) -> String {
        let output = Command::new("ffprobe")
            .args(["-v", "error", "-show_streams", "-of", "json"])
            .arg(path)
            .output()
            .expect("ffprobe");
        assert!(output.status.success(), "ffprobe rejected the file");
        assert!(
            output.stderr.is_empty(),
            "ffprobe complained: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn probe_duration(path: &PathBuf) -> f64 {
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "default=nw=1:nk=1",
            ])
            .arg(path)
            .output()
            .expect("ffprobe");
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .expect("duration")
    }

    /// Decodes the whole file; any container or bitstream damage makes ffmpeg
    /// print to stderr.
    fn decodes_cleanly(path: &PathBuf) {
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-f", "null", "-"])
            .output()
            .expect("ffmpeg");
        assert!(
            output.status.success(),
            "ffmpeg could not decode the result: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stderr.is_empty(),
            "ffmpeg reported errors: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn remux_to_file(ts: &[u8], name: &str) -> (tempfile::TempDir, PathBuf, RemuxStats) {
        let (dir, path) = temp_path(name);
        let file = File::create(&path).expect("create output");
        let stats = ts_to_mp4(Cursor::new(ts), file).expect("remux");
        (dir, path, stats)
    }

    #[test]
    fn remuxes_b_frames_and_aac() {
        if !tools_available() {
            return;
        }
        let Some(ts) = generate_ts(None, true) else {
            return;
        };
        let (_dir, path, stats) = remux_to_file(&ts, "bframes.mp4");

        assert_eq!(stats.video_frames, 75, "3 s at 25 fps");
        assert!(
            stats.audio_frames > 100,
            "AAC frames: {}",
            stats.audio_frames
        );
        assert!(
            (stats.duration_secs - 3.0).abs() < 0.1,
            "duration {}",
            stats.duration_secs
        );

        let streams = probe_streams(&path);
        assert!(streams.contains("\"codec_name\": \"h264\""), "{streams}");
        assert!(streams.contains("\"codec_name\": \"aac\""), "{streams}");
        // Proves the composition offset table survived: without it every frame
        // would be reported as decode order equals display order.
        assert!(
            streams.contains("\"has_b_frames\": 2"),
            "B-frames were flattened: {streams}"
        );
        assert!(
            streams.contains("\"width\": 320") && streams.contains("\"height\": 180"),
            "{streams}"
        );

        let duration = probe_duration(&path);
        assert!((duration - 3.0).abs() < 0.2, "ffprobe duration {duration}");
        decodes_cleanly(&path);
    }

    #[test]
    fn rebases_a_large_timestamp_offset() {
        if !tools_available() {
            return;
        }
        // HLS segment sets routinely start at 10 s or at a segment-count offset;
        // 900 s is an extreme but entirely legal case.
        let Some(ts) = generate_ts(Some(900), true) else {
            return;
        };
        let (_dir, path, stats) = remux_to_file(&ts, "offset.mp4");

        assert_eq!(stats.video_frames, 75);
        assert!(
            (stats.duration_secs - 3.0).abs() < 0.1,
            "the 900 s offset leaked into the output: {}",
            stats.duration_secs
        );
        let duration = probe_duration(&path);
        assert!((duration - 3.0).abs() < 0.2, "ffprobe duration {duration}");
        decodes_cleanly(&path);
    }

    #[test]
    fn a_timestamp_jump_keeps_the_output_monotonic() {
        if !tools_available() {
            return;
        }
        let (Some(first), Some(second)) = (generate_ts(None, true), generate_ts(Some(900), true))
        else {
            return;
        };
        // This is what a `#EXT-X-DISCONTINUITY` join (or an advert block removed
        // from the playlist) looks like: the second half restarts 900 s later.
        let mut joined = first.clone();
        joined.extend_from_slice(&second);

        let (_dir, path, stats) = remux_to_file(&joined, "jump.mp4");

        assert_eq!(stats.video_frames, 150);
        assert!(
            (stats.duration_secs - 6.0).abs() < 0.3,
            "the jump was not collapsed: {}",
            stats.duration_secs
        );
        let duration = probe_duration(&path);
        assert!((duration - 6.0).abs() < 0.4, "ffprobe duration {duration}");
        decodes_cleanly(&path);
    }

    #[test]
    fn video_only_streams_are_fine() {
        if !tools_available() {
            return;
        }
        let Some(ts) = generate_ts(None, false) else {
            return;
        };
        let (_dir, path, stats) = remux_to_file(&ts, "video-only.mp4");

        assert_eq!(stats.video_frames, 75);
        assert_eq!(stats.audio_frames, 0);
        let streams = probe_streams(&path);
        assert!(streams.contains("\"codec_name\": \"h264\""), "{streams}");
        assert!(!streams.contains("\"codec_name\": \"aac\""), "{streams}");
        decodes_cleanly(&path);
    }

    #[test]
    fn junk_before_the_stream_is_skipped() {
        if !tools_available() {
            return;
        }
        let Some(ts) = generate_ts(None, true) else {
            return;
        };
        let mut damaged = vec![0xAA; 1000];
        damaged.extend_from_slice(&ts);
        // A truncated tail is the other half of what a dropped connection leaves.
        damaged.truncate(damaged.len() - 100);

        let (_dir, path, stats) = remux_to_file(&damaged, "damaged.mp4");
        assert!(stats.video_frames >= 70, "frames: {}", stats.video_frames);
        decodes_cleanly(&path);
    }

    #[test]
    fn rejects_hevc_without_writing_a_file() {
        if !tools_available() {
            return;
        }
        let output = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=64x64:rate=25",
                "-t",
                "1",
                "-c:v",
                "libx265",
                "-x265-params",
                "log-level=error",
                "-f",
                "mpegts",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("ffmpeg");
        if !output.status.success() || output.stdout.is_empty() {
            // ffmpeg built without x265; nothing to test.
            return;
        }

        let mut out = Vec::new();
        let result = ts_to_mp4(Cursor::new(&output.stdout), &mut out);
        match result {
            Err(RemuxError::UnsupportedCodec(message)) => {
                assert!(message.contains("HEVC"), "{message}");
            }
            other => panic!("expected UnsupportedCodec, got {other:?}"),
        }
        assert!(out.is_empty(), "a broken file was written");
    }

    #[test]
    fn garbage_input_is_reported_not_panicked() {
        let mut out = Vec::new();
        let result = ts_to_mp4(Cursor::new(vec![0u8; 8 * 1024]), &mut out);
        assert!(matches!(result, Err(RemuxError::Mux(_))));
        assert!(out.is_empty());
    }

    #[test]
    fn sps_dimensions_are_read_from_a_real_encoder() {
        // The SPS of an x264 320x180 High-profile stream, including the
        // emulation-prevention bytes the parser has to remove.
        let sps = [
            0x67u8, 0x64, 0x00, 0x0C, 0xAC, 0xD9, 0x41, 0x41, 0x9F, 0x9F, 0x01, 0x10, 0x00, 0x00,
            0x03, 0x00, 0x10, 0x00, 0x00, 0x03, 0x03, 0x20, 0xF1, 0x42, 0x99, 0x60, 0x00,
        ];
        let (width, height) = parse_sps_dimensions(&sps).expect("parse");
        assert_eq!((width, height), (320, 180));
    }
}
