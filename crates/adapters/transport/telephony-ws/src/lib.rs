//! A session whose far end is a telephone call that a carrier streams
//! over a WebSocket.
//!
//! Stability: experimental
//!
//! A carrier that takes a call asks an address of the application what
//! to do with it. The answer connects the call to a WebSocket, and the
//! carrier sends the caller's audio over it and plays what it is sent.
//! This crate is that end of the WebSocket as a transport, and the two
//! things around it that are a carrier's own: the document a call is
//! answered with, and the check that a request is the carrier's.
//!
//! **It has not been held against a carrier yet.** Everything here was
//! written from the carriers' documentation, as read on the day each
//! module names, and is tested against a stand-in that does what the
//! documentation says a carrier does ([`sim`]). The first call through
//! a real carrier is what will show where the two differ. That call is
//! left to whoever has an account: the repository's `CONTRIBUTING.md`
//! says what it is to find out and how to report it.
//!
//! # The carriers
//!
//! | | Audio | What was played | Discarding | Keys out | A request is the carrier's when |
//! |---|---|---|---|---|---|
//! | [`Carrier::Twilio`] | G.711 µ-law at 8 kHz | a mark where a response begins and after every frame of it, which the carrier says back when it has played up to there | `clear` | tones in the audio | it is signed with the account's token (HMAC-SHA1 over the address and the fields of the form) |
//! | [`Carrier::Telnyx`] | 16-bit samples at 16 kHz to the caller; from the caller what the stream says it sends, which is that or G.711 at 8 kHz | the same, with Telnyx's `mark` | `clear` | tones in the audio | it is signed with the account's Ed25519 key, over the time it was signed and its body, or the address of its stream, and was signed in the last five minutes |
//! | [`Carrier::Plivo`] | 16-bit samples at 16 kHz, both ways | the same, with Plivo's `checkpoint`, said back as `playedStream` | `clearAudio` | a message on the stream (`sendDTMF`) | it is signed with the account's token (HMAC-SHA256 over the address, the fields of the form and a number used once) |
//! | [`Carrier::Vonage`] | 16-bit samples at 16 kHz, both ways, in messages of bytes | `notify`, said back as `websocket:notify` | `clear` | tones in the audio | it holds a JWT signed with the account's signature secret (HS256), made in the last five minutes, with the hash of its body |
//! | [`Carrier::Exotel`] | 16-bit samples at 16 kHz, both ways, in pieces of 100 ms or more | marks, after each piece | `clear` | tones in the audio | it comes with the name and the password the daemon was given (Basic): Exotel signs nothing |
//! | [`Carrier::Jambonz`] | 16-bit samples at 16 kHz, both ways, in messages of bytes | `mark`, said back as `playout` | `killAudio` | tones in the audio | it is signed with the account's webhook secret (HMAC-SHA256 over the time and the body), in the last five minutes; its stream comes with the secret |
//!
//! # What the documentation taught
//!
//! Twilio, read on 17 November 2026:
//!
//! - **The audio is that of a telephone and nothing else.** µ-law at
//!   8 kHz, one channel, both ways, as text messages that hold it in
//!   base64. A stream that says it carries anything else is not taken.
//! - **A mark is how a server learns what was played.** A mark is a name
//!   put after some audio, and the carrier says it back when the caller
//!   has been played everything before it. The transport puts one where
//!   a response begins and one after every frame of it, named by the
//!   response and by how much of it was sent (`r3.160`, and `r3.480.end`
//!   for the last), so a session knows when the caller began to hear a
//!   response and how far, to within a frame.
//! - **A discard empties everything and says back every mark it throws
//!   away.** Those are not audio that was played, so no mark of the
//!   response that was discarded, or of one before it, is believed from
//!   then on. What the caller had heard is what the last mark before the
//!   discard said: a mark that was on its way back when the discard was
//!   sent cannot be told from one that was thrown away, so what was
//!   heard may be a few frames more than is known, and is never less.
//! - **Keys arrive as messages and cannot be sent as such.** A key the
//!   session presses is a tone in its audio ([`KeysOut::Tones`]).
//! - **The address of a stream carries nothing after a `?`.** What a
//!   stream is to say as it begins goes into the answer as parameters,
//!   which the carrier says back in its first message
//!   ([`Started::parameters`]). That is how a server knows which call a
//!   stream is of without trusting the address it was asked at.
//! - **A request is signed, and nothing in it says when.** The
//!   signature is over the address and the fields, with no time and no
//!   number that is used once: a request that was signed once is good
//!   again. Whoever answers calls remembers the calls it answered
//!   ([`Started::call`]), and gives a stream something that is good
//!   once.
//! - **What is not written down.** How the request for a stream is
//!   signed is described in one sentence: a stroke may have to be added
//!   to its address. So [`Carrier::verify`] tries the address in each
//!   way it may have been signed, with and without its port, with and
//!   without that stroke, and for a stream as a `wss` and as an `https`
//!   address. What becomes of a field that a form gives twice is not
//!   written down either. Whether a mark after every frame is more
//!   than the carrier likes is not known.
//! - **Not taken:** a request that was signed with a key of its own in
//!   place of the account's token, which an account can turn on, is
//!   refused and said to be that.
//!
//! Telnyx, read on 29 November 2026: "Media Streaming", "Stream call
//! media over WebSocket", the TeXML verbs `<Stream>` and `<Connect>`,
//! "TeXML instruction fetching", and how webhooks are signed.
//!
//! - **The audio to the caller is asked for in the answer**, as 16-bit
//!   samples at 16 kHz (`bidirectionalMode="rtp"`, `bidirectionalCodec=
//!   "L16"`, `bidirectionalSamplingRate="16000"`). **That is from a
//!   sample of Telnyx's and from the page on media streaming, not from
//!   the reference of `<Stream>`, which lists no L16.** What the caller
//!   says arrives as the stream's first message says it does: the same,
//!   or G.711 at 8 kHz, and nothing else is taken.
//! - **The samples are little-endian** only by a tutorial of Telnyx's,
//!   which says so of its L16 "despite the name". The reference says
//!   nothing of it.
//! - **A message of audio holds 20 ms of it or more.** A frame that is
//!   shorter, the last of a response, is made up to 20 ms with silence,
//!   and its mark says what of it was the response's.
//! - **A stream that drops is not come back to** here: Telnyx would
//!   connect again by itself, and the answer says it is not to
//!   (`enableReconnect="false"`), since a session takes a stream that
//!   ends for a call that is over.
//! - **The stream names the call by another name than the request
//!   that asked about it** (`call_control_id`, against `CallSid`). So
//!   the answer gives the stream the name it was asked about, and the
//!   account, as parameters of its own, and the stream says them back.
//! - **A request is signed with the time it was signed.** The signature
//!   is Ed25519, over the time and the body; for a stream, over the time
//!   and its address. One signed more than five minutes from now, either
//!   way, is not taken. **Whether the request that asks what to do with
//!   a call is signed at all is not written down**: it is refused if it
//!   is not. It is asked for here as a form that is posted, which a
//!   TeXML application is set to; by itself it would be asked with a GET.
//! - **Keys cannot be sent on the stream.** A key the session presses
//!   is a tone in its audio, until a request to Telnyx's API presses it.
//!
//! Plivo, read on 29 November 2026: the XML element `<Stream>`, the
//! guide and the reference of audio streaming, "Signature validation",
//! and, where those do not say, the code of Plivo's own libraries.
//!
//! - **The audio is 16-bit samples at 16 kHz, both ways**
//!   (`contentType="audio/x-l16;rate=16000"`), and **little-endian only
//!   by what Plivo's simulator of a carrier sends**: the documentation
//!   says nothing of it.
//! - **A checkpoint is a mark**, and is said back as `playedStream` when
//!   the caller has been played everything before it. What a discard
//!   does with the checkpoints it throws away is not written down: none
//!   of a response that was discarded is believed either way.
//! - **What a stream is to say goes into `extraHeaders`**, for which the
//!   documentation names only letters and digits, and two separators.
//!   So a value is written as the hex digits of its bytes, pairs are
//!   separated by `;`, and both separators are read.
//! - **A request is signed with a number used once**, HMAC-SHA256 over
//!   the address, the fields of its form and that number. The exact
//!   string is only in Plivo's libraries, and is what is checked here.
//!   The request for a stream is signed too, over its address; how
//!   changed on 23 November 2026, and both ways are taken.
//! - **The request that asks about a call names no account.** The
//!   signature is what says whose it is.
//!
//! Vonage, read on 29 November 2026: the page on the WebSocket in the
//! concepts of the Voice API, the NCCO reference of `connect`, the
//! webhook reference, and how signed webhooks are decoded.
//!
//! - **The audio is messages of bytes**, 16-bit samples, little-endian,
//!   at the rate the NCCO asks for (`audio/l16;rate=16000`), and the
//!   rest is JSON in messages of text. **How long a message of audio may
//!   be is not written down**: frames of 20 ms are sent.
//! - **The first message names no call.** It holds what the NCCO gave the
//!   stream to say, beside its own fields, so the answer gives it the
//!   call too, as Telnyx's does.
//! - **A webhook is signed with a JWT** (HS256, the account's signature
//!   secret), which says when it was made and the hash of its body. The
//!   NCCO asks for the same on the request for the stream
//!   (`authorization: {"type": "vonage"}`). How the hash is written is not
//!   written down: hex is taken.
//! - **Keys can be sent only through its REST API**, which is not here:
//!   a key is a tone in the audio. A caller who hangs up closes the
//!   stream, with no message before it.
//!
//! Exotel, read on 29 November 2026: "WebSocket protocol" of
//! AgentStream, the article on the Voicebot applet, and the page of the
//! applet on its documentation site.
//!
//! - **The applet asks for the address of its stream with a `GET`**, and
//!   is answered with JSON that names it. What the stream is to say goes
//!   into that address, at most three and 256 characters, and comes back
//!   in `start`.
//! - **Exotel signs nothing.** It says a name and a password where the
//!   address it is given holds them (`wss://name:password@…`), and its
//!   documentation offers an allow-list of its addresses besides, which
//!   is for whatever stands in front of the daemon. **That it says them
//!   on the `GET` that asks for the address is not written down.**
//! - **A piece of audio to it is 3,200 to 100,000 bytes, a multiple of
//!   320**: at 16 kHz, 100 ms or more. Frames are gathered into pieces
//!   of that, and the last of a response is made up with silence, so
//!   what is told of what was played is to within a piece, and a discard
//!   comes as late as a piece.
//! - **Keys cannot be sent**, so a key is a tone in the audio.
//!
//! jambonz, read on 29 November 2026: the verb `listen`, the call
//! webhook, and "Securing HTTP endpoints"; where those do not say, the
//! source of its feature server and of its Node library.
//!
//! - **The audio is messages of bytes**, 16-bit samples at the rate the
//!   verb asks for, and its order of bytes is not written down. The rest
//!   is JSON in messages of text: the first holds what is known of the
//!   call, with the verb's `metadata` beside it, which could take the
//!   place of what jambonz says; so what the stream is to say is given
//!   under one name of this crate's.
//! - **A webhook is signed** with the account's webhook secret: the
//!   header, the text that is signed and the five minutes are only in its
//!   source. The stream is asked for with a name and a password, and the
//!   password given is that secret, which jambonz holds already.
//! - **When the stream is over jambonz asks what follows**, and is told
//!   that the call ends (`hangup`). Its stream is asked for with the
//!   subprotocol its library names, where it asks for one.
//! - **Keys can be sent only through its REST API**, which is not here:
//!   a key is a tone in the audio.
//!
//! # For a server
//!
//! ```text
//! // The carrier asks what to do with a call.
//! carrier.verify(&key, &asked)?;
//! let about = carrier.asks_about(&asked.form)?;
//! let answer = carrier.answer("wss://voice.example/stream", about, &key, &[("once", ticket)])?;
//! // ... answer.body is the answer, as answer.content_type ...
//!
//! // The carrier connects, and the server makes a WebSocket of it.
//! let call = Call::of(carrier, conn, STARTS_WITHIN).await?;
//! // call.started() says which call it is, and what the answer gave it.
//! let transport = call.transport(who);
//! ```
//!
//! A call that drops is over: a carrier does not bring a call back to a
//! stream it left, so the transport says that its far end has left and
//! never that the line dropped.
//!
//! # Placing a call
//!
//! [`Carrier::place`] asks a carrier's API to call a number
//! ([`Carrier::placement`] says how, as each API's reference has it, read
//! on 29 November 2026). Five of the six then ask the address they are
//! given what to do with the call once it is answered, as for a call that
//! comes in, so the same answer serves both. Exotel connects a call it
//! places to the stream it is given straight away.
//!
//! **Keys are not pressed through the carriers' APIs.** Twilio's way is to
//! give the call new instructions, which ends its stream; Exotel has
//! none; Telnyx's is not written down for a call that TeXML drives, nor
//! Vonage's for a call on a WebSocket; and jambonz's is one digit an HTTP
//! request, which the call would wait on. A key is a tone in the audio,
//! but for Plivo, which takes it on its stream.
//!
//! [`KeysOut::Tones`]: waveport_ports::transport::KeysOut::Tones

use core::fmt;
use std::collections::BTreeMap;
use std::time::SystemTime;

use bytes::Bytes;
use waveport_adapter_kit::secret::Secret;
use waveport_domain::event::Key;
use waveport_ports::audio::{Codec, Law, Rate};
use waveport_ports::transport::KeysOut;

mod call;
mod exotel;
mod jambonz;
mod place;
mod plivo;
pub mod sim;
mod telnyx;
mod twilio;
mod vonage;

pub use crate::call::{Call, CarrierTransport, STARTS_WITHIN};
pub use crate::place::{Api, AskedWith, Placed, Placement, Placing, Posted, Unplaceable};

/// A carrier whose media streams are spoken here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Carrier {
    /// Twilio's Media Streams, on a call that was connected to one
    /// (`<Connect><Stream>`).
    Twilio,
    /// Telnyx's media streaming, on a call that a TeXML application
    /// connected to a stream (`<Connect><Stream>`).
    Telnyx,
    /// Plivo's audio streams, on a call whose XML is a stream that keeps
    /// it (`<Stream keepCallAlive="true">`).
    Plivo,
    /// Vonage's Voice API, on a call whose NCCO connects it to a
    /// WebSocket.
    Vonage,
    /// Exotel's bidirectional streams, from a Voicebot applet that asks
    /// for the address of its stream.
    Exotel,
    /// jambonz, on a call whose application answers with `listen`.
    Jambonz,
}

impl Carrier {
    /// Every carrier there is.
    pub const ALL: [Self; 6] = [
        Self::Twilio,
        Self::Telnyx,
        Self::Plivo,
        Self::Vonage,
        Self::Exotel,
        Self::Jambonz,
    ];

    /// What it is called in an address and in a configuration.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Twilio => "twilio",
            Self::Telnyx => "telnyx",
            Self::Plivo => "plivo",
            Self::Vonage => "vonage",
            Self::Exotel => "exotel",
            Self::Jambonz => "jambonz",
        }
    }

    /// The carrier of that name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|carrier| carrier.name() == name)
    }

    /// How the audio it plays to the caller is written, which its answer
    /// asks for. What the caller says is written as its stream says, as
    /// it begins ([`Started::heard`]).
    #[must_use]
    pub const fn spoken(self) -> Codec {
        match self {
            Self::Twilio => Codec::G711(Law::Mu),
            Self::Telnyx | Self::Plivo | Self::Vonage | Self::Exotel | Self::Jambonz => {
                Codec::Pcm(Rate::Hz16000)
            }
        }
    }

    /// How a key that the session presses reaches the caller.
    #[must_use]
    pub const fn keys_out(self) -> KeysOut {
        match self {
            Self::Twilio | Self::Telnyx | Self::Vonage | Self::Exotel | Self::Jambonz => {
                KeysOut::Tones
            }
            Self::Plivo => KeysOut::OutOfBand,
        }
    }

    /// The document a call is answered with, which connects the call
    /// `about` to the stream at `stream` and gives the stream
    /// `parameters` to say as it begins. `key` is what the carrier's
    /// requests are checked with ([`verify`](Self::verify)): Exotel's
    /// stream and jambonz's are asked for with it, and the others never
    /// see it.
    ///
    /// # Errors
    ///
    /// The carrier would not take the answer: the stream is not reached
    /// over TLS, its address says something after a `?`, or a parameter
    /// is one the carrier would not carry.
    pub fn answer(
        self,
        stream: &str,
        about: AskedAbout<'_>,
        key: &Secret,
        parameters: &[(&str, &str)],
    ) -> Result<Answer, Unanswerable> {
        let (body, content_type) = match self {
            Self::Twilio => (twilio::answer(stream, parameters)?, XML),
            Self::Telnyx => (telnyx::answer(stream, about, parameters)?, XML),
            Self::Plivo => (plivo::answer(stream, parameters)?, XML),
            Self::Vonage => (vonage::answer(stream, about, parameters)?, JSON),
            Self::Exotel => (exotel::answer(stream, key, parameters)?, JSON),
            Self::Jambonz => (jambonz::answer(stream, key, parameters)?, JSON),
        };
        Ok(Answer { content_type, body })
    }

    /// What a carrier posts when it asks what to do with a call. It may
    /// ask with a `GET` and the fields in its address instead, which
    /// every one of them can be set to.
    #[must_use]
    pub const fn posts(self) -> Posts {
        match self {
            Self::Twilio | Self::Telnyx | Self::Plivo => Posts::Form,
            Self::Vonage | Self::Jambonz => Posts::Json,
            Self::Exotel => Posts::Nothing,
        }
    }

    /// Whether what a stream is to say is in the address it is asked
    /// for at, as Exotel carries it, and not in the stream.
    #[must_use]
    pub const fn says_in_its_address(self) -> bool {
        matches!(self, Self::Exotel)
    }

    /// The subprotocol a carrier asks its stream to speak, which is
    /// agreed to where it is asked for.
    #[must_use]
    pub const fn subprotocol(self) -> Option<&'static str> {
        match self {
            Self::Jambonz => Some(jambonz::SUBPROTOCOL),
            _ => None,
        }
    }

    /// What a carrier is answered with when a stream it was connected to
    /// is over and it asks what follows, for a carrier that asks:
    /// that the call ends.
    #[must_use]
    pub fn after_its_stream(self) -> Option<Answer> {
        match self {
            Self::Jambonz => Some(Answer {
                content_type: JSON,
                body: jambonz::HANG_UP.to_owned(),
            }),
            _ => None,
        }
    }

    /// Whether a request is the carrier's: one that was made for the
    /// account `key` is of. For Twilio and Plivo `key` is the account's
    /// auth token. For Telnyx it is the account's public key, in base64,
    /// which is no secret and is held as one all the same.
    ///
    /// # Errors
    ///
    /// It is not signed, or not with that key, or too long ago, or in a
    /// way that is not taken here. The error says which, and nothing of
    /// the key or of what the request was signed with.
    pub fn verify(self, key: &Secret, asked: &Asked<'_>) -> Result<(), Unverified> {
        match self {
            Self::Twilio => twilio::verify(key, asked),
            Self::Telnyx => telnyx::verify(key, asked),
            Self::Plivo => plivo::verify(key, asked),
            Self::Vonage => vonage::verify(key, asked),
            Self::Exotel => exotel::verify(key, asked),
            Self::Jambonz => jambonz::verify(key, asked),
        }
    }

    /// Whether `key` is one [`verify`](Self::verify) can check a request
    /// with: for Telnyx a public key of Ed25519 in base64, for Exotel a
    /// name and a password, `name:password`, and for the others a secret
    /// that is not empty.
    ///
    /// # Errors
    ///
    /// It is not: the error says what one is, and nothing of `key`.
    pub fn takes(self, key: &Secret) -> Result<(), &'static str> {
        match self {
            Self::Twilio | Self::Plivo | Self::Vonage | Self::Jambonz
                if key.expose().is_empty() =>
            {
                Err("the account's secret is not empty")
            }
            Self::Twilio | Self::Plivo | Self::Vonage | Self::Jambonz => Ok(()),
            Self::Telnyx => telnyx::public_key(key).map(|_| ()),
            Self::Exotel => exotel::credentials(key).map(|_| ()),
        }
    }

    /// The headers the carrier signs `asking` with, for the account
    /// `key` is of: for Telnyx the seed of the account's key pair, in
    /// base64, and for the others what [`verify`](Self::verify) is given.
    /// For whoever stands in for a carrier: a test, and [`sim`].
    #[must_use]
    pub fn signed(self, key: &Secret, asking: &Asking<'_>) -> Vec<(&'static str, String)> {
        match self {
            Self::Twilio => twilio::signed(key, asking),
            Self::Telnyx => telnyx::signed(key, asking),
            Self::Plivo => plivo::signed(key, asking),
            Self::Vonage => vonage::signed(key, asking),
            Self::Exotel => exotel::signed(key),
            Self::Jambonz => jambonz::signed(key, asking),
        }
    }

    /// Which call a carrier asks about, as the form it posts says it.
    /// `None` for a form that names no call.
    #[must_use]
    pub fn asks_about(self, form: &[(String, String)]) -> Option<AskedAbout<'_>> {
        let field = |name: &str| {
            let found = form.iter().find(|(known, _)| known == name);
            found.map(|(_, value)| value.as_str())
        };
        let (call, account) = match self {
            Self::Twilio | Self::Telnyx => ("CallSid", Some("AccountSid")),
            Self::Plivo => ("CallUUID", None),
            Self::Vonage => ("uuid", None),
            Self::Exotel => ("CallSid", None),
            Self::Jambonz => ("call_sid", Some("account_sid")),
        };
        Some(AskedAbout {
            call: field(call).filter(|call| !call.is_empty())?,
            account: account.and_then(field),
        })
    }

    pub(crate) fn read(self, text: &str) -> Result<Heard, Malformed> {
        match self {
            Self::Twilio => twilio::read(text),
            Self::Telnyx => telnyx::read(text),
            Self::Plivo => plivo::read(text),
            Self::Vonage => vonage::read(text),
            Self::Exotel => exotel::read(text),
            Self::Jambonz => jambonz::read(text),
        }
    }

    /// What a carrier says in a message that is no text: audio of the
    /// caller's, for one that sends it so.
    pub(crate) fn read_bytes(self, bytes: Bytes) -> Heard {
        match self {
            Self::Vonage | Self::Jambonz => Heard::Audio(bytes),
            Self::Twilio | Self::Telnyx | Self::Plivo | Self::Exotel => Heard::Other,
        }
    }

    pub(crate) fn media(self, stream: &str, audio: &[u8]) -> Out {
        match self {
            Self::Twilio => Out::Text(twilio::media(stream, audio)),
            Self::Telnyx => Out::Text(telnyx::media(audio)),
            Self::Plivo => Out::Text(plivo::media(audio)),
            Self::Exotel => Out::Text(exotel::media(stream, audio)),
            Self::Vonage | Self::Jambonz => Out::Binary(Bytes::copy_from_slice(audio)),
        }
    }

    /// The least audio a message to the carrier may hold, in bytes, and
    /// what a message of it is a multiple of. Less is gathered until
    /// there is enough, and the last of a response is made up to it with
    /// silence.
    pub(crate) const fn piece(self) -> (usize, usize) {
        match self {
            // 20 ms of samples of two bytes at 16 kHz.
            Self::Telnyx => (640, 2),
            // "3,200 to 100,000 bytes, always a multiple of 320": 100 ms
            // at 16 kHz.
            Self::Exotel => (3_200, 320),
            Self::Plivo | Self::Vonage | Self::Jambonz => (0, 2),
            Self::Twilio => (0, 1),
        }
    }

    pub(crate) fn mark(self, stream: &str, name: &str) -> String {
        match self {
            Self::Twilio => twilio::mark(stream, name),
            Self::Telnyx => telnyx::mark(name),
            Self::Plivo => plivo::checkpoint(stream, name),
            Self::Vonage => vonage::notify(name),
            Self::Exotel => exotel::mark(stream, name),
            Self::Jambonz => jambonz::mark(name),
        }
    }

    pub(crate) fn clear(self, stream: &str) -> String {
        match self {
            Self::Twilio => twilio::clear(stream),
            Self::Telnyx => telnyx::clear(),
            Self::Plivo => plivo::clear(stream),
            Self::Vonage => vonage::clear(),
            Self::Exotel => exotel::clear(stream),
            Self::Jambonz => jambonz::kill_audio(),
        }
    }

    /// The message that presses `key` for the caller, for a carrier that
    /// has one.
    pub(crate) fn press(self, key: Key) -> Option<String> {
        match self {
            Self::Twilio | Self::Telnyx | Self::Vonage | Self::Exotel | Self::Jambonz => None,
            Self::Plivo => Some(plivo::press(key)),
        }
    }
}

/// What an answer that is a document of XML is.
const XML: &str = "text/xml; charset=utf-8";

/// What an answer that is JSON is.
const JSON: &str = "application/json";

/// A message to a carrier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Out {
    /// A message of text.
    Text(String),
    /// A message of bytes: audio, for a carrier that takes it so.
    Binary(Bytes),
}

impl fmt::Display for Carrier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What a carrier posts when it asks what to do with a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Posts {
    /// A form (`application/x-www-form-urlencoded`).
    Form,
    /// An object of JSON (`application/json`).
    Json,
    /// Nothing: it asks with a `GET`.
    Nothing,
}

/// The call a carrier asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskedAbout<'a> {
    /// The carrier's name for the call, which its stream says again as
    /// it begins ([`Started::call`]).
    pub call: &'a str,
    /// The account the call is of, where the carrier says.
    pub account: Option<&'a str>,
}

/// What a carrier says as the audio of a call begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    /// The carrier's name for the stream.
    pub stream: String,
    /// The carrier's name for the call, as it was asked about. A call
    /// that was answered is not answered again: a request that was signed
    /// once may be sent again.
    pub call: String,
    /// The account the call is of, where the carrier says.
    pub account: Option<String>,
    /// What the answer gave the stream to say.
    pub parameters: BTreeMap<String, String>,
    /// How what the caller says is written.
    pub heard: Codec,
}

/// The answer to a carrier that asks what to do with a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// What kind of document it is.
    pub content_type: &'static str,
    /// The document.
    pub body: String,
}

/// Why a call cannot be answered with a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswerable {
    /// The stream is not reached over TLS (`wss://`).
    NotSecure,
    /// The address of the stream says something after a `?` or a `#`.
    Query,
    /// A parameter has no name, is longer than one may be, or has a name
    /// the carrier would not carry.
    Parameter,
    /// Something holds a character a document cannot.
    Unwritable,
}

impl fmt::Display for Unanswerable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotSecure => "a carrier connects a call to a stream over TLS: `wss://`",
            Self::Query => {
                "the address of a stream says nothing after a `?`: a carrier would not ask for \
                 it. What the stream is to say goes into parameters"
            }
            Self::Parameter => {
                "a parameter has a name of letters and digits, and is not longer than the \
                 carrier carries"
            }
            Self::Unwritable => "the answer holds a character a document cannot",
        })
    }
}

impl core::error::Error for Unanswerable {}

/// A request, as it arrived, for whoever checks that it is a carrier's.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The address that was asked, as the carrier wrote it: the one the
    /// server is reached at from outside, with what follows its `?`.
    pub url: &'a str,
    /// The headers, with their names in lower case.
    pub headers: &'a [(&'a str, &'a str)],
    /// The fields of the form that was posted, as they read once they
    /// are decoded, in any order. None for a request without a form.
    pub form: &'a [(String, String)],
    /// The body as it arrived.
    pub body: &'a [u8],
    /// When it arrived, for a carrier that signs a request with the time
    /// it was signed.
    pub at: SystemTime,
}

impl<'a> Asked<'a> {
    /// The header `name`, which is written in lower case.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&'a str> {
        self.headers
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
    }
}

/// A request as a carrier makes it, to be signed by whoever stands in
/// for one ([`Carrier::signed`]).
#[derive(Clone, Copy, Debug)]
pub struct Asking<'a> {
    /// The address it is made to, as the carrier was told it.
    pub url: &'a str,
    /// The fields of its form, if it posts one.
    pub form: &'a [(String, String)],
    /// Its body as it is sent: the form, written.
    pub body: &'a [u8],
    /// When it is signed.
    pub at: SystemTime,
    /// A number used once, for a carrier that signs with one.
    pub nonce: &'a str,
}

/// Why a request is not taken for a carrier's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unverified {
    /// It is not signed.
    Unsigned,
    /// It was not signed with the key, or not as it arrived.
    Mismatch,
    /// Its body is not the one that was signed.
    Body,
    /// It was signed in a way that is not taken here.
    SignedOtherwise,
    /// It says it was signed longer ago than a request is taken for, or
    /// at a time still to come.
    Stale,
}

impl fmt::Display for Unverified {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsigned => "the request is not signed",
            Self::Mismatch => {
                "the request was not signed with the account's key, or is not asked at the \
                 address it was signed for"
            }
            Self::Body => "the body of the request is not the one that was signed",
            Self::SignedOtherwise => {
                "the request was signed with a key of its own, which is not taken here: the \
                 account's token is"
            }
            Self::Stale => {
                "the request says it was signed more than five minutes from when it arrived"
            }
        })
    }
}

impl core::error::Error for Unverified {}

/// What a carrier says on its stream, in the words every carrier has
/// for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// The stream is there, and nothing of the call is known yet.
    Hello,
    /// The audio of the call begins.
    Start(Started),
    /// Audio of the caller, as the carrier writes it.
    Audio(Bytes),
    /// A key the caller pressed.
    Key(Key),
    /// The caller has been played everything that was sent before the
    /// mark of this name.
    Mark(String),
    /// The call is over.
    Stop,
    /// Something that is of no use here.
    Other,
}

/// Why a message of a carrier's is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Malformed {
    /// It is no message of the carrier's.
    Message,
    /// Its audio cannot be read.
    Audio,
    /// The stream carries audio that is not taken here.
    Format,
}

impl Malformed {
    pub(crate) const fn why(self) -> &'static str {
        match self {
            Self::Message => "the carrier said something that is no message of its stream",
            Self::Audio => "the carrier sent audio that cannot be read",
            Self::Format => "the carrier's stream carries audio that is not taken here",
        }
    }
}

/// A value, written between the quotes of an attribute of a document,
/// or as its text.
pub(crate) fn attribute(value: &str, out: &mut String) -> Result<(), Unanswerable> {
    for written in value.chars() {
        match written {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Nothing a document may hold as it is.
            other if other.is_control() => return Err(Unanswerable::Unwritable),
            other => out.push(other),
        }
    }
    Ok(())
}

/// The digit a carrier writes for `digit`, if it is one key.
pub(crate) fn key_of(digit: &str) -> Option<Key> {
    let mut digits = digit.chars();
    match (digits.next().and_then(Key::from_char), digits.next()) {
        (Some(key), None) => Some(key),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::Carrier;

    fn form(fields: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        fields.iter().map(owned).collect()
    }

    #[test]
    fn a_carrier_is_known_by_its_name() {
        for carrier in Carrier::ALL {
            assert_eq!(Carrier::named(carrier.name()), Some(carrier));
            assert_eq!(carrier.to_string(), carrier.name());
            // A name is part of an address.
            assert!(carrier.name().bytes().all(|byte| byte.is_ascii_lowercase()));
        }
        assert_eq!(Carrier::named("Twilio"), None);
        assert_eq!(Carrier::named("plivo "), None);
        assert_eq!(Carrier::named(""), None);
    }

    #[test]
    fn a_form_says_which_call_it_asks_about() {
        for carrier in [Carrier::Twilio, Carrier::Telnyx] {
            let whole = form(&[
                ("To", "+15550101"),
                ("CallSid", "CA1"),
                ("AccountSid", "AC1"),
            ]);
            let about = carrier.asks_about(&whole).unwrap();
            assert_eq!((about.call, about.account), ("CA1", Some("AC1")));
            let bare = form(&[("CallSid", "CA1")]);
            assert_eq!(carrier.asks_about(&bare).unwrap().account, None);
            // A form that names no call asks about none.
            for none in [
                form(&[]),
                form(&[("CallSid", "")]),
                form(&[("callsid", "CA1")]),
                form(&[("CallUUID", "CA1")]),
            ] {
                assert_eq!(carrier.asks_about(&none), None, "{carrier}");
            }
        }
        // Plivo names a call by its UUID, and no account: its signature
        // says whose the call is.
        let plivo = form(&[
            ("CallUUID", "u1"),
            ("AccountSid", "AC1"),
            ("From", "+15550100"),
        ]);
        let about = Carrier::Plivo.asks_about(&plivo).unwrap();
        assert_eq!((about.call, about.account), ("u1", None));
        for none in [form(&[("CallSid", "u1")]), form(&[("CallUUID", "")])] {
            assert_eq!(Carrier::Plivo.asks_about(&none), None);
        }
    }

    #[test]
    fn a_key_is_one_a_carrier_s_requests_can_be_checked_with() {
        use waveport_adapter_kit::secret::Secret;
        for carrier in [Carrier::Twilio, Carrier::Plivo] {
            assert!(carrier.takes(&Secret::new("a-made-up-token")).is_ok());
            assert!(carrier.takes(&Secret::new("")).is_err(), "{carrier}");
        }
        let (_, public) = crate::sim::telnyx_keys();
        assert!(Carrier::Telnyx.takes(&public).is_ok());
        for none in ["", "a-made-up-token", "AAAA"] {
            assert!(Carrier::Telnyx.takes(&Secret::new(none)).is_err(), "{none}");
        }
    }

    #[test]
    fn each_carrier_asks_and_is_answered_as_its_documentation_says() {
        use super::Posts;
        for (carrier, posts, in_its_address, subprotocol, asks_after) in [
            (Carrier::Twilio, Posts::Form, false, None, false),
            (Carrier::Telnyx, Posts::Form, false, None, false),
            (Carrier::Plivo, Posts::Form, false, None, false),
            (Carrier::Vonage, Posts::Json, false, None, false),
            (Carrier::Exotel, Posts::Nothing, true, None, false),
            (
                Carrier::Jambonz,
                Posts::Json,
                false,
                Some("audio.drachtio.org"),
                true,
            ),
        ] {
            assert_eq!(carrier.posts(), posts, "{carrier}");
            assert_eq!(carrier.says_in_its_address(), in_its_address, "{carrier}");
            assert_eq!(carrier.subprotocol(), subprotocol, "{carrier}");
            let after = carrier.after_its_stream();
            assert_eq!(after.is_some(), asks_after, "{carrier}");
            if let Some(after) = after {
                assert_eq!(after.content_type, "application/json");
                assert_eq!(after.body, r#"[{"verb":"hangup"}]"#);
            }
        }
    }

    #[test]
    fn the_carriers_after_twilio_s_name_a_call_and_an_account_as_each_does() {
        let vonage = form(&[("uuid", "u1"), ("api_key", "k"), ("from", "+15550100")]);
        let about = Carrier::Vonage.asks_about(&vonage).unwrap();
        assert_eq!((about.call, about.account), ("u1", None));
        let exotel = form(&[("CallSid", "c1"), ("AccountSid", "a1")]);
        let about = Carrier::Exotel.asks_about(&exotel).unwrap();
        assert_eq!((about.call, about.account), ("c1", None));
        let jambonz = form(&[("call_sid", "c1"), ("account_sid", "a1")]);
        let about = Carrier::Jambonz.asks_about(&jambonz).unwrap();
        assert_eq!((about.call, about.account), ("c1", Some("a1")));
        for (carrier, none) in [
            (Carrier::Vonage, form(&[("uuid", "")])),
            (Carrier::Exotel, form(&[("callsid", "c1")])),
            (Carrier::Jambonz, form(&[("CallSid", "c1")])),
        ] {
            assert_eq!(carrier.asks_about(&none), None, "{carrier}");
        }
    }
}
