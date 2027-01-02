//! The 1:1 call session: the state machine, the peer connection, and the signalling transport tied together.
//!
//! The session is the source of truth for a call. It applies the signalling messages to the state machine,
//! drives the peer connection — the SDP exchange, the ICE candidates, the connection — and sends the signals
//! through a sink. The sync loop forwards the signalling that arrives for the call to the session, which acts
//! on it. A 1:1 call has a single session, held in the registry below.
//!
//! The media path is webrtc-rs (Apache-2.0). See the note in [`crate::call`] about a future move to Element's
//! `matrix-rust-rtc` for Beeper Desktop interop.

use crate::call::{Call, Candidate, End, Signal, State};
#[cfg(feature = "opus")]
use crate::call_audio::OpusCodec;
use crate::call_audio::{call_audio_loop, negotiated_payload_type, set_muted, AudioPipeline, Codec, MicSource, SpeakerSink};
use crate::call_peer::{CallPeer, CallPeerEvent};
use crate::call_signal;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::Mutex;
use webrtc::media_stream::track_remote::TrackRemote;
use webrtc::peer_connection::{RTCIceCandidateInit, RTCPeerConnectionState};
use webrtc::rtp_transceiver::RtpSender;

/// The sink a call session sends its signalling through. The production sink sends the signals as to-device
/// events over the homeserver connection; a test sink records them.
#[async_trait::async_trait]
pub trait SignalSink: Send {
    /// Send `signal` to the peer.
    async fn send(&mut self, signal: Signal) -> Result<(), String>;
}

/// The sink that sends the signalling as to-device events over the homeserver connection.
pub struct MatrixSink {
    client: matrix_sdk::Client,
    peer: String,
}

impl MatrixSink {
    /// A sink that sends to `peer` over `client`.
    pub fn new(client: matrix_sdk::Client, peer: String) -> Self {
        Self { client, peer }
    }
}

#[async_trait::async_trait]
impl SignalSink for MatrixSink {
    async fn send(&mut self, signal: Signal) -> Result<(), String> {
        call_signal::send_signal(&self.client, &self.peer, &signal).await
    }
}

/// The default codec of a call: Opus when the `opus` feature is on (the default), the silent stub
/// otherwise. The silent stub is what the headless tests and the demo build use, so the whole pipeline
/// runs end to end without a real codec.
fn default_codec() -> Result<Box<dyn Codec>, String> {
    #[cfg(feature = "opus")]
    {
        Ok(Box::new(OpusCodec::new()?))
    }
    #[cfg(not(feature = "opus"))]
    {
        Ok(Box::new(crate::call_audio::SilentCodec))
    }
}

/// The audio of a call, handed off from the session to the audio loop: the pipeline, the remote track,
/// and the payload type negotiated for the local codec. The loop owns them while the call runs.
pub struct CallAudio {
    pub pipeline: AudioPipeline,
    pub remote_track: Arc<dyn TrackRemote>,
    pub payload_type: u8,
}

/// A 1:1 call session: the state machine, the peer connection, the signalling transport, and the audio
/// pipeline.
pub struct CallSession {
    /// The id of the call, which the signals carry.
    call_id: String,
    /// The state machine of the call.
    pub call: Call,
    /// The peer connection that carries the media.
    peer: CallPeer,
    /// The sink the signalling is sent through.
    sink: Box<dyn SignalSink>,
    /// The audio pipeline: the local track that carries the microphone, the codec, and the decoded
    /// frames waiting for the speaker. The track is attached to the peer before the offer, so the offer
    /// carries the audio m-line. It is moved out when the audio loop starts, so the session does not hold
    /// it while the loop runs.
    pipeline: Option<AudioPipeline>,
    /// The remote track, captured from the peer connection's events when it arrives, which the pipeline
    /// receives the peer's audio from.
    remote_track: Option<Arc<dyn TrackRemote>>,
    /// The sender of the local audio track, whose negotiated payload type the samples are written with.
    sender: Option<Arc<dyn RtpSender>>,
}

impl CallSession {
    /// A session built from its parts.
    fn new(call_id: String, call: Call, peer: CallPeer, sink: Box<dyn SignalSink>, pipeline: AudioPipeline) -> Self {
        Self { call_id, call, peer, sink, pipeline: Some(pipeline), remote_track: None, sender: None }
    }

    /// Place a call to `peer` in `room_id`: build the peer connection, attach the audio track, offer an
    /// SDP, and send the invite.
    pub async fn place(client: matrix_sdk::Client, room_id: String, peer: String) -> Result<Self, String> {
        let pc = CallPeer::new().await.map_err(|e| e.to_string())?;
        let pipeline = AudioPipeline::new(default_codec()?);
        // Attach the track before the offer, so the offer carries the audio m-line. Keep the sender: its
        // negotiated payload type is what the samples are written with.
        let sender = pc.add_track(pipeline.local_track()).await.map_err(|e| e.to_string())?;
        let mut session =
            CallSession::new(next_call_id(), Call::outgoing(room_id, peer.clone()), pc, Box::new(MatrixSink::new(client, peer)), pipeline);
        session.sender = Some(sender);
        let offer = session.peer.start_offer().await.map_err(|e| e.to_string())?;
        session.call.local_sdp = Some(offer.clone());
        session.sink.send(Signal::Invite { call_id: session.call_id.clone(), offer, lifetime: None }).await?;
        Ok(session)
    }

    /// Answer an incoming call: accept the offer, answer with an SDP, and send the answer.
    pub async fn answer(&mut self) -> Result<(), String> {
        let offer = self.call.remote_sdp.clone().ok_or_else(|| "There is no offer to answer".to_string())?;
        let answer = self.peer.accept_offer(&offer).await.map_err(|e| e.to_string())?;
        self.call.local_sdp = Some(answer.clone());
        self.sink.send(Signal::Answer { call_id: self.call_id.clone(), answer }).await?;
        Ok(())
    }

    /// Decline an incoming call.
    pub async fn reject(&mut self, reason: Option<String>) -> Result<(), String> {
        self.sink.send(Signal::Reject { call_id: self.call_id.clone(), reason }).await?;
        self.call.state = State::Ended;
        self.call.end = Some(End::Rejected);
        Ok(())
    }

    /// End the call: send the hangup and close the peer connection.
    pub async fn hangup(&mut self) -> Result<(), String> {
        let call_id = self.call_id.clone();
        self.sink.send(Signal::Hangup { call_id }).await?;
        self.call.state = State::Ended;
        self.call.end = Some(End::Local);
        self.peer.close().await;
        Ok(())
    }

    /// Handle a signalling message from the peer: apply it to the state machine and drive the peer connection.
    pub async fn handle_signal(&mut self, signal: Signal) -> Result<(), String> {
        self.call.apply(signal.clone()).map_err(|e| e.to_string())?;
        match signal {
            // The caller sets the answer as its remote description, which its ICE agent needs before it can add
            // the candidates.
            Signal::Answer { answer, .. } => {
                self.peer.accept_answer(&answer).await.map_err(|e| e.to_string())?;
            }
            // The peer's ICE candidates are added so it can reach this device.
            Signal::Candidates { candidates, .. } => {
                for candidate in candidates {
                    let init = RTCIceCandidateInit {
                        candidate: candidate.candidate,
                        sdp_mid: candidate.sdp_mid,
                        sdp_mline_index: candidate.sdp_mline_index.map(|i| i as u16),
                        ..Default::default()
                    };
                    self.peer.add_remote_candidate(&init).await.map_err(|e| e.to_string())?;
                }
            }
            // The call has ended: close the peer connection.
            Signal::Hangup { .. } | Signal::Reject { .. } => {
                self.peer.close().await;
            }
            // An invite starts an incoming call; the state machine has applied it. A renegotiation updates the
            // remote SDP; the peer connection is renegotiated when the new offer is applied.
            Signal::Invite { .. } | Signal::Negotiate { .. } => {}
        }
        Ok(())
    }

    /// Whether the call has ended.
    pub fn ended(&self) -> bool {
        self.call.state == State::Ended
    }

    /// The audio pipeline of the call, if the audio loop has not taken it. The UI feeds the microphone's
    /// PCM to [`send`](AudioPipeline::send) and drains the decoded frames with
    /// [`take_decoded`](AudioPipeline::take_decoded) to play them.
    pub fn pipeline(&self) -> Option<&AudioPipeline> {
        self.pipeline.as_ref()
    }

    /// The audio pipeline, mutably, for the UI to drive the send and receive loop, if the audio loop has
    /// not taken it.
    pub fn pipeline_mut(&mut self) -> Option<&mut AudioPipeline> {
        self.pipeline.as_mut()
    }

    /// The remote track, captured from the peer connection's events when it arrives. The pipeline
    /// receives the peer's audio from it with [`recv`](AudioPipeline::recv).
    pub fn remote_track(&self) -> Option<&Arc<dyn TrackRemote>> {
        self.remote_track.as_ref()
    }

    /// Take the audio of the call so the audio loop can own it: the pipeline, the remote track, and the
    /// payload type negotiated for the local codec. Returns `None` when the call has no audio yet — the
    /// remote track has not arrived, the payload type is not negotiated, or the audio was already taken.
    /// The preconditions are checked before the pipeline is moved out, so a failed handoff leaves the
    /// session untouched.
    pub async fn take_audio(&mut self) -> Option<CallAudio> {
        let remote_track = self.remote_track.clone()?;
        let payload_type = match self.sender.as_ref() {
            // `sender` is `&Arc<dyn RtpSender>`; deref the Arc explicitly, as the compiler does not apply
            // the coercion from `&Arc<dyn RtpSender>` to `&dyn RtpSender` here.
            Some(sender) => negotiated_payload_type(&**sender).await.ok()?,
            None => return None,
        };
        let pipeline = self.pipeline.take()?;
        Some(CallAudio { pipeline, remote_track, payload_type })
    }

    /// Read the peer connection's events: capture the remote track, and send the gathered candidates to the
    /// peer. Returns the latest connection state, if any. The UI drives the audio pipeline alongside this:
    /// send the microphone's frames, receive the remote track's frames, and play the decoded frames.
    pub async fn pump_peer_events(&mut self) -> Result<Option<RTCPeerConnectionState>, String> {
        let mut state = None;
        let mut candidates = Vec::new();
        while let Ok(ev) = self.peer.events().try_recv() {
            match ev {
                CallPeerEvent::Candidate(init) => candidates.push(Candidate {
                    foundation: None,
                    candidate: init.candidate.clone(),
                    sdp_mid: init.sdp_mid.clone(),
                    sdp_mline_index: init.sdp_mline_index.map(|i| i as u32),
                }),
                CallPeerEvent::State(s) => state = Some(s),
                CallPeerEvent::Track(track) => self.remote_track = Some(track),
                CallPeerEvent::Gathering(_) => {}
            }
        }
        if !candidates.is_empty() {
            self.sink.send(Signal::Candidates { call_id: self.call_id.clone(), candidates }).await?;
        }
        Ok(state)
    }
}

/// A call id unique within this process, so the peers never mistake two calls for one.
static CALL_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_call_id() -> String {
    format!("{}_{}", crate::config::now_unix_millis(), CALL_COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// The current call session. A 1:1 call has a single session.
static SESSION: OnceLock<Mutex<Option<CallSession>>> = OnceLock::new();

fn session() -> &'static Mutex<Option<CallSession>> {
    SESSION.get_or_init(Default::default)
}

/// Drive the peer connection of the current call: pump its events — send the gathered ICE candidates to the
/// peer and capture the remote track — until the call ends. It is spawned when a call is placed or answered,
/// so the call connects without the UI having to drive the peer connection. The pump holds the session only
/// for the short drain (the `try_recv` loop and the occasional candidate send), so the signalling that drives
/// the call is never blocked for long.
fn spawn_peer_pump() {
    tokio::spawn(async {
        loop {
            let mut guard = session().lock().await;
            match guard.as_mut() {
                // The call has ended: the pump is done.
                None => break,
                Some(session) => {
                    if let Err(e) = session.pump_peer_events().await {
                        eprintln!("the call peer connection stalled: {e}");
                    }
                }
            }
            drop(guard);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
}

/// Place a 1:1 call to `peer` in `room_id`.
pub async fn place_call(client: matrix_sdk::Client, room_id: String, peer: String) -> Result<(), String> {
    {
        let mut guard = session().lock().await;
        if guard.is_some() {
            return Err("There is already a call in progress".to_string());
        }
        // A new call begins unmuted. The reset is after the check, so a call already in progress keeps its mute.
        set_muted(false);
        *guard = Some(CallSession::place(client, room_id, peer).await?);
    }
    spawn_peer_pump();
    Ok(())
}

/// Accept an incoming call: build the callee session from the invite. The call starts in the idle state, and the
/// invite transitions it to ringing. The audio track is attached before the answer, so the answer carries the
/// audio m-line.
pub async fn accept_call(client: matrix_sdk::Client, room_id: String, peer: String, call_id: String, offer: String) -> Result<(), String> {
    {
        let mut guard = session().lock().await;
        if guard.is_some() {
            return Err("There is already a call in progress".to_string());
        }
        // A new call begins unmuted. The reset is after the check, so a call already in progress keeps its mute.
        set_muted(false);
        let pc = CallPeer::new().await.map_err(|e| e.to_string())?;
        let pipeline = AudioPipeline::new(default_codec()?);
        // Attach the track before the answer, so the answer carries the audio m-line. Keep the sender: its
        // negotiated payload type is what the samples are written with.
        let sender = pc.add_track(pipeline.local_track()).await.map_err(|e| e.to_string())?;
        let mut session =
            CallSession::new(call_id, Call::idle(room_id, peer.clone()), pc, Box::new(MatrixSink::new(client, peer)), pipeline);
        session.sender = Some(sender);
        session.call.apply(Signal::Invite { call_id: session.call_id.clone(), offer, lifetime: None }).map_err(|e| e.to_string())?;
        *guard = Some(session);
    }
    spawn_peer_pump();
    Ok(())
}

/// Handle a signalling message for the current call. When the call ends, the session is dropped.
pub async fn handle_incoming(signal: Signal) -> Result<(), String> {
    let mut guard = session().lock().await;
    match guard.as_mut() {
        Some(session) => {
            let result = session.handle_signal(signal.clone()).await;
            if session.ended() {
                *guard = None;
            }
            result
        }
        None => Err("There is no call in progress".to_string()),
    }
}

/// End the current call and drop its session.
pub async fn end_call() -> Result<(), String> {
    let mut guard = session().lock().await;
    match guard.as_mut() {
        Some(session) => {
            let result = session.hangup().await;
            *guard = None;
            result
        }
        None => Err("There is no call in progress".to_string()),
    }
}

/// Wait until the current call connects — its remote track arrives, which is when the peer's first RTP packet
/// does — and then start the call's audio with the microphone and speaker the UI provides. The wait ends when
/// the call connects or ends, whichever comes first; a call that ends before it connects is an error, as is a
/// call that has no audio. This is what the UI runs when it places or accepts a call, so the audio starts as
/// soon as the call is connected, without the UI driving the peer connection — the background pump does that.
pub async fn start_call_audio_when_connected(mic: Box<dyn MicSource>, speaker: Box<dyn SpeakerSink>) -> Result<(), String> {
    // Wait for the call to connect. The session is dropped when the call ends, so the wait ends then too.
    loop {
        let connected = {
            let guard = session().lock().await;
            match guard.as_ref() {
                None => return Err("The call ended before it connected".to_string()),
                Some(session) => session.remote_track().is_some(),
            }
        };
        if connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    start_call_audio(mic, speaker).await
}

/// Take the audio of the current call and drive it in a background task: the pipeline sends the
/// microphone's frames to the peer and plays the peer's frames. The task ends when the microphone is
/// exhausted or the call ends — the peer closing ends the remote track, which ends the loop. The
/// microphone and speaker are provided by the UI over the audio devices; they are dropped, and so stop,
/// when the task ends.
pub async fn start_call_audio(mic: Box<dyn MicSource>, speaker: Box<dyn SpeakerSink>) -> Result<(), String> {
    let audio = {
        let mut guard = session().lock().await;
        let session = guard.as_mut().ok_or("There is no call in progress")?;
        session.take_audio().await
    };
    let audio = audio.ok_or("The call has no audio: the remote track has not arrived or the audio was already taken")?;
    // The microphone is a blocking device — reading its samples waits for real time — so the loop runs on a
    // blocking thread, keeping the runtime's worker threads free for the rest of the app. The pipeline's
    // async operations (the peer connection's driver) are driven from there with the runtime handle, which
    // parks the blocking thread while it waits for the peer's packets.
    let handle = tokio::runtime::Handle::current();
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            let CallAudio { mut pipeline, remote_track, payload_type } = audio;
            let mut mic = mic;
            let mut speaker = speaker;
            handle.block_on(async {
                if let Err(e) = call_audio_loop(&mut pipeline, &*remote_track, mic.as_mut(), speaker.as_mut(), payload_type).await {
                    // The call ending is the normal way the loop ends; anything else is worth a note.
                    eprintln!("the call audio loop ended: {e}");
                }
            });
        })
        .await;
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::{Candidate, Role};
    use crate::call_audio::SilentCodec;
    use std::sync::{Arc, Mutex};

    /// A sink that records the signals it is sent, so a test can read them back.
    #[derive(Clone, Default)]
    struct MockSink {
        sent: Arc<Mutex<Vec<Signal>>>,
    }

    impl MockSink {
        fn new() -> Self {
            Self { sent: Arc::new(Mutex::new(Vec::new())) }
        }

        fn signals(&self) -> Vec<Signal> {
            self.sent.lock().expect("the mock sink").clone()
        }
    }

    #[async_trait::async_trait]
    impl SignalSink for MockSink {
        async fn send(&mut self, signal: Signal) -> Result<(), String> {
            self.sent.lock().expect("the mock sink").push(signal);
            Ok(())
        }
    }

    /// A session with a loopback peer connection (host candidates only), a silent codec pipeline, and a mock
    /// sink.
    async fn session(role: Role, state: State) -> (CallSession, MockSink) {
        let sink = MockSink::new();
        let mut call = match role {
            Role::Caller => Call::outgoing("!room:example.com".into(), "@peer:example.com".into()),
            Role::Callee => Call::idle("!room:example.com".into(), "@peer:example.com".into()),
        };
        call.state = state;
        let session = CallSession::new(
            "c1".into(),
            call,
            CallPeer::with_ice_servers(Vec::new()).await.expect("a peer connection"),
            Box::new(sink.clone()),
            AudioPipeline::new(Box::new(SilentCodec)),
        );
        (session, sink)
    }

    /// A session's offer carries an audio m-line: the pipeline's track is attached to the peer connection, as
    /// `place` and `accept_call` do, so the peer can answer with audio.
    #[tokio::test]
    async fn a_session_offers_an_audio_track() {
        let (session, _sink) = session(Role::Caller, State::OutgoingRinging).await;
        // Attach the pipeline's track to the peer connection, as `place` does.
        let track = session.pipeline().expect("a pipeline").local_track();
        session.peer.add_track(track).await.expect("the track is attached");
        let offer = session.peer.start_offer().await.expect("an offer");
        assert!(offer.contains("m=audio"), "the offer carries an audio m-line: {offer}");
        assert!(offer.to_lowercase().contains("opus"), "the m-line names the Opus codec: {offer}");
    }

    /// A session hands its audio to the audio loop with `take_audio`. Before the remote track arrives — the
    /// call is not connected — there is no audio to hand off, and the pipeline is left in place.
    #[tokio::test]
    async fn a_session_takes_its_audio() {
        let (mut session, _sink) = session(Role::Caller, State::Connecting).await;
        // No remote track yet: the call has no audio to hand off, and the pipeline is not disturbed.
        assert!(session.take_audio().await.is_none(), "there is no audio before the remote track arrives");
        assert!(session.pipeline().is_some(), "the pipeline is still held");
    }

    /// A session places a call: it offers an SDP and sends the invite carrying the offer.
    #[tokio::test]
    async fn a_session_places_a_call() {
        let (mut session, sink) = session(Role::Caller, State::OutgoingRinging).await;
        let offer = session.peer.start_offer().await.expect("an offer");
        let expected = offer.clone();
        session.call.local_sdp = Some(offer.clone());
        session.sink.send(Signal::Invite { call_id: "c1".into(), offer, lifetime: None }).await.expect("an invite");
        let sent = sink.signals();
        assert_eq!(sent.len(), 1, "one signal was sent");
        match &sent[0] {
            Signal::Invite { call_id, offer: sent_offer, .. } => {
                assert_eq!(call_id, "c1", "the invite carries the call id");
                assert_eq!(sent_offer, &expected, "the invite carries the offer");
            }
            other => panic!("expected an invite, got {other:?}"),
        }
    }

    /// An invite applied to an idle call rings it and stores the offer, which the callee answers with.
    #[tokio::test]
    async fn an_invite_rings_an_incoming_call() {
        let (mut session, sink) = session(Role::Callee, State::Idle).await;
        session.call.apply(Signal::Invite { call_id: "c1".into(), offer: "v=0\r\no=-".into(), lifetime: None }).expect("an invite");
        assert_eq!(session.call.state, State::IncomingRinging, "the call is ringing");
        assert!(session.call.remote_sdp.is_some(), "the offer is stored");
        assert!(sink.signals().is_empty(), "applying an invite sends nothing");
    }

    /// A session handles a hangup: the call ends and nothing is sent.
    #[tokio::test]
    async fn a_session_handles_a_hangup() {
        let (mut session, sink) = session(Role::Caller, State::OutgoingRinging).await;
        session.handle_signal(Signal::Hangup { call_id: "c1".into() }).await.expect("a hangup");
        assert!(session.ended(), "the call has ended");
        assert_eq!(session.call.end, Some(End::Hangup), "the call ended with a hangup");
        assert!(sink.signals().is_empty(), "handling a hangup sends nothing");
    }

    /// A session handles candidates: the state machine stores them and the peer connection accepts them. The peer
    /// connection needs a remote description with a media section before it can add a candidate, as in a real call
    /// where the SDP is agreed before the candidates flow; a data channel gives the offer its m-line.
    #[tokio::test]
    async fn a_session_handles_candidates() {
        let (mut session, sink) = session(Role::Caller, State::Connecting).await;
        // A helper peer offers with a data channel, which gives the offer a media section; the session's peer
        // accepts it, so its ICE agent can take the candidate.
        let helper = CallPeer::with_ice_servers(Vec::new()).await.expect("a helper peer");
        helper.create_data_channel("test").await.expect("a data channel");
        let offer = helper.start_offer().await.expect("an offer");
        session.peer.accept_offer(&offer).await.expect("the session accepts the offer");
        session
            .handle_signal(Signal::Candidates {
                call_id: "c1".into(),
                candidates: vec![Candidate {
                    foundation: None,
                    candidate: "candidate:1 1 UDP 2122252543 127.0.0.1 5432 typ host".into(),
                    sdp_mid: Some("data".into()),
                    sdp_mline_index: Some(0),
                }],
            })
            .await
            .expect("candidates");
        assert_eq!(session.call.remote_candidates.len(), 1, "the candidate is stored");
        assert!(sink.signals().is_empty(), "handling candidates sends nothing");
        helper.close().await;
    }
}
