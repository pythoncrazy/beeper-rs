//! The audio pipeline of a 1:1 call: the microphone, the codec, and the speaker.
//!
//! A call carries audio as encoded frames over the WebRTC peer connection. This module is the
//! pipeline that ties the two ends together: it captures the microphone, encodes each frame with the
//! call's codec, and writes it to the local audio track; on the other end it reads the remote
//! track, depacketizes and decodes each frame, and queues the PCM for the speaker.
//!
//! The codec is a trait so the pipeline runs with the real Opus codec (the `opus` feature, which
//! needs libopus) or with the [`SilentCodec`] stub — a fixed marker in, silence out — which is what
//! the headless tests and the demo build use, so the whole path (capture, packetization, RTP,
//! depacketization, playback) runs end to end without a real codec.

use bytes::Bytes;
use rtc::media::io::sample_builder::SampleBuilder;
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::rtp::codec::opus::OpusPacket;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind,
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::rtp_transceiver::RtpSender;

/// The frame length of the call's audio: 20 ms at 48 kHz, the Opus default. The microphone is
/// captured at 48 kHz and framed into 20 ms packets, like `getUserMedia` and the browser.
pub const FRAME_SAMPLES: usize = 960;
/// The frame duration of a 20 ms frame, for the RTP timestamp.
pub const FRAME_DURATION: Duration = Duration::from_millis(20);

/// Whether the call's microphone is muted. A 1:1 call has a single microphone, so a process-wide flag
/// is enough; it is reset when a call's audio starts, so each call begins unmuted.
static MUTED: AtomicBool = AtomicBool::new(false);

/// Mute or unmute the call's microphone. While muted, the audio loop sends a frame of silence instead of
/// the microphone's frames, so the peer hears silence but the RTP stream keeps flowing — the peer's
/// receive is unblocked by each send, as it is by a real frame.
pub fn set_muted(muted: bool) {
    MUTED.store(muted, Ordering::Relaxed);
}

/// Whether the call's microphone is muted.
pub fn is_muted() -> bool {
    MUTED.load(Ordering::Relaxed)
}

/// The audio codec of a call: it encodes one frame of raw PCM into the codec's bitstream, and
/// decodes one bitstream frame back into raw PCM. The pipeline holds a boxed codec.
pub trait Codec: Send {
    /// The MIME type of the codec, as it is negotiated in the SDP (e.g. `audio/opus`).
    fn mime_type(&self) -> &'static str;

    /// The clock rate the codec works at, in Hertz. The call's audio is 48 kHz.
    fn clock_rate(&self) -> u32;

    /// Encode one frame of mono PCM into the codec's bitstream.
    fn encode(&mut self, pcm: &[f32]) -> Result<Vec<u8>, String>;

    /// Decode one bitstream frame into mono PCM.
    fn decode(&mut self, frame: &[u8]) -> Result<Vec<f32>, String>;
}

/// The microphone's source: it provides the next frame of mono PCM samples at the call's clock rate.
/// The UI implements it over the rodio microphone; the headless tests use a mock. `None` means the
/// microphone is exhausted, which ends the call's audio loop.
pub trait MicSource: Send {
    /// The next frame of mono PCM samples, at the call's clock rate (48 kHz, [`FRAME_SAMPLES`] samples),
    /// or `None` when the microphone is exhausted.
    fn next_frame(&mut self) -> Result<Option<Vec<f32>>, String>;
}

/// The speaker's sink: it plays one frame of mono PCM samples at the call's clock rate. The UI
/// implements it over the rodio speaker; the headless tests use a mock.
pub trait SpeakerSink: Send {
    /// Play one frame of mono PCM samples.
    fn play(&mut self, frame: &[f32]) -> Result<(), String>;
}

/// The silent codec: a stub for the headless tests and the demo build. It encodes each frame to a
/// fixed marker that names the frame's length, and decodes any frame back to silence of that length.
/// The whole pipeline runs end to end with it — capture, packetization, RTP, depacketization,
/// playback — without a real codec, so the tests exercise the path the Opus codec uses. The
/// production codec is Opus; see the `opus` feature (it needs libopus).
pub struct SilentCodec;

impl Codec for SilentCodec {
    fn mime_type(&self) -> &'static str {
        // Negotiate as Opus, so the SDP is standard and the peer's Opus depacketizer accepts the frames.
        "audio/opus"
    }

    fn clock_rate(&self) -> u32 {
        48_000
    }

    fn encode(&mut self, pcm: &[f32]) -> Result<Vec<u8>, String> {
        // A fixed marker that names the frame's length, so a round trip returns the original length.
        let mut out = b"BEEPER-RS-SILENT".to_vec();
        out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        Ok(out)
    }

    fn decode(&mut self, frame: &[u8]) -> Result<Vec<f32>, String> {
        // Read the length the marker names and return that many samples of silence.
        const MARKER: &[u8] = b"BEEPER-RS-SILENT";
        if frame.len() < MARKER.len() + 4 || &frame[..MARKER.len()] != MARKER {
            return Err("The frame is not a silent frame".to_string());
        }
        let len =
            u32::from_le_bytes([frame[MARKER.len()], frame[MARKER.len() + 1], frame[MARKER.len() + 2], frame[MARKER.len() + 3]]) as usize;
        Ok(vec![0.0; len])
    }
}

/// The Opus audio codec: the standard codec of a WebRTC call, wideband at 48 kHz. The `opus` crate
/// wraps libopus, which it builds from source, so no system opus is needed. It is behind the `opus`
/// feature, which is on by default, so the default build carries a real call codec.
#[cfg(feature = "opus")]
pub struct OpusCodec {
    encoder: opus::Encoder,
    decoder: opus::Decoder,
}

#[cfg(feature = "opus")]
impl OpusCodec {
    /// A codec at the Opus standard rate, 48 kHz, mono, for VoIP. The SDP represents Opus as stereo —
    /// the way the browser and the media engine do — while the PCM is mono, which Opus carries either
    /// way.
    pub fn new() -> Result<Self, String> {
        let encoder = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip).map_err(|e| e.to_string())?;
        let decoder = opus::Decoder::new(48_000, opus::Channels::Mono).map_err(|e| e.to_string())?;
        Ok(Self { encoder, decoder })
    }
}

#[cfg(feature = "opus")]
impl Codec for OpusCodec {
    fn mime_type(&self) -> &'static str {
        "audio/opus"
    }

    fn clock_rate(&self) -> u32 {
        48_000
    }

    fn encode(&mut self, pcm: &[f32]) -> Result<Vec<u8>, String> {
        // A 20 ms mono frame encodes to at most a couple of hundred bytes; 4000 is a generous capacity.
        self.encoder.encode_vec_float(pcm, 4000).map_err(|e| e.to_string())
    }

    fn decode(&mut self, frame: &[u8]) -> Result<Vec<f32>, String> {
        // The longest Opus frame is 60 ms (2880 samples at 48 kHz); allocate for it and truncate to
        // the decoded length.
        let mut out = vec![0.0; 5760];
        let n = self.decoder.decode_float(frame, &mut out, false).map_err(|e| e.to_string())?;
        out.truncate(n);
        Ok(out)
    }
}

/// Split a stream of mono PCM samples into frames of [`FRAME_SAMPLES`] samples, the last one padded
/// with silence. The microphone is captured as a stream and framed into 20 ms packets.
pub fn chunk(pcm: &[f32]) -> Vec<Vec<f32>> {
    if pcm.is_empty() {
        return Vec::new();
    }
    pcm.chunks(FRAME_SAMPLES)
        .map(|frame| {
            if frame.len() == FRAME_SAMPLES {
                frame.to_vec()
            } else {
                // The last frame is padded with silence to a full frame, like the Opus encoder.
                let mut padded = frame.to_vec();
                padded.resize(FRAME_SAMPLES, 0.0);
                padded
            }
        })
        .collect()
}

/// A random-enough SSRC for the local audio track, without a `rand` dependency: the nanoseconds of
/// the clock, mixed with a per-process counter. Two devices on a call pick different values with
/// overwhelming probability.
fn next_ssrc() -> u32 {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    seed ^ COUNTER.fetch_add(1, Ordering::Relaxed).wrapping_mul(2654435761)
}

/// The audio pipeline of a call: the local track that carries the microphone, the codec, and the
/// decoded frames waiting to be played. The caller feeds it PCM from the microphone with
/// [`AudioPipeline::send`] and drains the decoded frames with [`AudioPipeline::take_decoded`].
pub struct AudioPipeline {
    /// The track is shared: the sender the peer connection holds and the sample writer both use it.
    track: Arc<TrackLocalStaticSample>,
    codec: Box<dyn Codec>,
    ssrc: u32,
    /// The sample builder of the remote track: it reassembles the RTP packets into frames.
    builder: SampleBuilder<OpusPacket>,
    /// The decoded frames from the remote track, waiting to be played.
    decoded: Vec<Vec<f32>>,
}

impl AudioPipeline {
    /// A pipeline with the given codec. The track is built with the codec's MIME type and clock rate
    /// and a random SSRC, so the offer carries an audio m-line the peer can answer.
    pub fn new(codec: Box<dyn Codec>) -> Self {
        let ssrc = next_ssrc();
        let track = TrackLocalStaticSample::new(
            Instant::now(),
            MediaStreamTrack::new(
                "beeper-rs-call".to_owned(),
                format!("beeper-rs-call-{ssrc}"),
                "Beeper Call Microphone".to_owned(),
                RtpCodecKind::Audio,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                    codec: RTCRtpCodec {
                        mime_type: codec.mime_type().to_owned(),
                        clock_rate: codec.clock_rate(),
                        // The SDP represents Opus as stereo, the way the browser and the media engine do; the
                        // captured PCM is mono and the codec carries it either way.
                        channels: 2,
                        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
                        rtcp_feedback: vec![],
                    },
                    ..Default::default()
                }],
            ),
        )
        .expect("a track for a known codec");
        Self { track: Arc::new(track), codec, ssrc, builder: SampleBuilder::new(100, OpusPacket, 48_000), decoded: Vec::new() }
    }

    /// The SSRC of the local track, which the packets carry.
    pub fn ssrc(&self) -> u32 {
        self.ssrc
    }

    /// The local track as a shareable handle, for the peer connection to carry. The peer connection holds
    /// the same track the pipeline writes its samples to, so the offer carries the audio m-line.
    pub fn local_track(&self) -> Arc<dyn TrackLocal> {
        Arc::clone(&self.track) as Arc<dyn TrackLocal>
    }

    /// Encode one frame of mono PCM and write it to the track, so the peer hears it. The payload type
    /// is the one negotiated for the local codec.
    pub async fn send(&mut self, pcm: &[f32], payload_type: u8) -> Result<(), String> {
        let frame = self.codec.encode(pcm)?;
        self.track
            .sample_writer(self.ssrc, payload_type)
            .write_sample(&Sample { data: Bytes::from(frame), duration: FRAME_DURATION, ..Sample::new(Instant::now()) })
            .await
            .map_err(|e| format!("Could not send the audio frame: {e}"))
    }

    /// Read the next event off the remote track and, when it is an RTP packet, reassemble and decode
    /// the frame into the queue for the speaker. Returns false when the track has ended.
    pub async fn recv(&mut self, track: &dyn TrackRemote) -> Result<bool, String> {
        let now = Instant::now();
        match track.poll().await {
            Some(TrackRemoteEvent::OnRtpPacket(packet)) => {
                self.builder.push(now, packet);
                // The builder may hold several packets of one frame; pop every complete sample.
                while let Some(sample) = self.builder.pop(now) {
                    let pcm = self.codec.decode(&sample.data)?;
                    self.decoded.push(pcm);
                }
                Ok(true)
            }
            // RTCP feedback and any other event: nothing to decode, keep reading.
            Some(_) => Ok(true),
            None => Ok(false),
        }
    }

    /// Take the decoded frames waiting to be played, leaving the queue empty.
    pub fn take_decoded(&mut self) -> Vec<Vec<f32>> {
        std::mem::take(&mut self.decoded)
    }
}

/// Drive the audio of a call: capture the microphone's frames and send them to the peer, receive the
/// peer's frames and play them. The loop alternates send and receive: each send buffers an RTP packet
/// on the peer's track, which unblocks the peer's receive, so the two peers stay in step. It returns
/// when the microphone source is exhausted or the remote track ends.
///
/// This is a single-task loop. A full real-time audio engine with independent capture and playback
/// tasks would need the codec split into an encoder and a decoder, since [`Codec`] is shared and its
/// methods take `&mut self`.
pub async fn call_audio_loop(
    pipeline: &mut AudioPipeline, remote_track: &dyn TrackRemote, mic: &mut dyn MicSource, speaker: &mut dyn SpeakerSink, payload_type: u8,
) -> Result<(), String> {
    let silence = vec![0.0; FRAME_SAMPLES];
    loop {
        // Capture one frame from the microphone. It is read even while muted, so the microphone's buffer
        // stays drained and the first frame after unmute is fresh.
        let frame = match mic.next_frame()? {
            Some(frame) => frame,
            // The microphone is exhausted: the call's audio is over.
            None => return Ok(()),
        };
        // Send the frame to the peer, or a frame of silence while muted. Sending something each iteration
        // keeps the peer's receive unblocked, as a real frame does.
        let to_send: &[f32] = if is_muted() { &silence } else { &frame };
        pipeline.send(to_send, payload_type).await?;
        // Receive the peer's frames and play them.
        if !pipeline.recv(remote_track).await? {
            return Ok(());
        }
        for decoded in pipeline.take_decoded() {
            speaker.play(&decoded)?;
        }
    }
}

/// Resolve the payload type negotiated for the sender's codec. `write_sample` stamps it on every
/// packet, and the peer's depacketizer matches it against the negotiated codec.
pub async fn negotiated_payload_type(sender: &dyn RtpSender) -> Result<u8, String> {
    sender
        .get_parameters()
        .await
        .map_err(|e| format!("Could not read the sender's parameters: {e}"))?
        .rtp_parameters
        .codecs
        .first()
        .map(|codec: &RTCRtpCodecParameters| codec.payload_type)
        .ok_or_else(|| "The sender has no negotiated codec".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_peer::{CallPeer, CallPeerEvent};
    use std::sync::Arc;
    use webrtc::media_stream::track_remote::TrackRemote;
    use webrtc::peer_connection::RTCPeerConnectionState;

    /// A silent codec round trip: the encode names the frame's length, the decode returns that many
    /// samples of silence.
    #[test]
    fn a_silent_codec_round_trips() {
        let mut codec = SilentCodec;
        let frame = vec![0.25; FRAME_SAMPLES];
        let encoded = codec.encode(&frame).expect("encode");
        let decoded = codec.decode(&encoded).expect("decode");
        assert_eq!(decoded.len(), FRAME_SAMPLES, "the decode returns the frame's length");
        assert!(decoded.iter().all(|s| *s == 0.0), "the decode is silence");
    }

    /// An Opus frame round-trips: the encode produces a packet, the decode returns a full frame, and
    /// a 440 Hz tone survives the lossy codec. Three frames are encoded and decoded in order — the
    /// first let the codec's filter bank settle, so the last decoded frame is accurate.
    #[cfg(feature = "opus")]
    #[test]
    fn an_opus_frame_round_trips() {
        let mut codec = OpusCodec::new().expect("an Opus codec");
        let mut decoded = Vec::new();
        for k in 0..3 {
            let frame: Vec<f32> = (0..FRAME_SAMPLES)
                .map(|i| ((k * FRAME_SAMPLES + i) as f32 * 440.0 * 2.0 * std::f32::consts::PI / 48_000.0).sin() * 0.5)
                .collect();
            let encoded = codec.encode(&frame).expect("encode");
            assert!(!encoded.is_empty(), "the frame is encoded");
            decoded = codec.decode(&encoded).expect("decode");
        }
        assert_eq!(decoded.len(), FRAME_SAMPLES, "the decode returns a full frame");
        let rms = (decoded.iter().map(|s| s * s).sum::<f32>() / decoded.len() as f32).sqrt();
        assert!(rms > 0.1, "the tone survived the codec: rms {rms}");
    }

    /// A frame that is not a silent frame is refused, so a real Opus frame is never mistaken for one.
    #[test]
    fn a_non_silent_frame_is_refused() {
        let mut codec = SilentCodec;
        assert!(codec.decode(&[1, 2, 3]).is_err(), "a short frame is refused");
        assert!(codec.decode(b"not-a-silent-frame").is_err(), "a wrong marker is refused");
    }

    /// The mute flag toggles, and a call's audio begins unmuted. While muted the loop sends a frame of
    /// silence instead of the microphone's, so the peer hears silence but the stream keeps flowing.
    #[test]
    fn the_mute_flag_toggles() {
        set_muted(true);
        assert!(is_muted(), "the microphone is muted");
        set_muted(false);
        assert!(!is_muted(), "the microphone is unmuted");
    }

    /// The microphone stream is split into 20 ms frames, the last one padded with silence.
    #[test]
    fn frames_split_into_codec_frames() {
        assert!(chunk(&[]).is_empty(), "an empty stream has no frames");
        let frames = chunk(&vec![0.0; FRAME_SAMPLES]);
        assert_eq!(frames.len(), 1, "a full frame is one frame");
        assert_eq!(frames[0].len(), FRAME_SAMPLES);
        let frames = chunk(&vec![0.0; FRAME_SAMPLES * 2 + 10]);
        assert_eq!(frames.len(), 3, "two full frames and a padded one");
        assert_eq!(frames[2].len(), FRAME_SAMPLES, "the last frame is padded");
        assert!(frames[2][FRAME_SAMPLES - 10..].iter().all(|s| *s == 0.0), "the padding is silence");
    }

    /// The pipeline builds a track with the codec and attaches it to the peer connection, so the offer
    /// carries an audio m-line with the codec's MIME type.
    #[tokio::test]
    async fn the_pipeline_offers_an_audio_track() {
        let peer = CallPeer::with_ice_servers(Vec::new()).await.expect("a peer connection");
        let pipeline = AudioPipeline::new(Box::new(SilentCodec));
        let _sender = peer.add_track(pipeline.local_track()).await.expect("the track is attached");
        let offer = peer.start_offer().await.expect("an offer");
        assert!(offer.contains("m=audio"), "the offer carries an audio m-line: {offer}");
        assert!(offer.to_lowercase().contains("opus"), "the m-line names the Opus codec: {offer}");
        peer.close().await;
    }

    /// Two peers negotiate an audio call and exchange a silent sample over the loopback: the whole
    /// audio path — the track, the packetization, the RTP, the depacketization, and the codec — runs
    /// end to end without a real codec.
    #[tokio::test]
    async fn two_peers_exchange_an_audio_sample() {
        let mut a = CallPeer::with_ice_servers(Vec::new()).await.expect("peer A");
        let mut b = CallPeer::with_ice_servers(Vec::new()).await.expect("peer B");
        let mut pipeline_a = AudioPipeline::new(Box::new(SilentCodec));
        let mut pipeline_b = AudioPipeline::new(Box::new(SilentCodec));
        // Both peers attach their audio track, so the negotiation is symmetric and either can send.
        let sender_a = a.add_track(pipeline_a.local_track()).await.expect("A's track");
        let _sender_b = b.add_track(pipeline_b.local_track()).await.expect("B's track");
        let offer = a.start_offer().await.expect("A's offer");
        let answer = b.accept_offer(&offer).await.expect("B's answer");
        a.accept_answer(&answer).await.expect("A accepts B's answer");

        // Exchange the candidates until both peers are connected.
        let mut a_connected = false;
        let mut b_connected = false;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
        while !(a_connected && b_connected) {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            let wait = deadline - now;
            if let Ok(Some(ev)) = tokio::time::timeout(wait, a.events().recv()).await {
                match ev {
                    CallPeerEvent::Candidate(init) => b.add_remote_candidate(&init).await.expect("B adds A's candidate"),
                    CallPeerEvent::State(RTCPeerConnectionState::Connected) => a_connected = true,
                    _ => {}
                }
            }
            if let Ok(Some(ev)) = tokio::time::timeout(wait, b.events().recv()).await {
                match ev {
                    CallPeerEvent::Candidate(init) => a.add_remote_candidate(&init).await.expect("A adds B's candidate"),
                    CallPeerEvent::State(RTCPeerConnectionState::Connected) => b_connected = true,
                    _ => {}
                }
            }
        }
        assert!(a_connected, "peer A reached the connected state");
        assert!(b_connected, "peer B reached the connected state");

        // A's first frame opens B's remote track: on_track fires when the first RTP packet arrives, not
        // when the description is set. Send a frame, then read the track off B's event channel.
        let payload_a = negotiated_payload_type(sender_a.as_ref()).await.expect("A's payload type");
        pipeline_a.send(&[0.0; FRAME_SAMPLES], payload_a).await.expect("A sends the first frame");
        let mut b_track: Option<Arc<dyn TrackRemote>> = None;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while b_track.is_none() {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            match tokio::time::timeout(deadline - now, b.events().recv()).await {
                Ok(Some(CallPeerEvent::Track(track))) => b_track = Some(track),
                Ok(Some(_)) => continue,
                Ok(None) | Err(_) => break,
            }
        }
        let track = b_track.expect("B has a remote track");

        // A sends more frames; B receives and decodes them on the track. The first event may be the
        // track opening or RTCP, so keep reading until a frame is decoded.
        for _ in 0..3 {
            pipeline_a.send(&[0.0; FRAME_SAMPLES], payload_a).await.expect("A sends a frame");
        }
        let mut decoded = Vec::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while decoded.is_empty() {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            match tokio::time::timeout(deadline - now, pipeline_b.recv(track.as_ref())).await {
                Ok(Ok(true)) => decoded = pipeline_b.take_decoded(),
                Ok(Ok(false)) => break,
                Ok(Err(e)) => panic!("B failed to receive the frame: {e}"),
                Err(_) => break,
            }
        }
        assert!(!decoded.is_empty(), "B received and decoded a frame");
        assert_eq!(decoded[0].len(), FRAME_SAMPLES, "the frame is a full frame");

        a.close().await;
        b.close().await;
    }

    /// Read the next remote track off a peer's events, skipping the other events. Returns `None` when
    /// the track does not arrive in time.
    async fn read_track(peer: &mut CallPeer) -> Option<Arc<dyn TrackRemote>> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            let now = tokio::time::Instant::now();
            match tokio::time::timeout(deadline - now, peer.events().recv()).await {
                Ok(Some(CallPeerEvent::Track(track))) => return Some(track),
                Ok(Some(_)) => continue,
                Ok(None) | Err(_) => return None,
            }
        }
        None
    }

    /// Drain a pipeline's decoded queue, so the audio loop starts with an empty queue: the events that
    /// opened the remote track — the track-open event and the first RTP packet — are consumed here, so
    /// the loop's receives line up with the peer's subsequent packets. Reads events until the track goes
    /// quiet; it does not wait for a decoded sample, because the sample builder only pops a frame once a
    /// later packet confirms the boundary, and that packet only arrives once the peer's loop starts.
    async fn drain(pipeline: &mut AudioPipeline, track: &dyn TrackRemote) {
        while let Ok(Ok(true)) = tokio::time::timeout(std::time::Duration::from_millis(200), pipeline.recv(track)).await {
            // An event was read; keep going until the track goes quiet.
        }
        pipeline.take_decoded();
    }

    /// A mock microphone that provides a fixed number of frames of silence, then is exhausted.
    struct MockMic {
        left: usize,
    }

    impl MicSource for MockMic {
        fn next_frame(&mut self) -> Result<Option<Vec<f32>>, String> {
            if self.left == 0 {
                return Ok(None);
            }
            self.left -= 1;
            Ok(Some(vec![0.0; FRAME_SAMPLES]))
        }
    }

    /// A mock speaker that records the frames it plays.
    #[derive(Default)]
    struct MockSpeaker {
        played: Vec<Vec<f32>>,
    }

    impl SpeakerSink for MockSpeaker {
        fn play(&mut self, frame: &[f32]) -> Result<(), String> {
            self.played.push(frame.to_vec());
            Ok(())
        }
    }

    /// The audio loop exchanges the microphone's frames and plays the peer's frames: two peers on the
    /// loopback each run the loop with a mock microphone and speaker, and each plays the other's two
    /// frames. The first frame that opened each remote track is drained, so the loop plays exactly the
    /// microphone's frames.
    #[tokio::test]
    async fn the_audio_loop_exchanges_frames() {
        let mut a = CallPeer::with_ice_servers(Vec::new()).await.expect("peer A");
        let mut b = CallPeer::with_ice_servers(Vec::new()).await.expect("peer B");
        let mut pa = AudioPipeline::new(Box::new(SilentCodec));
        let mut pb = AudioPipeline::new(Box::new(SilentCodec));
        let sa = a.add_track(pa.local_track()).await.expect("A's track");
        let sb = b.add_track(pb.local_track()).await.expect("B's track");
        let offer = a.start_offer().await.expect("A's offer");
        let answer = b.accept_offer(&offer).await.expect("B's answer");
        a.accept_answer(&answer).await.expect("A accepts B's answer");

        // Exchange the candidates until both peers are connected.
        let mut a_connected = false;
        let mut b_connected = false;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
        while !(a_connected && b_connected) {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            let wait = deadline - now;
            if let Ok(Some(ev)) = tokio::time::timeout(wait, a.events().recv()).await {
                match ev {
                    CallPeerEvent::Candidate(init) => b.add_remote_candidate(&init).await.expect("B adds A's candidate"),
                    CallPeerEvent::State(RTCPeerConnectionState::Connected) => a_connected = true,
                    _ => {}
                }
            }
            if let Ok(Some(ev)) = tokio::time::timeout(wait, b.events().recv()).await {
                match ev {
                    CallPeerEvent::Candidate(init) => a.add_remote_candidate(&init).await.expect("A adds B's candidate"),
                    CallPeerEvent::State(RTCPeerConnectionState::Connected) => b_connected = true,
                    _ => {}
                }
            }
        }
        assert!(a_connected && b_connected, "both peers are connected");

        // A first frame opens B's remote track and a first frame from B opens A's. Read both tracks,
        // then drain the queued frames so the loops start with empty queues.
        let payload_a = negotiated_payload_type(sa.as_ref()).await.expect("A's payload type");
        let payload_b = negotiated_payload_type(sb.as_ref()).await.expect("B's payload type");
        pa.send(&[0.0; FRAME_SAMPLES], payload_a).await.expect("A sends the first frame");
        pb.send(&[0.0; FRAME_SAMPLES], payload_b).await.expect("B sends the first frame");
        let a_track = read_track(&mut a).await.expect("A's remote track");
        let b_track = read_track(&mut b).await.expect("B's remote track");
        drain(&mut pa, a_track.as_ref()).await;
        drain(&mut pb, b_track.as_ref()).await;

        // Each peer runs the loop with a mock microphone of two frames and a mock speaker.
        let mut mic_a = MockMic { left: 2 };
        let mut mic_b = MockMic { left: 2 };
        let mut spk_a = MockSpeaker::default();
        let mut spk_b = MockSpeaker::default();
        let (ra, rb) = tokio::join!(
            call_audio_loop(&mut pa, a_track.as_ref(), &mut mic_a, &mut spk_a, payload_a),
            call_audio_loop(&mut pb, b_track.as_ref(), &mut mic_b, &mut spk_b, payload_b),
        );
        ra.unwrap_or_else(|e| panic!("A's loop failed: {e}"));
        rb.unwrap_or_else(|e| panic!("B's loop failed: {e}"));

        // Each peer played the other's two frames.
        assert_eq!(spk_a.played.len(), 2, "A played B's two frames");
        assert_eq!(spk_b.played.len(), 2, "B played A's two frames");
        assert!(spk_a.played.iter().all(|f| f.len() == FRAME_SAMPLES), "A's frames are full frames");
        assert!(spk_b.played.iter().all(|f| f.len() == FRAME_SAMPLES), "B's frames are full frames");

        a.close().await;
        b.close().await;
    }
}
