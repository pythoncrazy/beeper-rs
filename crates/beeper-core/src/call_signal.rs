//! The transport of the 1:1 call signalling: sending and receiving the signalling messages as to-device
//! events.
//!
//! The signalling messages of [`crate::call`] travel as to-device events of the namespaced type
//! `im.beeper.rs.call`, so a call never writes signalling into the chat timeline. This module builds and
//! sends those events, and parses the ones that arrive. The state machine that acts on them is
//! [`crate::call::Call`]; the WebRTC peer connection that carries the media is [`crate::call_peer`].

use crate::call::{Signal, SIGNAL_TYPE};
use matrix_sdk::ruma::api::client::to_device::send_event_to_device::v3 as send_to_device;
use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::ruma::events::ToDeviceEventType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::to_device::DeviceIdOrAllDevices;
use matrix_sdk::ruma::{OwnedTransactionId, OwnedUserId};
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// The content of the to-device event that carries the signalling of a call. The signal is the message
/// itself: an invite, an answer, candidates, a renegotiation, a hangup, or a reject.
///
/// The `EventContent` derive makes it a first-class ruma event, so the sync loop can dispatch the events that
/// arrive under the namespaced type to a handler. The `type` here must match [`SIGNAL_TYPE`]; a test checks it.
#[derive(Clone, Debug, Deserialize, Serialize, EventContent)]
#[ruma_event(type = "im.beeper.rs.call", kind = ToDevice)]
pub struct CallEventContent {
    /// The signalling message.
    pub signal: Signal,
}

impl CallEventContent {
    /// The content carrying `signal`.
    pub fn new(signal: Signal) -> Self {
        Self { signal }
    }
}

/// A transaction ID unique within this process, so the server never mistakes two different signals for a
/// retry of one. The server deduplicates by transaction ID within a session, and each signal is its own
/// request.
static TXN_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_txn_id() -> String {
    format!("{}_{}", crate::config::now_unix_millis(), TXN_COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// Build the to-device request that sends `signal` to `to`. The content travels as raw JSON under the
/// namespaced event type, and the message goes to all of the user's devices, so any of them can ring.
pub fn build_signal_request(to: &str, signal: &Signal) -> Result<send_to_device::Request, String> {
    let content = CallEventContent::new(signal.clone());
    let json = serde_json::to_string(&content).map_err(|e| e.to_string())?;
    let raw = Raw::from_json_string(json).map_err(|e| e.to_string())?;
    let peer = OwnedUserId::try_from(to).map_err(|e| e.to_string())?;
    let messages = BTreeMap::from([(peer, BTreeMap::from([(DeviceIdOrAllDevices::AllDevices, raw)]))]);
    Ok(send_to_device::Request::new_raw(ToDeviceEventType::from(SIGNAL_TYPE), OwnedTransactionId::from(next_txn_id()), messages))
}

/// Send a signalling message to `to` as a to-device event over the homeserver connection.
pub async fn send_signal(client: &Client, to: &str, signal: &Signal) -> Result<(), String> {
    let request = build_signal_request(to, signal)?;
    client.send(request).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::Signal;

    /// A signal round-trips through its content as JSON, so the peer reads back exactly what was sent.
    #[test]
    fn a_signal_round_trips_through_its_content() {
        let signal = Signal::Invite { call_id: "c1".into(), offer: "v=0\r\no=-".into(), lifetime: None };
        let content = CallEventContent::new(signal.clone());
        let json = serde_json::to_string(&content).expect("serialize");
        let back: CallEventContent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.signal, signal);
    }

    /// A signal builds a to-device request under the namespaced type, addressed to all of the peer's devices.
    #[test]
    fn a_signal_builds_a_to_device_request() {
        let signal = Signal::Hangup { call_id: "c1".into() };
        let request = build_signal_request("@peer:example.com", &signal).expect("a request");
        assert_eq!(request.event_type.to_string(), SIGNAL_TYPE, "the request carries the call event type");
        assert!(!request.txn_id.as_str().is_empty(), "the request has a transaction ID");
        let messages = &request.messages;
        assert_eq!(messages.len(), 1, "one peer");
        let (peer, devices) = messages.iter().next().expect("one peer");
        assert_eq!(peer.as_str(), "@peer:example.com", "the peer is addressed");
        assert_eq!(devices.len(), 1, "one device target");
        let (_, raw) = devices.iter().next().expect("one device target");
        let content: CallEventContent = raw.deserialize_as_unchecked().expect("the content is the signal");
        assert_eq!(content.signal, signal, "the content carries the signal");
    }

    /// Two requests get different transaction IDs, so the server never deduplicates one as a retry of the other.
    #[test]
    fn two_requests_have_different_transaction_ids() {
        let signal = Signal::Hangup { call_id: "c1".into() };
        let first = build_signal_request("@peer:example.com", &signal).expect("a request");
        let second = build_signal_request("@peer:example.com", &signal).expect("a request");
        assert_ne!(first.txn_id, second.txn_id, "the transaction IDs differ");
    }

    /// The content is dispatched under the namespaced type, so the sync loop routes the events of the type to a
    /// handler for it. The derive's `TYPE` must match the constant the signalling is built under.
    #[test]
    fn the_content_is_dispatched_under_the_namespaced_type() {
        use matrix_sdk::ruma::events::StaticEventContent;
        assert_eq!(<CallEventContent as StaticEventContent>::TYPE, SIGNAL_TYPE, "the content carries the namespaced event type");
    }
}
