//! A stand-in for a carrier, for tests.
//!
//! It does what a carrier's documentation says the carrier does, and
//! nothing a carrier was seen to do: nothing here was recorded from a
//! call. A test has it bring a call to a stream, speak, press keys and
//! hang up. It holds the audio it is sent, as a carrier does, and plays
//! as much of it as the test says ([`Sim::plays`]), so that what a
//! session is told was heard can be held against what the stand-in
//! played. A test that wants to say each mark back in its own time has
//! it say none by itself ([`Sim::waits_to_be_told`]).
//!
//! What it is sent has to be what the documentation shows and nothing
//! more. A carrier warns of a message it does not know, of a field it
//! does not know and of a stream that is not this one, and plays none of
//! such a message. The stand-in keeps each as a complaint
//! ([`Sim::complaints`]), and a test that sends what a carrier takes has
//! none.
//!
//! Around the stream it does the two things a carrier does first:
//! [`Ringing::form`] is what the carrier posts when it asks what to do
//! with a call, to be signed with [`Carrier::signed`], and
//! [`Answered::read`] is what it makes of the answer.

use std::collections::VecDeque;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use serde::Deserialize;
use serde_json::json;
use waveport_adapter_kit::secret::Secret;
use waveport_adapter_kit::ws::{WsConn, WsMessage, WsRequest};
use waveport_domain::event::Key;
use waveport_ports::audio::Codec;
use waveport_ports::error::PortError;

use crate::{Carrier, telnyx};

/// A key pair for Telnyx, made up for tests: the seed it signs with, and
/// the public key a server checks with, both in base64.
#[must_use]
pub fn telnyx_keys() -> (Secret, Secret) {
    let seed = [0x5a_u8; 32];
    let public = telnyx::public_of(&seed).unwrap_or_default();
    (Secret::new(STANDARD.encode(seed)), Secret::new(public))
}

/// How many bytes a sample of `codec` takes.
const fn width(codec: Codec) -> usize {
    match codec {
        Codec::Pcm(_) => 2,
        Codec::G711(_) | Codec::Opus => 1,
    }
}

/// How the caller's audio is written on a stream of the stand-in's.
const fn heard(carrier: Carrier) -> Codec {
    // Each says what it was asked to: the same as what it plays.
    carrier.spoken()
}

/// A call that a carrier has taken and asks about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ringing {
    /// The carrier's name for the call.
    pub call: String,
    /// The carrier's name for the stream it will be connected to.
    pub stream: String,
    /// The carrier's name for the account.
    pub account: String,
    /// The number that calls.
    pub from: String,
    /// The number that is called.
    pub to: String,
}

impl Ringing {
    /// The `n`th call of a test: its names are made up, in the shape a
    /// carrier's have, and its numbers are ones no telephone has.
    #[must_use]
    pub fn made_up(n: u32) -> Self {
        Self {
            call: format!("CA{n:032x}"),
            stream: format!("MZ{n:032x}"),
            account: format!("AC{:032x}", 1),
            from: "+15550100".to_owned(),
            to: "+15550101".to_owned(),
        }
    }

    /// The fields of the form the carrier posts when it asks what to do
    /// with the call, in the order it happens to write them.
    #[must_use]
    pub fn form(&self, carrier: Carrier) -> Vec<(String, String)> {
        let fields: &[(&str, &str)] = match carrier {
            Carrier::Twilio => &[
                ("Called", self.to.as_str()),
                ("To", self.to.as_str()),
                ("CallStatus", "ringing"),
                ("From", self.from.as_str()),
                ("Direction", "inbound"),
                ("AccountSid", self.account.as_str()),
                ("ApiVersion", "2010-04-01"),
                ("Caller", self.from.as_str()),
                ("CallSid", self.call.as_str()),
            ],
            // What TeXML always sends, its documentation says.
            Carrier::Telnyx => &[
                ("AccountSid", self.account.as_str()),
                ("CallSid", self.call.as_str()),
                ("CallSidLegacy", self.call.as_str()),
                ("CallerId", self.from.as_str()),
                ("CallingPartyType", "pstn"),
                ("From", self.from.as_str()),
                ("FromSipUri", "sip:+15550100@sip.example"),
                ("To", self.to.as_str()),
                ("ToSipUri", "sip:+15550101@sip.example"),
                ("ConnectionId", "1234567890123456789"),
                ("CallStatus", "ringing"),
            ],
            Carrier::Plivo => &[
                ("CallUUID", self.call.as_str()),
                ("From", self.from.as_str()),
                ("To", self.to.as_str()),
                ("CallStatus", "ringing"),
                ("Direction", "inbound"),
                ("Event", "StartApp"),
            ],
            Carrier::Vonage => &[
                ("to", self.to.as_str()),
                ("from", self.from.as_str()),
                ("endpoint_type", "phone"),
                ("uuid", self.call.as_str()),
                ("conversation_uuid", self.stream.as_str()),
                ("region_url", "https://api-us-3.vonage.com"),
            ],
            // What the Voicebot applet asks its address with.
            Carrier::Exotel => &[
                ("CallSid", self.call.as_str()),
                ("CallFrom", self.from.as_str()),
                ("CallTo", self.to.as_str()),
                ("Direction", "incoming"),
                ("Created", "Sun, 29 Nov 2026 10:00:00"),
                ("From", self.from.as_str()),
                ("To", self.to.as_str()),
                ("CurrentTime", "2026-11-29 10:00:00"),
            ],
            Carrier::Jambonz => &[
                ("call_sid", self.call.as_str()),
                ("call_id", "made-up-call-id"),
                ("application_sid", "7a1c7a6e-0000-4c4b-8f3a-6d1b0b1e0a33"),
                ("account_sid", self.account.as_str()),
                ("direction", "inbound"),
                ("from", self.from.as_str()),
                ("to", self.to.as_str()),
                ("call_status", "trying"),
            ],
        };
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }
}

/// How a carrier asks what to do with a call: its method, what follows
/// the `?` of the address it asks at, and its body with what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asks {
    /// `GET` or `POST`.
    pub method: &'static str,
    /// What the address says after its `?`, written. Empty for none.
    pub query: String,
    /// The body, written, and its `Content-Type`. Empty for none.
    pub body: String,
    /// What the body is, if there is one.
    pub content_type: Option<&'static str>,
}

/// `text` as it is written in a form or an address.
fn encoded(text: &str) -> String {
    use core::fmt::Write as _;
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
        out
    })
}

/// `fields` as a form or a query writes them.
#[must_use]
pub fn written(fields: &[(String, String)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{}={}", encoded(name), encoded(value)))
        .collect();
    fields.join("&")
}

/// `text` with what is written `%` and two hex digits put back.
fn decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        if byte == b'%' {
            out.push(u8::from_str_radix(text.get(at + 1..at + 3)?, 16).ok()?);
            at += 3;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl Ringing {
    /// How the carrier asks what to do with the call, as each does by
    /// itself or as this crate's documentation says it is set to.
    #[must_use]
    pub fn asks(&self, carrier: Carrier) -> Asks {
        let form = self.form(carrier);
        match carrier {
            Carrier::Twilio | Carrier::Telnyx | Carrier::Plivo => Asks {
                method: "POST",
                query: String::new(),
                body: written(&form),
                content_type: Some("application/x-www-form-urlencoded"),
            },
            // A GET, which is what each does when nothing says otherwise.
            Carrier::Vonage | Carrier::Exotel => Asks {
                method: "GET",
                query: written(&form),
                body: String::new(),
                content_type: None,
            },
            Carrier::Jambonz => {
                let fields: serde_json::Map<String, serde_json::Value> = form
                    .into_iter()
                    .map(|(name, value)| (name, json!(value)))
                    .collect();
                Asks {
                    method: "POST",
                    query: String::new(),
                    body: serde_json::Value::Object(fields).to_string(),
                    content_type: Some("application/json"),
                }
            }
        }
    }
}

/// What a carrier makes of the answer to a call: the stream to connect
/// it to, and what the stream is to say as it begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    /// The address of the stream.
    pub stream: String,
    /// What the stream says as it begins, in the order of the answer.
    pub parameters: Vec<(String, String)>,
}

impl Answered {
    /// Reads an answer. `None` for one that connects the call to no
    /// stream, or that a carrier could not read.
    #[must_use]
    pub fn read(carrier: Carrier, document: &str) -> Option<Self> {
        match carrier {
            Carrier::Twilio | Carrier::Telnyx => Self::read_connect(carrier, document),
            Carrier::Plivo => Self::read_plivo(document),
            Carrier::Vonage => Self::read_vonage(document),
            Carrier::Exotel => Self::read_exotel(document),
            Carrier::Jambonz => Self::read_jambonz(document),
        }
    }

    fn read_connect(carrier: Carrier, document: &str) -> Option<Self> {
        let (_, connect) = document.split_once("<Connect>")?;
        let (connect, _) = connect.split_once("</Connect>")?;
        let (_, stream) = connect.split_once("<Stream")?;
        let (opening, inside) = stream.split_once('>')?;
        let (inside, _) = inside.split_once("</Stream>")?;
        let url = attribute(opening, "url")?;
        // Telnyx plays only what a stream that is bidirectional
        // asks for, and connects again by itself unless told not
        // to: which a session would take for another call.
        let asks = |name: &str, value: &str| attribute(opening, name).as_deref() == Some(value);
        let plays = asks("bidirectionalMode", "rtp")
            && asks("bidirectionalCodec", "L16")
            && asks("bidirectionalSamplingRate", "16000")
            && asks("enableReconnect", "false");
        if carrier == Carrier::Telnyx && !plays {
            return None;
        }
        let mut parameters = Vec::new();
        for parameter in inside.split("<Parameter").skip(1) {
            let (opening, _) = parameter.split_once('>')?;
            parameters.push((attribute(opening, "name")?, attribute(opening, "value")?));
        }
        Some(Self {
            stream: url,
            parameters,
        })
    }

    fn read_plivo(document: &str) -> Option<Self> {
        let (_, stream) = document.split_once("<Stream")?;
        let (opening, inside) = stream.split_once('>')?;
        let (url, _) = inside.split_once("</Stream>")?;
        let asks = |name: &str, value: &str| attribute(opening, name).as_deref() == Some(value);
        let plays = asks("bidirectional", "true")
            && asks("keepCallAlive", "true")
            && asks("contentType", "audio/x-l16;rate=16000");
        if !plays {
            return None;
        }
        // What the stream is to say, as Plivo carries it.
        let extra = attribute(opening, "extraHeaders").unwrap_or_default();
        let parameters = extra
            .split(';')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                (name.to_owned(), value.to_owned())
            })
            .collect();
        Some(Self {
            stream: unescaped(url.trim())?,
            parameters,
        })
    }

    fn read_vonage(document: &str) -> Option<Self> {
        let ncco: serde_json::Value = serde_json::from_str(document).ok()?;
        let endpoint = ncco.pointer("/0/endpoint/0")?;
        let plays = ncco.pointer("/0/action")?.as_str()? == "connect"
            && endpoint.get("type")?.as_str()? == "websocket"
            && endpoint.get("content-type")?.as_str()? == "audio/l16;rate=16000";
        if !plays {
            return None;
        }
        let parameters = endpoint
            .get("headers")
            .and_then(serde_json::Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
            .collect();
        Some(Self {
            stream: endpoint.get("uri")?.as_str()?.to_owned(),
            parameters,
        })
    }

    fn read_exotel(document: &str) -> Option<Self> {
        let answer: serde_json::Value = serde_json::from_str(document).ok()?;
        let url = answer.get("url")?.as_str()?;
        // The name and the password go into the request for the
        // stream; what follows the `?` is what the stream says.
        let rest = url.strip_prefix("wss://")?;
        let (_, rest) = rest.split_once('@')?;
        let (place, query) = rest.split_once('?')?;
        let mut parameters = Vec::new();
        for field in query.split('&') {
            let (name, value) = field.split_once('=')?;
            parameters.push((decoded(name)?, decoded(value)?));
        }
        if !parameters
            .iter()
            .any(|(name, value)| name == "sample-rate" && value == "16000")
        {
            return None;
        }
        Some(Self {
            stream: format!("wss://{place}?{query}"),
            parameters,
        })
    }

    fn read_jambonz(document: &str) -> Option<Self> {
        let verbs: serde_json::Value = serde_json::from_str(document).ok()?;
        let listen = verbs.get(0)?;
        let plays = listen.get("verb")?.as_str()? == "listen"
            && listen.get("sampleRate")?.as_u64()? == 16_000
            && listen.pointer("/bidirectionalAudio/streaming")?.as_bool()?
            && listen.pointer("/bidirectionalAudio/sampleRate")?.as_u64()? == 16_000;
        if !plays {
            return None;
        }
        let parameters = listen
            .pointer("/metadata/waveport")
            .and_then(serde_json::Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
            .collect();
        Some(Self {
            stream: listen.get("url")?.as_str()?.to_owned(),
            parameters,
        })
    }
}

/// The value of the attribute `name` among those of an element, as it
/// reads once what stands for other characters is put back.
fn attribute(element: &str, name: &str) -> Option<String> {
    let mut rest = element;
    loop {
        let (before, after) = rest.split_once('=')?;
        let quote = after
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''))?;
        let (value, following) = after.get(1..)?.split_once(quote)?;
        if before.trim() == name {
            return unescaped(value);
        }
        rest = following;
    }
}

fn unescaped(value: &str) -> Option<String> {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let (entity, following) = after.split_once(';')?;
        out.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => return None,
        });
        rest = following;
    }
    out.push_str(rest);
    Some(out)
}

/// Something a server sent to the stand-in, which a carrier takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    /// Audio for the caller, as it was sent.
    Audio(Bytes),
    /// A place in the audio, to be said back when the caller has been
    /// played everything before it.
    Mark(String),
    /// What is held and was not played is to be discarded.
    Clear,
    /// Keys to be pressed for the caller.
    Keys(String),
}

/// What a server may send on a stream of Twilio's. A field that the
/// documentation does not show is one Twilio warns of.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
enum ToTwilio {
    Media {
        #[serde(rename = "streamSid")]
        stream: String,
        media: MediaTo,
    },
    Mark {
        #[serde(rename = "streamSid")]
        stream: String,
        mark: MarkTo,
    },
    Clear {
        #[serde(rename = "streamSid")]
        stream: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaTo {
    payload: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkTo {
    name: String,
}

/// What a server may send on a stream of Telnyx's.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
enum ToTelnyx {
    Media { media: MediaTo },
    Mark { mark: MarkTo },
    Clear {},
}

/// What a server may send on a stream of Plivo's.
#[derive(Deserialize)]
#[serde(tag = "event", deny_unknown_fields)]
enum ToPlivo {
    #[serde(rename = "playAudio")]
    Play { media: PlayTo },
    #[serde(rename = "checkpoint")]
    Checkpoint {
        #[serde(rename = "streamId")]
        stream: String,
        name: String,
    },
    #[serde(rename = "clearAudio")]
    Clear {
        #[serde(rename = "streamId")]
        stream: String,
    },
    #[serde(rename = "sendDTMF")]
    Press { dtmf: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlayTo {
    content_type: String,
    sample_rate: u32,
    payload: String,
}

/// The least audio a message to Telnyx holds: 20 ms at 16 kHz.
const TELNYX_LEAST: usize = 640;

/// What a server may send on a stream of Vonage's, as text.
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum ToVonage {
    Notify { payload: MarkTo },
    Clear {},
}

/// What a server may send on a stream of Exotel's.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
enum ToExotel {
    Media { stream_sid: String, media: MediaTo },
    Mark { stream_sid: String, mark: MarkTo },
    Clear { stream_sid: String },
}

/// What a server may send on a stream of jambonz's, as text.
#[derive(Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum ToJambonz {
    #[serde(rename = "mark")]
    Mark { data: MarkTo },
    #[serde(rename = "killAudio")]
    KillAudio {},
}

/// What a piece of audio to Exotel holds: "3,200 to 100,000 bytes, always
/// a multiple of 320".
const EXOTEL_PIECE: (usize, usize, usize) = (3_200, 100_000, 320);

/// What the stand-in holds and has not played.
#[derive(Debug)]
enum Held {
    Audio(Bytes),
    Mark(String),
}

/// A stand-in for a carrier with one call, at its end of a stream.
#[derive(Debug)]
pub struct Sim {
    carrier: Carrier,
    /// The connection, until either end closes it.
    conn: Option<WsConn>,
    ringing: Ringing,
    /// How many bytes a sample of what the caller says takes, and of
    /// what the caller is played.
    widths: (usize, usize),
    /// What the stream was given to say, as Plivo says it again with
    /// every message.
    extra: String,
    /// The number of the next message.
    sequence: u64,
    /// The number of the next piece of the caller's audio.
    chunk: u64,
    /// How many samples the caller has said.
    said: u64,
    /// What it was sent and has not played, in the order it was sent.
    held: VecDeque<Held>,
    /// Whether it says a mark back when the caller has been played
    /// everything before it, as a carrier does.
    by_itself: bool,
    /// The marks it has to say back and has not yet.
    owed: VecDeque<String>,
    /// What it was sent and has not yet told whoever asks.
    taken: Option<Sent>,
    complaints: Vec<String>,
}

impl Sim {
    /// Connects to the stream at `url` as the carrier does once a call
    /// was answered with it, with `headers`, and says nothing yet.
    ///
    /// # Errors
    ///
    /// The stream could not be connected to.
    pub async fn connects(
        carrier: Carrier,
        url: &str,
        headers: &[(&str, &str)],
        ringing: Ringing,
    ) -> Result<Self, PortError> {
        let request = WsRequest {
            headers,
            ..WsRequest::new(url)
        };
        let conn = WsConn::connect(request).await?;
        Ok(Self {
            carrier,
            conn: Some(conn),
            ringing,
            widths: (width(heard(carrier)), width(carrier.spoken())),
            extra: String::new(),
            sequence: 1,
            chunk: 1,
            said: 0,
            held: VecDeque::new(),
            by_itself: true,
            owed: VecDeque::new(),
            taken: None,
            complaints: Vec::new(),
        })
    }

    /// Connects to the stream at `url` and begins the call on it, with
    /// `parameters` for what its answer gave the stream to say.
    ///
    /// # Errors
    ///
    /// The stream could not be connected to, or dropped.
    pub async fn brings(
        carrier: Carrier,
        url: &str,
        ringing: Ringing,
        parameters: &[(String, String)],
    ) -> Result<Self, PortError> {
        let mut sim = Self::connects(carrier, url, &[], ringing).await?;
        sim.begins(parameters).await?;
        Ok(sim)
    }

    /// The call it brings.
    #[must_use]
    pub const fn ringing(&self) -> &Ringing {
        &self.ringing
    }

    /// From here on it says no mark back by itself, which no carrier
    /// does: for a test that says each one back in its own time
    /// ([`echoes`](Self::echoes)). What it is sent is held as before.
    pub const fn waits_to_be_told(&mut self) {
        self.by_itself = false;
    }

    /// The caller has been played up to the mark `name`, or it was
    /// thrown away: it is to be said back, unless the test does that
    /// itself.
    fn reached(&mut self, name: String) {
        if self.by_itself {
            self.owed.push_back(name);
        }
    }

    /// Says back the marks that are owed. One that is being said when
    /// whoever waits gives up is on its way, and the rest are said the
    /// next time.
    async fn settles(&mut self) -> Result<(), PortError> {
        while let Some(name) = self.owed.pop_front() {
            self.echoes(&name).await?;
        }
        Ok(())
    }

    fn numbered(&mut self) -> String {
        self.number().to_string()
    }

    /// The number of the next message, as Plivo writes it.
    const fn number(&mut self) -> u64 {
        let number = self.sequence;
        self.sequence += 1;
        number
    }

    /// Says that the stream is there, and that the audio of the call
    /// begins.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub async fn begins(&mut self, parameters: &[(String, String)]) -> Result<(), PortError> {
        let named: serde_json::Map<String, serde_json::Value> = parameters
            .iter()
            .map(|(name, value)| (name.clone(), json!(value)))
            .collect();
        let start = match self.carrier {
            Carrier::Twilio => {
                let hello = json!({"event": "connected", "protocol": "Call", "version": "1.0.0"});
                self.tells(hello.to_string()).await?;
                json!({
                    "event": "start",
                    "sequenceNumber": self.numbered(),
                    "start": {
                        "accountSid": self.ringing.account,
                        "streamSid": self.ringing.stream,
                        "callSid": self.ringing.call,
                        "tracks": ["inbound"],
                        "mediaFormat": {"encoding": "audio/x-mulaw", "sampleRate": 8000, "channels": 1},
                        "customParameters": named,
                    },
                    "streamSid": self.ringing.stream,
                })
            }
            Carrier::Telnyx => {
                let hello = json!({"event": "connected", "version": "1.0.0"});
                self.tells(hello.to_string()).await?;
                json!({
                    "event": "start",
                    "sequence_number": self.numbered(),
                    "start": {
                        "user_id": "3e6f995f-85f7-4705-9741-53b116d28237",
                        "call_control_id": format!("v3:{}", self.ringing.call),
                        "call_session_id": "d2a2f9a6-1a1d-11ee-be7b-02420a0d7e68",
                        "from": self.ringing.from,
                        "to": self.ringing.to,
                        "custom_parameters": named,
                        "media_format": {"encoding": "L16", "sample_rate": 16000, "channels": 1},
                    },
                    "stream_id": self.ringing.stream,
                })
            }
            Carrier::Plivo => {
                // Plivo has no hello: the first message begins the call.
                self.extra = parameters
                    .iter()
                    .map(|(name, value)| format!("{name}={value}"))
                    .collect::<Vec<_>>()
                    .join(";");
                json!({
                    "event": "start",
                    "sequenceNumber": self.number(),
                    "start": {
                        "callId": self.ringing.call,
                        "streamId": self.ringing.stream,
                        "accountId": self.ringing.account,
                        "tracks": ["inbound"],
                        "mediaFormat": {"encoding": "audio/x-l16", "sampleRate": 16000},
                    },
                    "extra_headers": self.extra,
                })
            }
            // What the stream was given to say, beside Vonage's own.
            Carrier::Vonage => {
                let mut connected = named;
                connected.insert("event".to_owned(), json!("websocket:connected"));
                connected.insert("content-type".to_owned(), json!("audio/l16;rate=16000"));
                serde_json::Value::Object(connected)
            }
            Carrier::Exotel => {
                self.tells(json!({"event": "connected"}).to_string())
                    .await?;
                json!({
                    "event": "start",
                    "sequence_number": self.numbered(),
                    "stream_sid": self.ringing.stream,
                    "start": {
                        "stream_sid": self.ringing.stream,
                        "call_sid": self.ringing.call,
                        "account_sid": self.ringing.account,
                        "from": self.ringing.from,
                        "to": self.ringing.to,
                        "custom_parameters": named,
                        "media_format": {"encoding": "audio/x-raw", "sample_rate": "16000", "bit_rate": "16"},
                    },
                })
            }
            // What is known of the call, and the verb's metadata beside
            // it.
            Carrier::Jambonz => json!({
                "callSid": self.ringing.call,
                "direction": "inbound",
                "from": self.ringing.from,
                "to": self.ringing.to,
                "callId": "made-up-call-id",
                "callStatus": "in-progress",
                "accountSid": self.ringing.account,
                "applicationSid": "7a1c7a6e-0000-4c4b-8f3a-6d1b0b1e0a33",
                "sampleRate": 16000,
                "mixType": "mono",
                "waveport": named,
            }),
        };
        self.tells(start.to_string()).await
    }

    /// The caller says `audio`, which the carrier sends as one message.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub async fn says(&mut self, audio: &[u8]) -> Result<(), PortError> {
        let chunk = self.chunk;
        self.chunk += 1;
        let samples = (audio.len() / self.widths.0) as u64;
        let before = self.said;
        self.said += samples;
        let payload = STANDARD.encode(audio);
        let media = match self.carrier {
            Carrier::Twilio => json!({
                "event": "media",
                "sequenceNumber": self.numbered(),
                "media": {
                    "track": "inbound",
                    "chunk": chunk.to_string(),
                    // Where it begins, in milliseconds since the stream did.
                    "timestamp": (before / 8).to_string(),
                    "payload": payload,
                },
                "streamSid": self.ringing.stream,
            }),
            Carrier::Telnyx => json!({
                "event": "media",
                "sequence_number": self.numbered(),
                "media": {
                    "track": "inbound",
                    "chunk": chunk.to_string(),
                    // The timestamp of the audio, in samples.
                    "timestamp": before.to_string(),
                    "payload": payload,
                },
                "stream_id": self.ringing.stream,
            }),
            Carrier::Plivo => json!({
                "event": "media",
                "sequenceNumber": self.number(),
                "streamId": self.ringing.stream,
                "media": {
                    "track": "inbound",
                    // A time of day, in milliseconds.
                    "timestamp": (1_705_312_200_000 + before / 16).to_string(),
                    "chunk": chunk,
                    "payload": payload,
                },
                "extra_headers": self.extra,
            }),
            // Bytes, as they are.
            Carrier::Vonage | Carrier::Jambonz => {
                return self.tells_bytes(Bytes::copy_from_slice(audio)).await;
            }
            Carrier::Exotel => json!({
                "event": "media",
                "sequence_number": self.numbered(),
                "stream_sid": self.ringing.stream,
                "media": {
                    "chunk": chunk,
                    // Milliseconds since the stream began.
                    "timestamp": (before / 16).to_string(),
                    "payload": payload,
                },
            }),
        };
        self.tells(media.to_string()).await
    }

    /// The caller presses a key.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub async fn presses(&mut self, key: Key) -> Result<(), PortError> {
        let digit = key.as_char().to_string();
        let pressed = match self.carrier {
            Carrier::Twilio => json!({
                "event": "dtmf",
                "streamSid": self.ringing.stream,
                "sequenceNumber": self.numbered(),
                "dtmf": {"track": "inbound", "digit": digit},
            }),
            Carrier::Telnyx => json!({
                "event": "dtmf",
                "stream_id": self.ringing.stream,
                "occurred_at": "2026-11-29T08:54:19.698408Z",
                "sequence_number": self.numbered(),
                "dtmf": {"digit": digit},
            }),
            Carrier::Plivo => json!({
                "event": "dtmf",
                "sequenceNumber": self.number(),
                "streamId": self.ringing.stream,
                "dtmf": {"track": "inbound", "digit": digit, "timestamp": "1705312250000"},
                "extra_headers": self.extra,
            }),
            Carrier::Vonage => json!({"event": "websocket:dtmf", "digit": digit, "duration": 260}),
            Carrier::Exotel => json!({
                "event": "dtmf",
                "sequence_number": self.numbered(),
                "stream_sid": self.ringing.stream,
                "dtmf": {"digit": digit, "duration": "100"},
            }),
            Carrier::Jambonz => json!({"event": "dtmf", "dtmf": digit, "duration": "1600"}),
        };
        self.tells(pressed.to_string()).await
    }

    /// Says a mark back, whatever is held: as a carrier does when the
    /// caller has been played everything before it.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub async fn echoes(&mut self, name: &str) -> Result<(), PortError> {
        let mark = match self.carrier {
            Carrier::Twilio => json!({
                "event": "mark",
                "sequenceNumber": self.numbered(),
                "streamSid": self.ringing.stream,
                "mark": {"name": name},
            }),
            Carrier::Telnyx => json!({
                "event": "mark",
                "sequence_number": self.numbered(),
                "stream_id": self.ringing.stream,
                "mark": {"name": name},
            }),
            Carrier::Plivo => json!({
                "event": "playedStream",
                "sequenceNumber": self.number(),
                "streamId": self.ringing.stream,
                "name": name,
            }),
            Carrier::Vonage => json!({"event": "websocket:notify", "payload": {"name": name}}),
            Carrier::Exotel => json!({
                "event": "mark",
                "sequence_number": self.numbered(),
                "stream_sid": self.ringing.stream,
                "mark": {"name": name},
            }),
            Carrier::Jambonz => json!({"type": "mark", "data": {"name": name, "event": "playout"}}),
        };
        self.tells(mark.to_string()).await
    }

    /// Says `text` as it is, which may be nothing a carrier says.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub async fn tells(&mut self, text: String) -> Result<(), PortError> {
        match self.conn.as_mut() {
            Some(conn) => conn.send_text(text).await,
            None => Err(gone()),
        }
    }

    /// Sends bytes that are no text, which no carrier does.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub async fn tells_bytes(&mut self, bytes: Bytes) -> Result<(), PortError> {
        match self.conn.as_mut() {
            Some(conn) => conn.send_binary(bytes).await,
            None => Err(gone()),
        }
    }

    /// The next thing the server sends that a carrier takes. What it
    /// takes is held as a carrier holds it: audio until it is played, a
    /// mark until the audio before it has been, and a mark with nothing
    /// before it is said back at once. `None` when the server has closed
    /// the stream, which is how a session ends a call.
    ///
    /// Whoever gives up waiting for this loses nothing: a message is
    /// taken whole or not at all.
    ///
    /// # Errors
    ///
    /// The connection dropped.
    pub async fn next(&mut self) -> Result<Option<Sent>, PortError> {
        loop {
            // What a message owes is said back before the message is
            // told of: whoever gave up waiting while that was done
            // finds it here.
            self.settles().await?;
            if let Some(sent) = self.taken.take() {
                return Ok(Some(sent));
            }
            let Some(conn) = self.conn.as_mut() else {
                return Ok(None);
            };
            let text = match conn.next().await {
                Ok(Some(WsMessage::Text(text))) => text,
                Ok(Some(WsMessage::Binary(bytes))) => {
                    // Audio, to a carrier that takes it so: samples of two
                    // bytes.
                    let takes = matches!(self.carrier, Carrier::Vonage | Carrier::Jambonz);
                    if !takes || bytes.len() % 2 != 0 {
                        self.complaints
                            .push("a message of bytes that is no audio".to_owned());
                        continue;
                    }
                    self.held.push_back(Held::Audio(bytes.clone()));
                    self.taken = Some(Sent::Audio(bytes));
                    continue;
                }
                Ok(None) => {
                    self.conn = None;
                    return Ok(None);
                }
                Err(error) => {
                    self.conn = None;
                    return Err(error);
                }
            };
            let Some(sent) = self.taken(text.as_str()) else {
                continue;
            };
            match &sent {
                Sent::Audio(audio) => self.held.push_back(Held::Audio(audio.clone())),
                Sent::Mark(name) if self.held.is_empty() => self.reached(name.clone()),
                Sent::Mark(name) => self.held.push_back(Held::Mark(name.clone())),
                Sent::Clear => {
                    // Everything goes, and every mark that goes is said
                    // back.
                    for held in core::mem::take(&mut self.held) {
                        if let Held::Mark(name) = held {
                            self.reached(name);
                        }
                    }
                }
                Sent::Keys(_) => {}
            }
            self.taken = Some(sent);
        }
    }

    /// What a message says, if it is one a carrier takes. One that is
    /// not is complained of.
    fn taken(&mut self, text: &str) -> Option<Sent> {
        let read = match self.carrier {
            Carrier::Twilio => Self::taken_by_twilio(text),
            Carrier::Telnyx => Self::taken_by_telnyx(text),
            Carrier::Plivo => Self::taken_by_plivo(text),
            Carrier::Vonage => Self::taken_by_vonage(text),
            Carrier::Exotel => Self::taken_by_exotel(text),
            Carrier::Jambonz => Self::taken_by_jambonz(text),
        };
        let (stream, sent) = match read {
            Ok(read) => read,
            Err(complaint) => {
                self.complaints.push(complaint);
                return None;
            }
        };
        if let Some(stream) = stream
            && stream != self.ringing.stream
        {
            self.complaints.push(format!(
                "a message for the stream {stream}, which is not this one"
            ));
            return None;
        }
        Some(sent)
    }

    /// What a message says, and the stream it names, or what a carrier
    /// would complain of it. What the parser says of one names the
    /// field, and holds nothing of the audio.
    fn taken_by_twilio(text: &str) -> Result<(Option<String>, Sent), String> {
        let not_taken = |error| format!("a message a carrier does not take: {error}");
        Ok(
            match serde_json::from_str::<ToTwilio>(text).map_err(not_taken)? {
                ToTwilio::Media { stream, media } => {
                    (Some(stream), Sent::Audio(audio_of(&media.payload)?))
                }
                ToTwilio::Mark { stream, mark } => (Some(stream), Sent::Mark(mark.name)),
                ToTwilio::Clear { stream } => (Some(stream), Sent::Clear),
            },
        )
    }

    fn taken_by_telnyx(text: &str) -> Result<(Option<String>, Sent), String> {
        let not_taken = |error| format!("a message a carrier does not take: {error}");
        Ok(
            match serde_json::from_str::<ToTelnyx>(text).map_err(not_taken)? {
                ToTelnyx::Media { media } => {
                    let audio = audio_of(&media.payload)?;
                    if audio.len() < TELNYX_LEAST {
                        return Err(format!("audio of {} bytes, less than 20 ms", audio.len()));
                    }
                    (None, Sent::Audio(audio))
                }
                ToTelnyx::Mark { mark } => (None, Sent::Mark(mark.name)),
                ToTelnyx::Clear {} => (None, Sent::Clear),
            },
        )
    }

    fn taken_by_vonage(text: &str) -> Result<(Option<String>, Sent), String> {
        let not_taken = |error| format!("a message a carrier does not take: {error}");
        Ok(
            match serde_json::from_str::<ToVonage>(text).map_err(not_taken)? {
                ToVonage::Notify { payload } => (None, Sent::Mark(payload.name)),
                ToVonage::Clear {} => (None, Sent::Clear),
            },
        )
    }

    fn taken_by_exotel(text: &str) -> Result<(Option<String>, Sent), String> {
        let not_taken = |error| format!("a message a carrier does not take: {error}");
        Ok(
            match serde_json::from_str::<ToExotel>(text).map_err(not_taken)? {
                ToExotel::Media { stream_sid, media } => {
                    let audio = audio_of(&media.payload)?;
                    let (least, most, multiple) = EXOTEL_PIECE;
                    if audio.len() < least || audio.len() > most || audio.len() % multiple != 0 {
                        return Err(format!(
                            "audio of {} bytes, not a piece Exotel takes",
                            audio.len()
                        ));
                    }
                    (Some(stream_sid), Sent::Audio(audio))
                }
                ToExotel::Mark { stream_sid, mark } => (Some(stream_sid), Sent::Mark(mark.name)),
                ToExotel::Clear { stream_sid } => (Some(stream_sid), Sent::Clear),
            },
        )
    }

    fn taken_by_jambonz(text: &str) -> Result<(Option<String>, Sent), String> {
        let not_taken = |error| format!("a message a carrier does not take: {error}");
        Ok(
            match serde_json::from_str::<ToJambonz>(text).map_err(not_taken)? {
                ToJambonz::Mark { data } => (None, Sent::Mark(data.name)),
                ToJambonz::KillAudio {} => (None, Sent::Clear),
            },
        )
    }

    fn taken_by_plivo(text: &str) -> Result<(Option<String>, Sent), String> {
        let not_taken = |error| format!("a message a carrier does not take: {error}");
        Ok(
            match serde_json::from_str::<ToPlivo>(text).map_err(not_taken)? {
                ToPlivo::Play { media } => {
                    // It is to be what the stream carries.
                    if media.content_type != "audio/x-l16" || media.sample_rate != 16_000 {
                        return Err(format!(
                            "audio of {} at {} Hz on a stream of audio/x-l16 at 16000 Hz",
                            media.content_type, media.sample_rate
                        ));
                    }
                    (None, Sent::Audio(audio_of(&media.payload)?))
                }
                ToPlivo::Checkpoint { stream, name } => (Some(stream), Sent::Mark(name)),
                ToPlivo::Clear { stream } => (Some(stream), Sent::Clear),
                ToPlivo::Press { dtmf } => {
                    let keys =
                        !dtmf.is_empty() && dtmf.chars().all(|key| Key::from_char(key).is_some());
                    if !keys {
                        return Err(format!("keys that are not keys: {dtmf:?}"));
                    }
                    (None, Sent::Keys(dtmf))
                }
            },
        )
    }

    /// The caller is played up to `samples` samples of what is held, and
    /// every mark that is reached is said back. Returns what was played.
    ///
    /// # Errors
    ///
    /// The connection is gone, so a mark cannot be said back.
    pub async fn plays(&mut self, samples: usize) -> Result<Bytes, PortError> {
        let mut left = samples.saturating_mul(self.widths.1);
        let mut played = Vec::new();
        loop {
            match self.held.pop_front() {
                Some(Held::Mark(name)) => self.reached(name),
                Some(Held::Audio(mut audio)) if left > 0 => {
                    let now = audio.split_to(left.min(audio.len()));
                    left -= now.len();
                    played.extend_from_slice(&now);
                    if !audio.is_empty() {
                        self.held.push_front(Held::Audio(audio));
                    }
                }
                Some(audio) => {
                    self.held.push_front(audio);
                    break;
                }
                None => break,
            }
        }
        self.settles().await?;
        Ok(played.into())
    }

    /// How many samples it holds that the caller has not been played.
    #[must_use]
    pub fn holds(&self) -> usize {
        let bytes: usize = self
            .held
            .iter()
            .map(|held| match held {
                Held::Audio(audio) => audio.len(),
                Held::Mark(_) => 0,
            })
            .sum();
        bytes / self.widths.1
    }

    /// What it was sent that a carrier warns of and does not take.
    #[must_use]
    pub fn complaints(&self) -> &[String] {
        &self.complaints
    }

    /// The carrier says that the call is over, and leaves the stream
    /// open for the server to close.
    ///
    /// # Errors
    ///
    /// The connection is gone.
    pub async fn stops(&mut self) -> Result<(), PortError> {
        let stop = match self.carrier {
            Carrier::Twilio => json!({
                "event": "stop",
                "sequenceNumber": self.numbered(),
                "stop": {"accountSid": self.ringing.account, "callSid": self.ringing.call},
                "streamSid": self.ringing.stream,
            }),
            Carrier::Telnyx => json!({
                "event": "stop",
                "sequence_number": self.numbered(),
                "stream_id": self.ringing.stream,
                "stop": {"call_control_id": format!("v3:{}", self.ringing.call)},
            }),
            // The documentation shows none: this is what Plivo's own
            // simulator of a carrier says.
            Carrier::Plivo => json!({"event": "stop"}),
            Carrier::Exotel => json!({
                "event": "stop",
                "sequence_number": self.numbered(),
                "stream_sid": self.ringing.stream,
                "stop": {
                    "call_sid": self.ringing.call,
                    "account_sid": self.ringing.account,
                    "reason": "callended",
                },
            }),
            // These say nothing: they close the stream.
            Carrier::Vonage | Carrier::Jambonz => return Ok(()),
        };
        self.tells(stop.to_string()).await
    }

    /// The caller hangs up: the carrier says that the call is over, and
    /// closes the stream.
    ///
    /// # Errors
    ///
    /// The connection was gone already.
    pub async fn hangs_up(&mut self) -> Result<(), PortError> {
        self.stops().await?;
        if let Some(conn) = self.conn.take() {
            conn.close().await;
        }
        Ok(())
    }

    /// The stream is closed without a word, as when a carrier is gone.
    pub async fn drops(&mut self) {
        if let Some(conn) = self.conn.take() {
            conn.close().await;
        }
    }
}

/// Audio written in base64, or what a carrier would complain of it.
fn audio_of(payload: &str) -> Result<Bytes, String> {
    STANDARD
        .decode(payload)
        .map(Bytes::from)
        .map_err(|_| "audio that is not written in base64".to_owned())
}

fn gone() -> PortError {
    PortError::transient("the stream is closed")
}

#[cfg(test)]
mod tests {
    use super::{Answered, Ringing};
    use crate::Carrier;

    #[test]
    fn an_answer_is_read_as_a_carrier_reads_it() {
        let document = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Response>\n  <Connect>\n",
            "    <Stream url='wss://voice.example/stream'>\n",
            "      <Parameter value=\"a&lt;b &amp; &quot;c&quot; &apos;d&apos; &gt;\" name=\"note\" />\n",
            "      <Parameter name=\"once\" value=\"a-made-up-ticket\"/>\n",
            "    </Stream>\n  </Connect>\n</Response>\n",
        );
        let answered = Answered::read(Carrier::Twilio, document).unwrap();
        assert_eq!(answered.stream, "wss://voice.example/stream");
        let parameters: Vec<(&str, &str)> = answered
            .parameters
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            parameters,
            [("note", "a<b & \"c\" 'd' >"), ("once", "a-made-up-ticket")]
        );
        for none in [
            "",
            "<Response><Say>Hello.</Say></Response>",
            // A stream that is only started is not one a call is
            // connected to.
            "<Response><Start><Stream url=\"wss://voice.example/stream\"></Stream></Start></Response>",
            "<Response><Connect><Stream></Stream></Connect></Response>",
            "<Response><Connect><Stream url=\"wss://voice.example/&what;\"></Stream></Connect></Response>",
            "<Response><Connect><Stream url=\"wss://voice.example/stream\">",
        ] {
            assert_eq!(Answered::read(Carrier::Twilio, none), None, "{none}");
        }
    }

    #[test]
    fn a_call_that_is_made_up_has_the_shape_of_a_carrier_s() {
        let (first, second) = (Ringing::made_up(1), Ringing::made_up(2));
        assert_ne!(first.call, second.call);
        assert_ne!(first.stream, second.stream);
        for (name, begins) in [
            (&first.call, "CA"),
            (&first.stream, "MZ"),
            (&first.account, "AC"),
        ] {
            assert!(name.starts_with(begins) && name.len() == 34, "{name}");
        }
        let form = first.form(Carrier::Twilio);
        let field = |name: &str| {
            let found = form.iter().find(|(known, _)| known == name);
            found.map(|(_, value)| value.as_str())
        };
        assert_eq!(field("CallSid"), Some(first.call.as_str()));
        assert_eq!(field("AccountSid"), Some(first.account.as_str()));
        assert_eq!(field("From"), Some("+15550100"));
        assert_eq!(field("To"), Some("+15550101"));
    }
}
