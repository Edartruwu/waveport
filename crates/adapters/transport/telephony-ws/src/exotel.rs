//! Exotel's bidirectional streams, as its documentation has them.
//!
//! Read on 29 November 2026: "WebSocket protocol" and "Stream and
//! Voicebot applet" of AgentStream on Exotel's developer site, the
//! article on the Voicebot applet on its support site, and the page of
//! the applet on its documentation site. Nothing here was held against
//! a call yet.
//!
//! Everything in this module is a function of what it is given: what a
//! message says, what is written, what an answer holds, and whether a
//! request came with the name and the password it was given.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use ring::hmac;
use serde::Deserialize;
use serde_json::{Value, json};
use waveport_adapter_kit::secret::Secret;
use waveport_ports::audio::{Codec, Rate};

use crate::{Heard, Malformed, Started, Unanswerable, Unverified, key_of};

/// The header Exotel says the name and password of a stream in.
const AUTHORIZATION: &str = "authorization";

/// How many parameters a stream may be given, and how long they may be
/// together, written.
const PARAMETERS: usize = 3;
const PARAMETERS_AT_MOST: usize = 256;

/// The rate a stream is asked for, in its address.
const RATE: &str = "sample-rate=16000";

/// What Exotel says on a stream.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Said {
    Connected {},
    Start {
        start: Start,
    },
    Media {
        media: Media,
    },
    Dtmf {
        dtmf: Dtmf,
    },
    Mark {
        mark: Mark,
    },
    Stop {},
    /// An event of a kind that is not known here.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Start {
    stream_sid: String,
    call_sid: String,
    #[serde(default)]
    account_sid: Option<String>,
    #[serde(default)]
    custom_parameters: BTreeMap<String, Value>,
    media_format: MediaFormat,
}

#[derive(Deserialize)]
struct MediaFormat {
    encoding: String,
    /// A number, which the documentation writes as text.
    sample_rate: Value,
}

#[derive(Deserialize)]
struct Media {
    payload: String,
}

#[derive(Deserialize)]
struct Dtmf {
    digit: String,
}

#[derive(Deserialize)]
struct Mark {
    name: String,
}

/// A number, written as one or as text.
fn number(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

/// What Exotel says in one message.
pub(crate) fn read(text: &str) -> Result<Heard, Malformed> {
    let said: Said = serde_json::from_str(text).map_err(|_| Malformed::Message)?;
    Ok(match said {
        Said::Connected {} => Heard::Hello,
        Said::Start { start } => {
            // Raw samples at the rate the answer asked for, which are what
            // is sent back too.
            let format = start.media_format;
            let raw = matches!(format.encoding.as_str(), "audio/x-raw" | "raw");
            if !raw || number(&format.sample_rate) != Some(16_000) {
                return Err(Malformed::Format);
            }
            // The rate the answer asked for is said back, if at all, as
            // one of them, and is none of the server's.
            let parameters = start
                .custom_parameters
                .into_iter()
                .filter(|(name, _)| name != "sample-rate")
                .filter_map(|(name, value)| Some((name, value.as_str()?.to_owned())))
                .collect();
            Heard::Start(Started {
                stream: start.stream_sid,
                call: start.call_sid,
                account: start.account_sid,
                parameters,
                heard: Codec::Pcm(Rate::Hz16000),
            })
        }
        Said::Media { media } => {
            let audio = STANDARD
                .decode(media.payload)
                .map_err(|_| Malformed::Audio)?;
            Heard::Audio(Bytes::from(audio))
        }
        Said::Dtmf { dtmf } => key_of(&dtmf.digit).map_or(Heard::Other, Heard::Key),
        Said::Mark { mark } => Heard::Mark(mark.name),
        Said::Stop {} => Heard::Stop,
        Said::Other => Heard::Other,
    })
}

/// Audio for the caller: samples of two bytes, low byte first, at
/// 16 kHz, in a piece of 100 ms or more, which the transport makes it
/// ([`Carrier::piece`](crate::Carrier::piece)).
pub(crate) fn media(stream: &str, audio: &[u8]) -> String {
    json!({"event": "media", "stream_sid": stream, "media": {"payload": STANDARD.encode(audio)}})
        .to_string()
}

/// A place in the audio that was sent, which Exotel says back when the
/// caller has been played everything before it.
pub(crate) fn mark(stream: &str, name: &str) -> String {
    json!({"event": "mark", "stream_sid": stream, "mark": {"name": name}}).to_string()
}

/// What Exotel holds and has not begun to play is to be discarded.
pub(crate) fn clear(stream: &str) -> String {
    json!({"event": "clear", "stream_sid": stream}).to_string()
}

/// The name and the password `key` holds, as `name:password`.
pub(crate) fn credentials(key: &Secret) -> Result<(&str, &str), &'static str> {
    key.expose()
        .split_once(':')
        .filter(|(name, password)| {
            !name.is_empty() && !password.is_empty() && !key.expose().chars().any(char::is_control)
        })
        .ok_or("Exotel's stream is asked for with a name and a password, written `name:password`")
}

/// `text` as it may be written in an address, every byte that is not a
/// letter, a digit or one of `-._~` written `%` and two hex digits.
fn escaped(text: &str) -> String {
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

/// What a Voicebot applet that asks for the address of its stream is
/// answered with: the stream at `stream`, asked for with the name and
/// the password in `key`, at 16 kHz, with `parameters` in its address,
/// which Exotel gives back as the stream begins.
pub(crate) fn answer(
    stream: &str,
    key: &Secret,
    parameters: &[(&str, &str)],
) -> Result<String, Unanswerable> {
    let Some(rest) = stream.strip_prefix("wss://") else {
        return Err(Unanswerable::NotSecure);
    };
    if stream.contains(['?', '#']) {
        return Err(Unanswerable::Query);
    }
    let (name, password) = credentials(key).map_err(|_| Unanswerable::Unwritable)?;
    if parameters.len() > PARAMETERS {
        return Err(Unanswerable::Parameter);
    }
    let mut written = Vec::new();
    for (name, value) in parameters {
        let named = !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        if !named {
            return Err(Unanswerable::Parameter);
        }
        written.push(format!("{name}={}", escaped(value)));
    }
    let written = written.join("&");
    if written.len() > PARAMETERS_AT_MOST {
        return Err(Unanswerable::Parameter);
    }
    let mut url = format!(
        "wss://{}:{}@{rest}?{RATE}",
        escaped(name),
        escaped(password)
    );
    if !written.is_empty() {
        url.push('&');
        url.push_str(&written);
    }
    Ok(json!({ "url": url }).to_string())
}

/// Whether a request came with the name and the password in `key`, as
/// Exotel says them for an address that holds them.
pub(crate) fn verify(key: &Secret, asked: &crate::Asked<'_>) -> Result<(), Unverified> {
    let said = asked.header(AUTHORIZATION).ok_or(Unverified::Unsigned)?;
    let said = said
        .trim()
        .strip_prefix("Basic ")
        .ok_or(Unverified::Unsigned)?
        .trim();
    let said = STANDARD.decode(said).map_err(|_| Unverified::Mismatch)?;
    // Compared by what a key of no secret makes of each, in a time that
    // tells nothing of how much of them is alike.
    let compare = hmac::Key::new(hmac::HMAC_SHA256, b"the credentials of a stream");
    let expected = hmac::sign(&compare, key.expose().as_bytes());
    hmac::verify(&compare, &said, expected.as_ref()).map_err(|_| Unverified::Mismatch)
}

/// The header Exotel asks with, for an address that holds the name and
/// the password in `key`.
pub(crate) fn signed(key: &Secret) -> Vec<(&'static str, String)> {
    vec![(
        AUTHORIZATION,
        format!("Basic {}", STANDARD.encode(key.expose())),
    )]
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use waveport_adapter_kit::secret::Secret;
    use waveport_domain::event::Key;
    use waveport_ports::audio::{Codec, Rate};

    use super::{answer, clear, credentials, mark, media, read, signed, verify};
    use crate::{Asked, Heard, Malformed, Unanswerable, Unverified};

    const FROM_CARRIER: &str = include_str!("../tests/fixtures/exotel/from_carrier.jsonl");
    const TO_CARRIER: &str = include_str!("../tests/fixtures/exotel/to_carrier.jsonl");

    const STREAM: &str = "MZmadeupstream";

    #[test]
    fn what_the_documentation_shows_exotel_saying_is_read() {
        let heard: Vec<Heard> = FROM_CARRIER
            .lines()
            .map(|line| read(line).unwrap())
            .collect();
        let [hello, start, audio, key, marked, stop] = heard.as_slice() else {
            panic!("six messages are shown: {heard:?}");
        };
        assert_eq!(*hello, Heard::Hello);
        let Heard::Start(started) = start else {
            panic!("the second begins the call: {start:?}");
        };
        assert_eq!(started.stream, STREAM);
        assert_eq!(started.call, "CAmadeupcall");
        assert_eq!(started.account.as_deref(), Some("ACmadeupaccount"));
        assert_eq!(
            started.parameters.get("ticket").map(String::as_str),
            Some("wpc1_madeup")
        );
        assert_eq!(started.heard, Codec::Pcm(Rate::Hz16000));
        assert_eq!(
            *audio,
            Heard::Audio(vec![0, 0, 1, 0, 2, 0, 3, 0, 4, 0].into())
        );
        assert_eq!(*key, Heard::Key(Key::Five));
        assert_eq!(*marked, Heard::Mark("r0.1600".to_owned()));
        assert_eq!(*stop, Heard::Stop);
    }

    #[test]
    fn a_stream_of_other_audio_than_was_asked_for_is_not_taken() {
        let start = |encoding: &str, rate: &str| {
            format!(
                "{{\"event\":\"start\",\"start\":{{\"stream_sid\":\"s\",\"call_sid\":\"c\",\
                 \"custom_parameters\":{{\"n\":1}},\"media_format\":{{\"encoding\":\"{encoding}\",\
                 \"sample_rate\":{rate}}}}}}}"
            )
        };
        for (encoding, rate) in [("raw", "16000"), ("audio/x-raw", "\"16000\"")] {
            let Ok(Heard::Start(started)) = read(&start(encoding, rate)) else {
                panic!("{encoding} {rate}");
            };
            // A parameter that is no text is none of the server's.
            assert!(started.parameters.is_empty());
            assert_eq!(started.account, None);
        }
        for (encoding, rate) in [
            ("raw", "8000"),
            ("audio/x-mulaw", "16000"),
            ("raw", "\"fast\""),
        ] {
            assert_eq!(
                read(&start(encoding, rate)),
                Err(Malformed::Format),
                "{encoding} {rate}"
            );
        }
        for (none, why) in [
            ("", Malformed::Message),
            (
                r#"{"event":"media","media":{"payload":"not base64!"}}"#,
                Malformed::Audio,
            ),
        ] {
            assert_eq!(read(none), Err(why), "{none}");
        }
        for passed in [
            r#"{"event":"dtmf","dtmf":{"digit":"55"}}"#,
            r#"{"event":"clear"}"#,
        ] {
            assert_eq!(read(passed), Ok(Heard::Other), "{passed}");
        }
    }

    #[test]
    fn what_is_sent_is_what_the_documentation_shows() {
        let shown: Vec<serde_json::Value> = TO_CARRIER
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let written: Vec<serde_json::Value> = [
            media(STREAM, &[0, 0, 1, 0, 2, 0, 3, 0, 4, 0]),
            mark(STREAM, "r0.1600"),
            clear(STREAM),
        ]
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
        assert_eq!(written, shown);
    }

    #[test]
    fn a_stream_is_answered_with_its_address_its_credentials_its_rate_and_what_it_is_to_say() {
        let key = Secret::new("made-up:pass word");
        let answered = answer(
            "wss://voice.example/stream",
            &key,
            &[("ticket", "wpc1_a&b")],
        )
        .unwrap();
        assert_eq!(
            answered,
            r#"{"url":"wss://made-up:pass%20word@voice.example/stream?sample-rate=16000&ticket=wpc1_a%26b"}"#
        );
        let bare = answer("wss://voice.example/stream", &key, &[]).unwrap();
        assert_eq!(
            bare,
            r#"{"url":"wss://made-up:pass%20word@voice.example/stream?sample-rate=16000"}"#
        );
        let long = "x".repeat(255);
        for (stream, parameters, why) in [
            (
                "ws://voice.example/stream",
                &[][..],
                Unanswerable::NotSecure,
            ),
            ("wss://voice.example/stream?a=1", &[], Unanswerable::Query),
            (
                "wss://voice.example/stream",
                &[("", "x")],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[("a-b", "x")],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[("a", long.as_str())],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[("a", "1"), ("b", "2"), ("c", "3"), ("d", "4")],
                Unanswerable::Parameter,
            ),
        ] {
            assert_eq!(
                answer(stream, &key, parameters),
                Err(why),
                "{stream} {parameters:?}"
            );
        }
        // 256 written is as long as they may be, and three as many.
        let at_most = "x".repeat(249);
        assert!(
            answer(
                "wss://voice.example/stream",
                &key,
                &[("ticket", at_most.as_str())]
            )
            .is_ok()
        );
        assert!(
            answer(
                "wss://voice.example/stream",
                &key,
                &[("a", "1"), ("b", "2"), ("c", "3")]
            )
            .is_ok()
        );
        assert_eq!(
            answer(
                "wss://voice.example/stream",
                &Secret::new("no password"),
                &[]
            ),
            Err(Unanswerable::Unwritable)
        );
    }

    #[test]
    fn credentials_are_a_name_and_a_password() {
        assert_eq!(credentials(&Secret::new("a:b:c")), Ok(("a", "b:c")));
        for none in ["", "a", "a:", ":b", "a:b\n"] {
            assert!(credentials(&Secret::new(none)).is_err(), "{none:?}");
        }
    }

    #[test]
    fn a_request_is_the_carrier_s_when_it_comes_with_the_name_and_the_password() {
        let key = Secret::new("made-up:password");
        let headers = signed(&key);
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let asked = |headers| Asked {
            url: "wss://voice.example/v1/telephony/exotel/stream?sample-rate=16000",
            headers,
            form: &[],
            body: &[],
            at: UNIX_EPOCH,
        };
        assert_eq!(verify(&key, &asked(&headers)), Ok(()));
        assert_eq!(
            verify(&Secret::new("made-up:other"), &asked(&headers)),
            Err(Unverified::Mismatch)
        );
        assert_eq!(
            verify(&Secret::new("made-up:passwordx"), &asked(&headers)),
            Err(Unverified::Mismatch)
        );
        for (none, why) in [
            (&[][..], Unverified::Unsigned),
            (&[("authorization", "Bearer x")][..], Unverified::Unsigned),
            (&[("authorization", "Basic !")][..], Unverified::Mismatch),
        ] {
            assert_eq!(verify(&key, &asked(none)), Err(why), "{none:?}");
        }
    }
}
