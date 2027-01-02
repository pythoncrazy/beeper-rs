//! The audio of a call: the microphone and the speaker over rodio, as the UI implements the
//! [`MicSource`] and [`SpeakerSink`] of the call's audio loop, and the wiring that starts the call's audio
//! when a call is placed or accepted, and ends it.
//!
//! The media path is webrtc-rs; see the note in [`beeper_core::call`] about a future move to Element's
//! `matrix-rust-rtc` for Beeper Desktop interop.

use crate::prelude::*;
use beeper_core::call_audio::{MicSource, SpeakerSink, FRAME_SAMPLES};
use rodio::microphone::{available_inputs, MicrophoneBuilder};

/// The microphone of a call: the system default input, or the named one, captured as mono 48 kHz samples
/// and framed into [`FRAME_SAMPLES`]-sample frames, like `getUserMedia` and the browser. The frames are
/// read lazily — the microphone blocks with its polling interval — so the audio loop drives it from a
/// blocking thread.
pub struct RodioMic {
    samples: rodio::source::UniformSourceIterator<rodio::microphone::Microphone>,
}

impl RodioMic {
    /// Open the named input, or the system default when `name` is empty or unavailable, like Desktop.
    pub fn open(name: &str) -> Result<Self, String> {
        let builder = MicrophoneBuilder::new();
        let chosen = available_inputs().map_err(|e| e.to_string())?.into_iter().find(|i| !name.is_empty() && i.to_string() == name);
        if chosen.is_none() && !name.is_empty() {
            eprintln!("Selected audio input {name:?} unavailable, falling back to system default");
        }
        let mic = chosen.map_or_else(|| builder.default_device(), |i| builder.device(i)).and_then(|b| b.default_config());
        let mic = mic.map_err(|e| e.to_string())?.open_stream().map_err(|e| e.to_string())?;
        let one = NonZero::new(1).expect("one channel");
        let hz = NonZero::new(48_000).expect("a sample rate");
        Ok(Self { samples: rodio::source::UniformSourceIterator::new(mic, one, hz) })
    }
}

impl MicSource for RodioMic {
    fn next_frame(&mut self) -> Result<Option<Vec<f32>>, String> {
        let mut frame: Vec<f32> = self.samples.by_ref().take(FRAME_SAMPLES).collect();
        if frame.is_empty() {
            // The microphone is exhausted, which ends the call's audio loop.
            return Ok(None);
        }
        // Pad a short last frame, so every frame is exactly FRAME_SAMPLES.
        if frame.len() < FRAME_SAMPLES {
            frame.resize(FRAME_SAMPLES, 0.0);
        }
        Ok(Some(frame))
    }
}

/// The speaker of a call: the system default output, playing the peer's frames as they are decoded. The
/// sink is kept alive in the struct, for it holds the audio stream; the player appends each frame to the
/// sink's mixer, which plays it on its own thread.
pub struct RodioSpeaker {
    /// Kept alive so the audio stream stays open while the call runs; the player plays through its mixer.
    #[allow(dead_code)]
    sink: rodio::MixerDeviceSink,
    player: rodio::Player,
}

impl RodioSpeaker {
    /// Open the system default output.
    pub fn open() -> Result<Self, String> {
        let mut sink = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| e.to_string())?;
        sink.log_on_drop(false);
        let player = rodio::Player::connect_new(sink.mixer());
        Ok(Self { sink, player })
    }
}

impl SpeakerSink for RodioSpeaker {
    fn play(&mut self, frame: &[f32]) -> Result<(), String> {
        let mono = NonZero::new(1).expect("one channel");
        let hz = NonZero::new(48_000).expect("a sample rate");
        self.player.append(rodio::buffer::SamplesBuffer::new(mono, hz, frame.to_vec()));
        Ok(())
    }
}

impl BeeperGuiApp {
    /// The in-call bar: the mute and end controls, shown while a 1:1 call is in progress.
    pub(crate) fn view_call_bar(&self) -> El<'_> {
        let p = &self.pal;
        let label = if self.muted { "Unmute" } else { "Mute" };
        let body = row![pill_btn(p, label, UiMessage::Call(Msg::ToggleMute)), pill_btn(p, "End call", UiMessage::Call(Msg::End)),]
            .spacing(6)
            .align_y(Center);
        let bar = container(body).padding([5, 8]).style(move |_: &Theme| container::Style {
            background: Some(p.card.into()),
            border: iced::border::rounded(17.0),
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.15), offset: Vector::ZERO, blur_radius: 20.0 },
            ..container::Style::default()
        });
        container(bar).width(Fill).align_bottom(Fill).padding(Padding::new(8.0)).into()
    }
}

/// The messages of a call.
#[derive(Clone)]
pub enum Msg {
    /// Place a 1:1 call to `peer` in `room`, and start its audio when it connects.
    Place { room: String, peer: String },
    /// Start the audio of the current call: an incoming call the sync loop has accepted. The call is already
    /// connected or connecting; the audio waits for it.
    StartAudio,
    /// End the current call.
    End,
    /// Mute or unmute the call's microphone.
    ToggleMute,
    /// The result of starting the call's audio.
    Audio(Result<(), String>),
    /// The result of ending the call.
    Ended(Result<(), String>),
}

impl BeeperGuiApp {
    /// A call: place or accept it and start its audio when it connects, end it, or mute it.
    pub(crate) fn call(&mut self, msg: Msg) -> Task<UiMessage> {
        match msg {
            Msg::Place { room, peer } => {
                let Some(client) = self.store.read().matrix.clone() else {
                    self.status_banner = "You are not signed in".to_string();
                    return Task::none();
                };
                let mic_name = self.store.read().settings.microphone.clone();
                // The call is in progress from now on, and it begins unmuted.
                (self.in_call, self.muted) = (true, false);
                let run = async move {
                    // Open the audio devices first, so a call is not placed when the microphone or the speaker
                    // is unavailable.
                    let mic = RodioMic::open(&mic_name)?;
                    let speaker = RodioSpeaker::open()?;
                    beeper_core::call_session::place_call(client, room, peer).await?;
                    beeper_core::call_session::start_call_audio_when_connected(Box::new(mic), Box::new(speaker)).await
                };
                return Task::perform(run, |r| UiMessage::Call(Msg::Audio(r)));
            }
            Msg::StartAudio => {
                let mic_name = self.store.read().settings.microphone.clone();
                // The incoming call is in progress, and it begins unmuted.
                (self.in_call, self.muted) = (true, false);
                let run = async move {
                    let mic = RodioMic::open(&mic_name)?;
                    let speaker = RodioSpeaker::open()?;
                    beeper_core::call_session::start_call_audio_when_connected(Box::new(mic), Box::new(speaker)).await
                };
                return Task::perform(run, |r| UiMessage::Call(Msg::Audio(r)));
            }
            Msg::End => {
                let run = async { beeper_core::call_session::end_call().await };
                return Task::perform(run, |r| UiMessage::Call(Msg::Ended(r)));
            }
            Msg::ToggleMute => {
                self.muted = !self.muted;
                beeper_core::call_audio::set_muted(self.muted);
            }
            Msg::Audio(Err(e)) => self.status_banner = format!("Could not start the call audio: {e}"),
            Msg::Audio(Ok(())) => {}
            Msg::Ended(Ok(())) => (self.in_call, self.muted) = (false, false),
            Msg::Ended(Err(e)) => self.status_banner = format!("Could not end the call: {e}"),
        }
        Task::none()
    }
}
