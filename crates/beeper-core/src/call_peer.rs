//! The WebRTC peer connection of a 1:1 call.
//!
//! A call has two peers: this device and the one it talks to. This module wraps the webrtc-rs peer
//! connection — the ICE agent that finds a path between the two devices, the DTLS handshake that keys the
//! media, and the SRTP that carries it — behind a small API the call session drives: start an offer, accept
//! an offer, add a remote candidate, and read the events (gathered candidates, the connection state, and the
//! remote tracks) as they arrive.
//!
//! The media path is webrtc-rs (Apache-2.0), a self-contained 1:1 P2P call with no media server. See the
//! note in [`crate::call`] about a future move to Element's `matrix-rust-rtc` for Beeper Desktop interop.

use rtc::peer_connection::configuration::media_engine::MediaEngine;
use std::sync::Arc;
use tokio::sync::mpsc;
use webrtc::data_channel::DataChannel;
use webrtc::error::Error;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::TrackRemote;
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceGatheringState,
    RTCIceServer, RTCPeerConnectionIceEvent, RTCPeerConnectionState, RTCSessionDescription,
};
use webrtc::rtp_transceiver::RtpSender;

/// The default STUN server, used to find a server-reflexive candidate when a device is behind a NAT. A host
/// candidate on the local network needs no STUN, so a call between two devices on the same LAN connects
/// without it.
const DEFAULT_STUN: &str = "stun:stun.l.google.com:19302";

/// An event of the peer connection, forwarded to the call session as it happens.
#[derive(Clone)]
pub enum CallPeerEvent {
    /// A local ICE candidate was gathered. Send it to the peer so it can reach this device.
    Candidate(RTCIceCandidateInit),
    /// The ICE candidate gathering state changed. `Complete` means every candidate has been sent, so the
    /// session stops waiting for more.
    Gathering(RTCIceGatheringState),
    /// The connection state changed: checking, connected, disconnected, failed, or closed.
    State(RTCPeerConnectionState),
    /// A remote track arrived. Play the audio or render the video.
    Track(Arc<dyn TrackRemote>),
}

/// The handler the peer connection calls for its events. It forwards them to the call session over a channel,
/// so the session reads the events in order and acts on them.
struct CallPeerHandler {
    tx: mpsc::Sender<CallPeerEvent>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for CallPeerHandler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        // The gathered candidate is the rich form; the signalling form is what the peer's
        // addIceCandidate takes. A candidate this build cannot serialize is skipped, like the browser does.
        if let Ok(init) = event.candidate.to_json() {
            let _ = self.tx.send(CallPeerEvent::Candidate(init)).await;
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let _ = self.tx.send(CallPeerEvent::State(state)).await;
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        let _ = self.tx.send(CallPeerEvent::Gathering(state)).await;
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let _ = self.tx.send(CallPeerEvent::Track(track)).await;
    }
}

/// A WebRTC peer connection of a 1:1 call: the ICE agent, the DTLS handshake, and the SRTP media, with the
/// events the call session needs.
pub struct CallPeer {
    pc: Arc<dyn PeerConnection>,
    rx: mpsc::Receiver<CallPeerEvent>,
}

impl CallPeer {
    /// A new peer connection with the default STUN server, for a call that may cross a NAT.
    pub async fn new() -> Result<Self, Error> {
        Self::with_ice_servers(vec![RTCIceServer { urls: vec![DEFAULT_STUN.to_owned()], ..Default::default() }]).await
    }

    /// A new peer connection with the given ICE servers. An empty list gathers host candidates only, which is
    /// what a call between two devices on the same LAN needs.
    pub async fn with_ice_servers(servers: Vec<RTCIceServer>) -> Result<Self, Error> {
        let (tx, rx) = mpsc::channel(256);
        // The default media engine registers no codecs, so the audio and video tracks of a call would have
        // nothing to negotiate. Register the default set (Opus, G722, PCMU, PCMA, VP8, VP9, H264, AV1).
        let mut media_engine = MediaEngine::default();
        media_engine.register_default_codecs()?;
        let config = RTCConfigurationBuilder::default().with_ice_servers(servers).build();
        let pc: Arc<dyn PeerConnection> = Arc::new(
            PeerConnectionBuilder::new()
                .with_configuration(config)
                .with_media_engine(media_engine)
                .with_handler(Arc::new(CallPeerHandler { tx }))
                .with_udp_addrs(vec!["0.0.0.0:0"])
                .build()
                .await?,
        );
        Ok(Self { pc, rx })
    }

    /// Create an SDP offer and set it as the local description. The caller sends it to the callee, which
    /// answers with [`CallPeer::accept_offer`].
    pub async fn start_offer(&self) -> Result<String, Error> {
        let offer = self.pc.create_offer(None).await?;
        self.pc.set_local_description(offer).await?;
        Ok(self.pc.local_description().await.map(|d| d.sdp).unwrap_or_default())
    }

    /// Set a remote offer, create an SDP answer, and set it as the local description. The callee answers the
    /// caller's offer with it.
    pub async fn accept_offer(&self, offer: &str) -> Result<String, Error> {
        let desc = RTCSessionDescription::offer(offer.to_string())?;
        self.pc.set_remote_description(desc).await?;
        let answer = self.pc.create_answer(None).await?;
        self.pc.set_local_description(answer).await?;
        Ok(self.pc.local_description().await.map(|d| d.sdp).unwrap_or_default())
    }

    /// Set a remote answer, completing the caller's side of the negotiation. The caller sets the callee's
    /// answer as its remote description, which is what its ICE agent needs before it can add candidates.
    pub async fn accept_answer(&self, answer: &str) -> Result<(), Error> {
        let desc = RTCSessionDescription::answer(answer.to_string())?;
        self.pc.set_remote_description(desc).await?;
        Ok(())
    }

    /// Create a data channel on this connection. The channel is carried by an SCTP association over the same
    /// DTLS transport as the media, so a connection with a data channel secures and connects even before any
    /// media track flows. Create it before the offer, so the offer carries the channel.
    pub async fn create_data_channel(&self, label: &str) -> Result<Arc<dyn DataChannel>, Error> {
        self.pc.create_data_channel(label, None).await
    }

    /// Add a local track to the peer connection, so the offer carries its media section. Returns the
    /// sender, whose negotiated payload type the track's samples are written with; resolve it after the
    /// answer is set with [`negotiated_payload_type`](crate::call_audio::negotiated_payload_type).
    pub async fn add_track(&self, track: Arc<dyn TrackLocal>) -> Result<Arc<dyn RtpSender>, Error> {
        self.pc.add_track(track).await
    }

    /// Add a remote ICE candidate, so the peer can reach this device.
    pub async fn add_remote_candidate(&self, candidate: &RTCIceCandidateInit) -> Result<(), Error> {
        self.pc.add_ice_candidate(candidate.clone()).await
    }

    /// The events of the peer connection, in the order they arrive. The connection state arrives as a
    /// [`CallPeerEvent::State`], so the session tracks it from the events.
    pub fn events(&mut self) -> &mut mpsc::Receiver<CallPeerEvent> {
        &mut self.rx
    }

    /// Close the peer connection and stop its driver.
    pub async fn close(&self) {
        let _ = self.pc.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A peer connection can be built and it creates a well-formed SDP offer. With no track the offer carries
    /// no media section; the track comes with the audio pipeline.
    #[tokio::test]
    async fn a_peer_connection_offers() {
        let peer = CallPeer::with_ice_servers(Vec::new()).await.expect("a peer connection");
        let offer = peer.start_offer().await.expect("an offer");
        assert!(offer.starts_with("v=0"), "the offer is an SDP: {offer}");
        assert!(offer.contains("o="), "the offer has an origin: {offer}");
        assert!(offer.contains("t=0 0"), "the offer has a time section: {offer}");
        peer.close().await;
    }

    /// A peer connection answers an offer with a well-formed SDP answer.
    #[tokio::test]
    async fn a_peer_connection_answers() {
        let caller = CallPeer::with_ice_servers(Vec::new()).await.expect("the caller");
        let callee = CallPeer::with_ice_servers(Vec::new()).await.expect("the callee");
        let offer = caller.start_offer().await.expect("an offer");
        let answer = callee.accept_offer(&offer).await.expect("an answer");
        assert!(answer.starts_with("v=0"), "the answer is an SDP: {answer}");
        assert!(answer.contains("a="), "the answer has session attributes: {answer}");
        caller.close().await;
        callee.close().await;
    }

    /// A peer connection gathers host ICE candidates, in the signalling form.
    #[tokio::test]
    async fn a_peer_connection_gathers_candidates() {
        let mut peer = CallPeer::with_ice_servers(Vec::new()).await.expect("a peer connection");
        peer.start_offer().await.expect("an offer");
        // Gathering is asynchronous; read the events until a candidate arrives or the connection gives up.
        let mut candidate = None;
        for _ in 0..50 {
            match tokio::time::timeout(std::time::Duration::from_millis(100), peer.events().recv()).await {
                Ok(Some(CallPeerEvent::Candidate(init))) => {
                    candidate = Some(init);
                    break;
                }
                Ok(Some(_)) => continue,
                Ok(None) => break,
                Err(_) => continue,
            }
        }
        let init = candidate.expect("a candidate is gathered");
        assert!(init.candidate.contains("candidate:"), "the candidate is an ICE candidate: {}", init.candidate);
        assert!(
            init.candidate.contains("127.0.0.1") || init.candidate.contains("typ"),
            "the candidate names an address: {}",
            init.candidate
        );
        peer.close().await;
    }

    /// Two peer connections on the loopback interface negotiate and connect: they exchange an offer, an
    /// answer, and the ICE candidates, and both reach the connected state. This is the full WebRTC handshake
    /// — ICE, DTLS, and SRTP — over the loopback, with no media server.
    #[tokio::test]
    async fn two_peers_connect_on_loopback() {
        let mut a = CallPeer::with_ice_servers(Vec::new()).await.expect("peer A");
        let mut b = CallPeer::with_ice_servers(Vec::new()).await.expect("peer B");
        // A data channel gives the connection an SCTP association over the DTLS transport, so it secures and
        // connects even with no media track. Keep the channel alive for the life of the test.
        let _channel = a.create_data_channel("test").await.expect("A's data channel");
        let offer = a.start_offer().await.expect("A's offer");
        let answer = b.accept_offer(&offer).await.expect("B's answer");
        a.accept_answer(&answer).await.expect("A accepts B's answer");

        let mut a_connected = false;
        let mut b_connected = false;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
        while !(a_connected && b_connected) {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            let wait = deadline - now;
            // Read one event from each peer: a candidate is handed to the other peer, the connected state
            // ends the wait.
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
        a.close().await;
        b.close().await;
    }
}
