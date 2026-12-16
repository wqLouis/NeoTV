//! The ISO-BMFF writer: sample bytes go to a scratch file, the tables stay in
//! RAM, and the finished `ftyp`/`moov`/`mdat` is written in one pass at the end.
//!
//! Sample payloads are spilled to a temporary file rather than buffered, so a
//! feature-length download costs a few megabytes of memory instead of several
//! gigabytes; the muxer seeks back over it when it writes the samples out.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

/// A scratch file holding the current `mdat` payload.
///
/// The MP4 header cannot be written until every sample is known (the sample tables
/// are part of it), while the sample bytes are far too large to keep in memory. A
/// scratch file in the temp directory bridges the two: bytes go there while the
/// stream is parsed, then `moov` is written and the payload is copied after it, so
/// the result is still fast-start.
struct SpillFile {
    path: PathBuf,
    writer: Option<BufWriter<File>>,
    len: u64,
}

impl SpillFile {
    fn create() -> io::Result<Self> {
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.subsec_nanos())
            .unwrap_or(0);
        let name = format!(
            "neotv-remux-{}-{}-{nanos}.part",
            process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self {
            path,
            writer: Some(BufWriter::with_capacity(256 * 1024, file)),
            len: 0,
        })
    }

    fn write(&mut self, data: &[u8]) -> io::Result<u64> {
        let offset = self.len;
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| io::Error::other("scratch file already closed"))?;
        writer.write_all(data)?;
        self.len += data.len() as u64;
        Ok(offset)
    }

    fn len(&self) -> u64 {
        self.len
    }

    /// Flushes the writer and reopens the file for reading.
    fn reopen(&mut self) -> io::Result<File> {
        if let Some(mut writer) = self.writer.take() {
            writer.flush()?;
        }
        File::open(&self.path)
    }
}

impl Drop for SpillFile {
    fn drop(&mut self) {
        self.writer = None;
        let _ = fs::remove_file(&self.path);
    }
}

struct AvcConfig {
    sps: Vec<u8>,
    pps: Vec<u8>,
    width: u32,
    height: u32,
}

pub(super) struct Mp4Builder {
    spill: SpillFile,
    video: Option<VideoTrack>,
    audio: Option<AudioTrack>,
    avc: Option<AvcConfig>,
    /// Raw timestamp of each track's first sample. The edit lists delay the
    /// tracks that start later than the earliest one, which is what keeps lip sync
    /// intact when the audio and video PES timestamps disagree.
    video_base: Option<i64>,
    audio_base: Option<i64>,
}

impl Mp4Builder {
    pub(super) fn new() -> Result<Self, RemuxError> {
        Ok(Self {
            spill: SpillFile::create()?,
            video: None,
            audio: None,
            avc: None,
            video_base: None,
            audio_base: None,
        })
    }

    pub(super) fn set_avc_config(&mut self, sps: &[u8], pps: &[u8]) {
        if self.avc.is_some() {
            return;
        }
        // mpv, VLC and browsers take the real geometry from the SPS in `avcC`; the
        // sample entry only needs something plausible.
        let (width, height) = parse_sps_dimensions(sps).unwrap_or((1920, 1080));
        self.avc = Some(AvcConfig {
            sps: sps.to_vec(),
            pps: pps.to_vec(),
            width,
            height,
        });
    }

    pub(super) fn write_video(
        &mut self,
        sample: &[u8],
        pts: i64,
        dts: i64,
        key: bool,
        base_ticks: i64,
    ) -> io::Result<()> {
        let offset = self.spill.write(sample)?;
        self.video
            .get_or_insert_default()
            .base_ticks
            .get_or_insert(base_ticks);
        let track = self.video.as_mut().expect("just inserted");
        track.sizes.push(sample.len() as u32);
        track.spill_offsets.push(offset);
        track.composition_offsets.push((pts - dts) as i32);
        if let Some(previous) = track.last_dts {
            let delta = (dts - previous).clamp(1, i64::from(u32::MAX)) as u32;
            if let Some(last) = track.durations.last_mut() {
                *last = delta;
            }
            track.last_duration = delta;
        } else {
            track.last_duration = DEFAULT_FRAME_DURATION as u32;
        }
        track.durations.push(track.last_duration);
        track.last_dts = Some(dts);
        if key {
            track.sync_samples.push(track.sizes.len() as u32);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn write_audio(
        &mut self,
        frame: &[u8],
        header_len: usize,
        pts: i64,
        duration: u32,
        base_ticks: i64,
        rate: u32,
        channels: u16,
        asc: [u8; 2],
    ) -> io::Result<()> {
        let _ = pts;
        if header_len >= frame.len() {
            return Ok(());
        }
        let offset = self.spill.write(&frame[header_len..])?;
        self.audio.get_or_insert_with(|| AudioTrack {
            rate,
            channels,
            asc,
            ..AudioTrack::default()
        });
        let track = self.audio.as_mut().expect("just inserted");
        track.base_ticks.get_or_insert(base_ticks);
        track.sizes.push((frame.len() - header_len) as u32);
        track.durations.push(duration);
        track.spill_offsets.push(offset);
        Ok(())
    }

    pub(super) fn finish<W: Write>(mut self, out: W) -> Result<RemuxStats, RemuxError> {
        let video = self.video.as_mut().ok_or(RemuxError::NoVideo)?;
        if video.sizes.is_empty() {
            return Err(RemuxError::NoVideo);
        }
        // The last sample's duration was never fixed up by a successor.
        if let Some(last) = video.durations.last_mut() {
            *last = video.last_duration;
        }
        let video_duration = video.last_dts.map_or(0, |dts| {
            (dts + i64::from(video.last_duration)).max(0) as u64
        });
        let stats = RemuxStats {
            video_frames: video.sizes.len() as u64,
            audio_frames: self
                .audio
                .as_ref()
                .map_or(0, |track| track.sizes.len() as u64),
            duration_secs: video_duration as f64 / f64::from(VIDEO_TIMESCALE),
        };
        if self.avc.is_none() {
            return Err(RemuxError::Mux(
                "no SPS/PPS arrived before the first video frame".to_owned(),
            ));
        }

        let ftyp = build_ftyp();
        let mdat_len = self.spill.len();
        let mdat_header = mdat_header_len(mdat_len);
        // The chunk offsets inside `moov` depend on its own size, so lay it out once
        // to measure it and then again with the real origin. Box sizes do not depend
        // on the offset values (stco and co64 are fixed width).
        let probe = self.build_moov(0, mdat_len)?;
        let mdat_start = ftyp.len() as u64 + probe.len() as u64 + mdat_header;
        let moov = self.build_moov(mdat_start, mdat_len)?;
        debug_assert_eq!(moov.len(), probe.len());

        let mut out = out;
        out.write_all(&ftyp)?;
        out.write_all(&moov)?;
        write_mdat_header(&mut out, mdat_len, mdat_header)?;
        let mut payload = self.spill.reopen()?;
        io::copy(&mut payload, &mut out)?;
        out.flush()?;
        Ok(stats)
    }

    fn build_moov(&self, mdat_start: u64, mdat_len: u64) -> Result<Vec<u8>, RemuxError> {
        let video = self.video.as_ref().ok_or(RemuxError::NoVideo)?;
        let avc = self
            .avc
            .as_ref()
            .ok_or_else(|| RemuxError::Mux("missing H.264 configuration".to_owned()))?;

        let video_media = video.last_dts.map_or(0, |dts| {
            (dts + i64::from(video.last_duration)).max(0) as u64
        });
        let video_movie = scale_to_movie(video_media, VIDEO_TIMESCALE);

        let audio_media = self.audio.as_ref().map_or(0, |track| {
            scale_to_movie(track.media_duration(), track.rate.max(1))
        });
        // Edit lists delay whichever track starts later, so the audio and video
        // keep the offset their PES timestamps gave them.
        let origin = match (self.video_base, self.audio_base) {
            (Some(video), Some(audio)) => video.min(audio),
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => 0,
        };
        let video_delay = scale_to_movie(track_delay(video.base_ticks, origin), VIDEO_TIMESCALE);
        let audio_delay = self.audio.as_ref().map_or(0, |track| {
            scale_to_movie(track_delay(track.base_ticks, origin), VIDEO_TIMESCALE)
        });

        let movie_duration = (video_movie + video_delay).max(audio_media + audio_delay);
        let next_track_id = if self.audio.is_some() { 3 } else { 2 };
        let wide = mdat_len.saturating_add(1 << 26) > u64::from(u32::MAX);

        let mut moov = Buf::new();
        moov.boxed(b"moov", |moov| {
            moov.full(b"mvhd", 0, 0, |mvhd| {
                mvhd.b32(0); // creation time
                mvhd.b32(0); // modification time
                mvhd.b32(MOVIE_TIMESCALE);
                mvhd.b32(movie_duration);
                mvhd.b32(0x0001_0000); // rate 1.0
                mvhd.b16(0x0100); // volume 1.0
                mvhd.zeros(2);
                mvhd.zeros(8);
                write_matrix(mvhd);
                mvhd.zeros(24); // pre_defined
                mvhd.b32(next_track_id);
            });

            write_video_trak(moov, video, avc, mdat_start, wide, video_movie, video_delay);
            if let Some(audio) = self.audio.as_ref() {
                write_audio_trak(moov, audio, mdat_start, wide, audio_media, audio_delay);
            }
        });
        Ok(moov.0)
    }
}

/// Delay of one track relative to the earliest track, in 90 kHz ticks.
fn track_delay(base: Option<i64>, origin: i64) -> u64 {
    let mut delay = base.unwrap_or(origin) - origin;
    // A clock wrap between the two streams' first samples must not look like a
    // 26-hour edit.
    if delay > CLOCK_WRAP / 2 {
        delay -= CLOCK_WRAP;
    } else if delay < -CLOCK_WRAP / 2 {
        delay += CLOCK_WRAP;
    }
    delay.max(0) as u64
}

fn scale_to_movie(value: u64, timescale: u32) -> u32 {
    ((u128::from(value) * u128::from(MOVIE_TIMESCALE)) / u128::from(timescale.max(1))) as u32
}

fn mdat_header_len(mdat_len: u64) -> u64 {
    // A box's 32-bit size field cannot describe 4 GiB or more; such a box switches
    // to the 64-bit `largesize` form with a size field of 1.
    if mdat_len + 8 > u64::from(u32::MAX) {
        16
    } else {
        8
    }
}

/// Writes `mdat`'s header; the payload is copied afterwards.
fn write_mdat_header<W: Write>(out: &mut W, mdat_len: u64, header_len: u64) -> io::Result<()> {
    if header_len == 16 {
        out.write_all(&1u32.to_be_bytes())?;
        out.write_all(b"mdat")?;
        out.write_all(&(mdat_len + 16).to_be_bytes())
    } else {
        out.write_all(&((mdat_len + 8) as u32).to_be_bytes())?;
        out.write_all(b"mdat")
    }
}

fn build_ftyp() -> Vec<u8> {
    let mut ftyp = Buf::new();
    ftyp.boxed(b"ftyp", |ftyp| {
        ftyp.raw(b"isom");
        ftyp.b32(512);
        for brand in [b"isom", b"iso2", b"avc1", b"mp41"] {
            ftyp.raw(brand);
        }
    });
    ftyp.0
}

fn write_matrix(buf: &mut Buf) {
    const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];
    for value in MATRIX {
        buf.b32(value);
    }
}

/// An empty edit delays a track so the movie keeps the original A/V offset. Without
/// it every track would be pulled to zero and lip sync would drift by however much
/// the audio PES happened to start away from the video one.
fn write_elst(buf: &mut Buf, delay: u32, media_duration: u32) {
    if delay == 0 {
        return;
    }
    buf.boxed(b"edts", |edts| {
        edts.full(b"elst", 0, 0, |elst| {
            elst.b32(2);
            elst.b32(delay);
            elst.b32(u32::MAX); // media_time -1: an empty edit
            elst.b16(1);
            elst.b16(0);
            elst.b32(media_duration);
            elst.b32(0); // media_time 0
            elst.b16(1);
            elst.b16(0);
        });
    });
}

fn write_video_trak(
    moov: &mut Buf,
    track: &VideoTrack,
    avc: &AvcConfig,
    mdat_start: u64,
    wide: bool,
    movie_duration: u32,
    delay: u32,
) {
    let media_duration = track
        .durations
        .iter()
        .map(|&duration| u64::from(duration))
        .sum::<u64>();
    let track_id = 1;

    moov.boxed(b"trak", |trak| {
        trak.full(b"tkhd", 0, 0x0000_0003, |tkhd| {
            tkhd.b32(0); // creation
            tkhd.b32(0); // modification
            tkhd.b32(track_id);
            tkhd.b32(0); // reserved
            tkhd.b32(movie_duration + delay);
            tkhd.zeros(8);
            tkhd.b16(0); // layer
            tkhd.b16(0); // alternate group
            tkhd.b16(0); // volume
            tkhd.b16(0); // reserved
            write_matrix(tkhd);
            tkhd.b32(avc.width << 16);
            tkhd.b32(avc.height << 16);
        });
        write_elst(trak, delay, movie_duration);

        trak.boxed(b"mdia", |mdia| {
            mdia.full(b"mdhd", 0, 0, |mdhd| {
                mdhd.b32(0);
                mdhd.b32(0);
                mdhd.b32(VIDEO_TIMESCALE);
                mdhd.b32(media_duration.min(u64::from(u32::MAX)) as u32);
                mdhd.b16(0x55C4); // language "und"
                mdhd.b16(0);
            });
            write_hdlr(mdia, b"vide", "VideoHandler");
            mdia.boxed(b"minf", |minf| {
                minf.full(b"vmhd", 0, 1, |vmhd| {
                    vmhd.b16(0); // graphics mode
                    vmhd.zeros(6); // opcolor
                });
                write_dinf(minf);
                minf.boxed(b"stbl", |stbl| {
                    write_video_stsd(stbl, avc);
                    write_stts(stbl, &track.durations);
                    if track.composition_offsets.iter().any(|&offset| offset != 0) {
                        write_ctts(stbl, &track.composition_offsets);
                    }
                    if track.sync_samples.len() != track.sizes.len() {
                        stbl.full(b"stss", 0, 0, |stss| {
                            stss.b32(track.sync_samples.len() as u32);
                            for &sample in &track.sync_samples {
                                stss.b32(sample);
                            }
                        });
                    }
                    write_stsc(stbl);
                    write_stsz(stbl, &track.sizes);
                    write_stco(stbl, &track.spill_offsets, mdat_start, wide);
                });
            });
        });
    });
}

fn write_audio_trak(
    moov: &mut Buf,
    track: &AudioTrack,
    mdat_start: u64,
    wide: bool,
    movie_duration: u32,
    delay: u32,
) {
    let rate = track.rate.max(1);
    let media_duration = track.media_duration();
    let track_id = 2;

    moov.boxed(b"trak", |trak| {
        trak.full(b"tkhd", 0, 0x0000_0003, |tkhd| {
            tkhd.b32(0);
            tkhd.b32(0);
            tkhd.b32(track_id);
            tkhd.b32(0);
            tkhd.b32(movie_duration + delay);
            tkhd.zeros(8);
            tkhd.b16(0); // layer
            tkhd.b16(1); // alternate group
            tkhd.b16(0x0100); // volume
            tkhd.b16(0);
            write_matrix(tkhd);
            tkhd.b32(0);
            tkhd.b32(0);
        });
        write_elst(trak, delay, movie_duration);

        trak.boxed(b"mdia", |mdia| {
            mdia.full(b"mdhd", 0, 0, |mdhd| {
                mdhd.b32(0);
                mdhd.b32(0);
                mdhd.b32(rate);
                mdhd.b32(media_duration.min(u64::from(u32::MAX)) as u32);
                mdhd.b16(0x55C4); // language "und"
                mdhd.b16(0);
            });
            write_hdlr(mdia, b"soun", "SoundHandler");
            mdia.boxed(b"minf", |minf| {
                minf.full(b"smhd", 0, 0, |smhd| {
                    smhd.b16(0); // balance
                    smhd.b16(0); // reserved
                });
                write_dinf(minf);
                minf.boxed(b"stbl", |stbl| {
                    write_audio_stsd(stbl, track);
                    write_stts(stbl, &track.durations);
                    write_stsc(stbl);
                    write_stsz(stbl, &track.sizes);
                    write_stco(stbl, &track.spill_offsets, mdat_start, wide);
                });
            });
        });
    });
}

fn write_hdlr(parent: &mut Buf, handler: &[u8; 4], name: &str) {
    parent.full(b"hdlr", 0, 0, |hdlr| {
        hdlr.b32(0); // pre_defined
        hdlr.raw(handler);
        hdlr.zeros(12); // reserved
        hdlr.raw(name.as_bytes());
        hdlr.b8(0);
    });
}

fn write_dinf(parent: &mut Buf) {
    parent.boxed(b"dinf", |dinf| {
        dinf.full(b"dref", 0, 0, |dref| {
            dref.b32(1);
            dref.full(b"url ", 0, 1, |_url| {});
        });
    });
}

fn write_video_stsd(parent: &mut Buf, avc: &AvcConfig) {
    parent.full(b"stsd", 0, 0, |stsd| {
        stsd.b32(1);
        stsd.boxed(b"avc1", |avc1| {
            avc1.zeros(6); // reserved
            avc1.b16(1); // data_reference_index
            avc1.b16(0); // pre_defined
            avc1.b16(0); // reserved
            avc1.zeros(12); // pre_defined
            avc1.b16(avc.width.min(u32::from(u16::MAX)) as u16);
            avc1.b16(avc.height.min(u32::from(u16::MAX)) as u16);
            avc1.b32(0x0048_0000); // 72 dpi
            avc1.b32(0x0048_0000);
            avc1.b32(0); // reserved
            avc1.b16(1); // frame_count
            avc1.zeros(32); // compressorname
            avc1.b16(0x0018); // depth
            avc1.b16(0xFFFF); // pre_defined = -1
            avc1.boxed(b"avcC", |avcc| {
                avcc.b8(1); // configurationVersion
                avcc.b8(avc.sps.get(1).copied().unwrap_or(0x42));
                avcc.b8(avc.sps.get(2).copied().unwrap_or(0));
                avcc.b8(avc.sps.get(3).copied().unwrap_or(0x1F));
                avcc.b8(0xFF); // 4-byte NAL lengths
                avcc.b8(0xE1); // one SPS
                avcc.b16(avc.sps.len() as u16);
                avcc.raw(&avc.sps);
                avcc.b8(1); // one PPS
                avcc.b16(avc.pps.len() as u16);
                avcc.raw(&avc.pps);
            });
        });
    });
}

fn write_audio_stsd(parent: &mut Buf, track: &AudioTrack) {
    parent.full(b"stsd", 0, 0, |stsd| {
        stsd.b32(1);
        stsd.boxed(b"mp4a", |mp4a| {
            mp4a.zeros(6); // reserved
            mp4a.b16(1); // data_reference_index
            mp4a.b16(0); // version
            mp4a.b16(0); // revision
            mp4a.b32(0); // vendor
            mp4a.b16(track.channels);
            mp4a.b16(16); // sample size
            mp4a.b16(0); // compression id
            mp4a.b16(0); // packet size
            mp4a.b32(track.rate.max(1) << 16); // 16.16 sample rate
            mp4a.full(b"esds", 0, 0, |esds| {
                // ES_Descriptor(3) -> DecoderConfigDescriptor(4) ->
                // DecoderSpecificInfo(5).
                let mut specific = Vec::new();
                descriptor(5, &track.asc, &mut specific);

                let mut config = Vec::new();
                config.extend_from_slice(&[0x40, 0x15, 0, 0, 0]); // AAC, audio stream
                config.extend_from_slice(&[0, 0, 0, 0]); // max bitrate
                config.extend_from_slice(&[0, 0, 0, 0]); // avg bitrate
                config.extend_from_slice(&specific);
                let mut config_descriptor = Vec::new();
                descriptor(4, &config, &mut config_descriptor);

                let mut es = Vec::new();
                es.extend_from_slice(&[0, 1, 0]); // ES_ID, no flags
                es.extend_from_slice(&config_descriptor);
                let mut es_descriptor = Vec::new();
                descriptor(3, &es, &mut es_descriptor);
                esds.raw(&es_descriptor);
            });
        });
    });
}

/// Appends an MPEG-4 descriptor (tag, variable length, payload).
fn descriptor(tag: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(tag);
    let mut length = payload.len();
    let mut bytes = [0u8; 4];
    let mut count = 0;
    // 7 bits per byte, continuation bit on all but the last.
    loop {
        bytes[count] = (length & 0x7F) as u8;
        length >>= 7;
        count += 1;
        if length == 0 {
            break;
        }
    }
    for index in (0..count).rev() {
        let mut byte = bytes[index];
        if index != 0 {
            byte |= 0x80;
        }
        out.push(byte);
    }
    out.extend_from_slice(payload);
}

fn write_stts(parent: &mut Buf, durations: &[u32]) {
    parent.full(b"stts", 0, 0, |stts| {
        let runs = run_length_u32(durations);
        stts.b32(runs.len() as u32);
        for (count, delta) in runs {
            stts.b32(count);
            stts.b32(delta);
        }
    });
}

fn write_ctts(parent: &mut Buf, offsets: &[i32]) {
    let version = u8::from(offsets.iter().any(|&offset| offset < 0));
    parent.full(b"ctts", version, 0, |ctts| {
        let runs = run_length_i32(offsets);
        ctts.b32(runs.len() as u32);
        for (count, offset) in runs {
            ctts.b32(count);
            ctts.b32(offset as u32);
        }
    });
}

fn write_stsc(parent: &mut Buf) {
    parent.full(b"stsc", 0, 0, |stsc| {
        stsc.b32(1);
        stsc.b32(1); // first_chunk
        stsc.b32(1); // samples_per_chunk
        stsc.b32(1); // sample_description_index
    });
}

fn write_stsz(parent: &mut Buf, sizes: &[u32]) {
    parent.full(b"stsz", 0, 0, |stsz| {
        stsz.b32(0); // sample_size: variable
        stsz.b32(sizes.len() as u32);
        for &size in sizes {
            stsz.b32(size);
        }
    });
}

fn write_stco(parent: &mut Buf, spill_offsets: &[u64], mdat_start: u64, wide: bool) {
    // Every sample is its own chunk, so the offset table is simply the payload's
    // position in the file; `stsc` stays a single entry.
    if wide {
        parent.full(b"co64", 0, 0, |co64| {
            co64.b32(spill_offsets.len() as u32);
            for &offset in spill_offsets {
                co64.b64(mdat_start + offset);
            }
        });
    } else {
        parent.full(b"stco", 0, 0, |stco| {
            stco.b32(spill_offsets.len() as u32);
            for &offset in spill_offsets {
                stco.b32((mdat_start + offset) as u32);
            }
        });
    }
}

fn run_length_u32(values: &[u32]) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for &value in values {
        match runs.last_mut() {
            Some((count, last)) if *last == value => *count += 1,
            _ => runs.push((1, value)),
        }
    }
    runs
}

fn run_length_i32(values: &[i32]) -> Vec<(u32, i32)> {
    let mut runs: Vec<(u32, i32)> = Vec::new();
    for &value in values {
        match runs.last_mut() {
            Some((count, last)) if *last == value => *count += 1,
            _ => runs.push((1, value)),
        }
    }
    runs
}

/// A tiny big-endian box builder: writing ISO-BMFF by hand is mostly length
/// bookkeeping, and every box here is far below the 32-bit size limit.
#[derive(Default)]
struct Buf(Vec<u8>);

impl Buf {
    fn new() -> Self {
        Self(Vec::new())
    }

    fn b8(&mut self, value: u8) {
        self.0.push(value);
    }

    fn b16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }

    fn b24(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_be_bytes()[1..]);
    }

    fn b32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }

    fn b64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }

    fn raw(&mut self, value: &[u8]) {
        self.0.extend_from_slice(value);
    }

    fn zeros(&mut self, count: usize) {
        self.0.resize(self.0.len() + count, 0);
    }

    fn boxed(&mut self, kind: &[u8; 4], body: impl FnOnce(&mut Buf)) {
        let mut child = Buf::new();
        body(&mut child);
        self.b32(8 + child.0.len() as u32);
        self.raw(kind);
        self.raw(&child.0);
    }

    fn full(&mut self, kind: &[u8; 4], version: u8, flags: u32, body: impl FnOnce(&mut Buf)) {
        self.boxed(kind, |child| {
            child.b8(version);
            child.b24(flags & 0x00FF_FFFF);
            body(child);
        });
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
