//! Signalling and state for a Rusty-Beeper 1:1 call.
//!
//! A call is set up with the Matrix `m.call.*` signalling convention over the existing homeserver
//! connection: an invite carries the SDP offer, an answer carries the SDP answer, the peers exchange ICE
//! candidates, and a hangup or reject ends the call. This module is the transport-independent part — the
//! signalling messages, the call state machine, and the candidates. The WebRTC peer connection, the audio
//! and video tracks, and the UI build on it. The messages are modelled to travel as to-device events, so a
//! 1:1 call does not write signalling into the chat timeline.
//!
//! # Media path: webrtc-rs, with a note for a future change
//!
//! The media path uses **webrtc-rs** (Apache-2.0, async on Tokio, built-in Opus) for a self-contained 1:1
//! P2P call between two Rusty-Beeper instances. It is the pragmatic choice: the license is compatible with
//! this project's MIT, the crate is mature, and it needs no media server.
//!
//! NOTE (future change): if Beeper Desktop interop becomes a priority, the media path may move to
//! Element's `matrix-rust-rtc`, which speaks the MatrixRTC spec (MSC4143/MSC4354) that Element Call uses.
//! That change is deferred for two reasons: `matrix-rust-rtc` is AGPL-3.0, which conflicts with this
//! project's MIT license without a dual-license or commercial agreement, and its media path runs through a
//! LiveKit SFU, which needs a server. Revisit this decision before building any Element Call interop.

use serde::{Deserialize, Serialize};

/// The to-device event type that carries the signalling of a 1:1 call. It is namespaced like the other
/// Rusty-Beeper event types, so it does not collide with the `m.call.*` events of another client.
pub const SIGNAL_TYPE: &str = "im.beeper.rs.call";

/// An ICE candidate of a call, as it travels in a signalling message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// The `foundation` of the candidate, which groups the candidates of one network path.
    pub foundation: Option<String>,
    /// The `candidate` field of the candidate, for example `candidate:1 1 UDP 2122252543 192.168.1.5 5432 typ host`.
    pub candidate: String,
    /// The `sdpMid` of the candidate.
    pub sdp_mid: Option<String>,
    /// The `sdpMLineIndex` of the candidate.
    pub sdp_mline_index: Option<u32>,
}

/// One signalling message of a call. The `type` discriminant names the message, so a peer can act on it
/// without reading the rest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Signal {
    /// The caller offers an SDP. An invite starts an incoming call for the callee.
    Invite {
        call_id: String,
        offer: String,
        /// The lifetime of the invite in milliseconds, like Desktop's `m.call.invite`.
        lifetime: Option<u64>,
    },
    /// The callee answers an offer with an SDP.
    Answer { call_id: String, answer: String },
    /// The ICE candidates of one peer, in the order they were gathered.
    Candidates { call_id: String, candidates: Vec<Candidate> },
    /// A peer renegotiates with a new offer, for example to add or drop a track.
    Negotiate { call_id: String, offer: String },
    /// A peer ends the call.
    Hangup { call_id: String },
    /// The callee declines an incoming call.
    Reject { call_id: String, reason: Option<String> },
}

/// The state of a call. A call starts [`State::Idle`], rings while the peers negotiate, runs while the media
/// flows, and ends with a hangup or a reject.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum State {
    /// No call, or the call has ended.
    #[default]
    Idle,
    /// This device placed the call and waits for the callee to answer.
    OutgoingRinging,
    /// A peer invited this device and it has not answered yet.
    IncomingRinging,
    /// The SDP is agreed and the ICE candidates are being exchanged.
    Connecting,
    /// The media flows.
    InCall,
    /// The call ended with a hangup or a reject.
    Ended,
}

/// Which side of a call this device is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// This device placed the call.
    Caller,
    /// This device received the call.
    Callee,
}

/// Why a call left [`State::Idle`] or ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// A peer hung up.
    Hangup,
    /// The callee rejected the call.
    Rejected,
    /// The invite expired without an answer.
    Expired,
    /// This device ended the call.
    Local,
}

/// A single 1:1 call: its peers, its state, its SDP, and its ICE candidates.
#[derive(Clone, Debug)]
pub struct Call {
    /// The room of the call, which for a 1:1 call is the DM with the peer.
    pub room_id: String,
    /// The Matrix ID of the peer.
    pub peer: String,
    /// Which side this device is on.
    pub role: Role,
    /// The state of the call.
    pub state: State,
    /// The local SDP: the offer of a caller, the answer of a callee.
    pub local_sdp: Option<String>,
    /// The remote SDP: the offer of a callee, the answer of a caller.
    pub remote_sdp: Option<String>,
    /// The ICE candidates of this device, in order.
    pub local_candidates: Vec<Candidate>,
    /// The ICE candidates of the peer, in order.
    pub remote_candidates: Vec<Candidate>,
    /// How the call ended, once it has.
    pub end: Option<End>,
}

impl Call {
    /// A call this device places to `peer` in `room_id`.
    pub fn outgoing(room_id: String, peer: String) -> Self {
        Self {
            room_id,
            peer,
            role: Role::Caller,
            state: State::OutgoingRinging,
            local_sdp: None,
            remote_sdp: None,
            local_candidates: Vec::new(),
            remote_candidates: Vec::new(),
            end: None,
        }
    }

    /// A call a peer places to this device.
    pub fn incoming(room_id: String, peer: String) -> Self {
        Self {
            room_id,
            peer,
            role: Role::Callee,
            state: State::IncomingRinging,
            local_sdp: None,
            remote_sdp: None,
            local_candidates: Vec::new(),
            remote_candidates: Vec::new(),
            end: None,
        }
    }

    /// An idle call, the state a device is in before a peer places a call to it. An invite applied to it
    /// transitions it to [`State::IncomingRinging`], the state a received call rings in.
    pub fn idle(room_id: String, peer: String) -> Self {
        Self {
            room_id,
            peer,
            role: Role::Callee,
            state: State::Idle,
            local_sdp: None,
            remote_sdp: None,
            local_candidates: Vec::new(),
            remote_candidates: Vec::new(),
            end: None,
        }
    }

    /// The error of applying a signalling message to a call in a state that does not accept it.
    pub fn apply(&mut self, signal: Signal) -> Result<(), SignalError> {
        match signal {
            Signal::Invite { call_id, offer, .. } => self.invite(&call_id, &offer),
            Signal::Answer { call_id, answer } => self.answer(&call_id, &answer),
            Signal::Negotiate { call_id, offer } => self.negotiate(&call_id, &offer),
            Signal::Candidates { call_id, candidates } => self.candidates(&call_id, candidates),
            Signal::Hangup { call_id } => self.hangup(&call_id),
            Signal::Reject { call_id, .. } => self.reject(&call_id),
        }
    }

    fn check(&self, call_id: &str) -> Result<(), SignalError> {
        if self.state == State::Idle || self.state == State::Ended {
            Err(SignalError::NotInCall)
        } else if !call_id.is_empty() {
            Ok(())
        } else {
            Err(SignalError::EmptyCallId)
        }
    }

    fn invite(&mut self, call_id: &str, offer: &str) -> Result<(), SignalError> {
        if self.state != State::Idle {
            return Err(SignalError::NotInCall);
        }
        if offer.is_empty() {
            return Err(SignalError::EmptySdp);
        }
        self.role = Role::Callee;
        self.state = State::IncomingRinging;
        self.remote_sdp = Some(offer.to_string());
        self.end = None;
        let _ = call_id;
        Ok(())
    }

    fn answer(&mut self, call_id: &str, answer: &str) -> Result<(), SignalError> {
        self.check(call_id)?;
        if self.role != Role::Caller {
            return Err(SignalError::WrongRole);
        }
        if answer.is_empty() {
            return Err(SignalError::EmptySdp);
        }
        if self.state != State::OutgoingRinging {
            return Err(SignalError::WrongState);
        }
        self.remote_sdp = Some(answer.to_string());
        self.state = State::Connecting;
        Ok(())
    }

    fn negotiate(&mut self, call_id: &str, offer: &str) -> Result<(), SignalError> {
        self.check(call_id)?;
        if offer.is_empty() {
            return Err(SignalError::EmptySdp);
        }
        if !matches!(self.state, State::Connecting | State::InCall) {
            return Err(SignalError::WrongState);
        }
        self.remote_sdp = Some(offer.to_string());
        Ok(())
    }

    fn candidates(&mut self, call_id: &str, candidates: Vec<Candidate>) -> Result<(), SignalError> {
        self.check(call_id)?;
        if self.state == State::OutgoingRinging || self.state == State::IncomingRinging {
            return Err(SignalError::WrongState);
        }
        self.remote_candidates.extend(candidates);
        Ok(())
    }

    fn hangup(&mut self, call_id: &str) -> Result<(), SignalError> {
        self.check(call_id)?;
        self.state = State::Ended;
        self.end = Some(End::Hangup);
        Ok(())
    }

    fn reject(&mut self, call_id: &str) -> Result<(), SignalError> {
        self.check(call_id)?;
        if self.state != State::IncomingRinging {
            return Err(SignalError::WrongState);
        }
        self.state = State::Ended;
        self.end = Some(End::Rejected);
        Ok(())
    }
}

/// The error of applying a signalling message to a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignalError {
    /// The call is not running, so it does not accept the message.
    NotInCall,
    /// The message names no call.
    EmptyCallId,
    /// The message carries an empty SDP.
    EmptySdp,
    /// The message is for the wrong side of the call, for example an answer from the caller.
    WrongRole,
    /// The call is not in the state the message needs.
    WrongState,
}

impl std::fmt::Display for SignalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInCall => write!(f, "The call is not running, so it does not accept the message"),
            Self::EmptyCallId => write!(f, "The message names no call"),
            Self::EmptySdp => write!(f, "The message carries an empty SDP"),
            Self::WrongRole => write!(f, "The message is for the wrong side of the call"),
            Self::WrongState => write!(f, "The call is not in the state the message needs"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call() -> Call {
        Call::incoming("!room:example.com".into(), "@peer:example.com".into())
    }

    #[test]
    fn an_invite_starts_an_incoming_call() {
        let mut c = Call::outgoing("!room:example.com".into(), "@peer:example.com".into());
        c.state = State::Idle;
        c.apply(Signal::Invite { call_id: "c1".into(), offer: "v=0\r\no=-".into(), lifetime: None }).expect("an invite");
        assert_eq!(c.state, State::IncomingRinging);
        assert_eq!(c.role, Role::Callee);
        assert_eq!(c.remote_sdp.as_deref(), Some("v=0\r\no=-"));
    }

    #[test]
    fn an_answer_connects_an_outgoing_call() {
        let mut c = Call::outgoing("!room:example.com".into(), "@peer:example.com".into());
        c.local_sdp = Some("v=0\r\no=-".into());
        c.apply(Signal::Answer { call_id: "c1".into(), answer: "v=0\r\na=recvonly".into() }).expect("an answer");
        assert_eq!(c.state, State::Connecting);
        assert_eq!(c.remote_sdp.as_deref(), Some("v=0\r\na=recvonly"));
    }

    #[test]
    fn candidates_arrive_after_the_sdp_is_agreed() {
        let mut c = call();
        let err = c
            .apply(Signal::Candidates {
                call_id: "c1".into(),
                candidates: vec![Candidate { foundation: None, candidate: "candidate:1".into(), sdp_mid: None, sdp_mline_index: None }],
            })
            .unwrap_err();
        assert_eq!(err, SignalError::WrongState, "a ringing call has no candidates yet");
        c.state = State::Connecting;
        c.apply(Signal::Candidates {
            call_id: "c1".into(),
            candidates: vec![Candidate { foundation: None, candidate: "candidate:1".into(), sdp_mid: None, sdp_mline_index: None }],
        })
        .expect("candidates");
        assert_eq!(c.remote_candidates.len(), 1);
    }

    #[test]
    fn a_hangup_ends_the_call() {
        let mut c = call();
        c.state = State::InCall;
        c.apply(Signal::Hangup { call_id: "c1".into() }).expect("a hangup");
        assert_eq!(c.state, State::Ended);
        assert_eq!(c.end, Some(End::Hangup));
    }

    #[test]
    fn a_reject_ends_an_incoming_call() {
        let mut c = call();
        c.apply(Signal::Reject { call_id: "c1".into(), reason: None }).expect("a reject");
        assert_eq!(c.state, State::Ended);
        assert_eq!(c.end, Some(End::Rejected));
    }

    #[test]
    fn a_finished_call_refuses_further_messages() {
        let mut c = call();
        c.state = State::InCall;
        c.apply(Signal::Hangup { call_id: "c1".into() }).unwrap();
        let err = c.apply(Signal::Answer { call_id: "c1".into(), answer: "x".into() }).unwrap_err();
        assert_eq!(err, SignalError::NotInCall);
    }

    #[test]
    fn an_answer_from_the_caller_is_refused() {
        let mut c = Call::incoming("!room:example.com".into(), "@peer:example.com".into());
        let err = c.apply(Signal::Answer { call_id: "c1".into(), answer: "x".into() }).unwrap_err();
        assert_eq!(err, SignalError::WrongRole);
    }

    #[test]
    fn an_empty_sdp_is_refused() {
        let mut c = call();
        c.state = State::Idle;
        let err = c.apply(Signal::Invite { call_id: "c1".into(), offer: String::new(), lifetime: None }).unwrap_err();
        assert_eq!(err, SignalError::EmptySdp);
    }

    #[test]
    fn signals_round_trip_as_json() {
        let signal = Signal::Candidates {
            call_id: "c1".into(),
            candidates: vec![Candidate {
                foundation: Some("frag".into()),
                candidate: "candidate:1 1 UDP 2122252543 192.168.1.5 5432 typ host".into(),
                sdp_mid: Some("0".into()),
                sdp_mline_index: Some(0),
            }],
        };
        let json = serde_json::to_string(&signal).expect("serialize");
        assert!(json.contains("\"type\":\"candidates\""), "{json}");
        let back: Signal = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, signal);
    }
}
