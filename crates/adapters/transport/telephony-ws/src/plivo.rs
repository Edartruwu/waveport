//! Plivo's audio streams, as its documentation has them.
//!
//! Read on 29 November 2026: the XML element `<Stream>`, the guide and
//! the reference of audio streaming, and "Signature validation". Where
//! those leave out how a request is signed, the code of Plivo's own
//! libraries says (`plivo-python`'s `signature_v3`, and the stream
//! library's `signature`). Nothing here was held against a call yet.
//!
//! Everything in this module is a function of what it is given: what a
//! message says, what is written, what an answer document holds, and
//! whether a request was signed with the account's token.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use ring::hmac;
use serde::{Deserialize, Serialize};
use waveport_adapter_kit::secret::Secret;
use waveport_domain::event::Key;
use waveport_ports::audio::{Codec, Rate};

use crate::{
    Asked, Asking, Heard, Malformed, Started, Unanswerable, Unverified, attribute, key_of,
};

/// The header a request of Plivo's is signed in. It may hold several
/// signatures, one for each token the account has, separated by commas.
const SIGNATURE: &str = "x-plivo-signature-v3";

/// The header that holds the number the signature was made with.
const NONCE: &str = "x-plivo-signature-v3-nonce";

/// How the audio is written, both ways.
const ENCODING: &str = "audio/x-l16";

/// The rate of the audio, both ways.
const RATE: u32 = 16_000;

/// How long what a stream is to say may be, written: `extraHeaders`.
const PARAMETERS_AT_MOST: usize = 512;

/// What Plivo says on a stream.
#[derive(Deserialize)]
#[serde(tag = "event")]
enum Said {
    #[serde(rename = "start")]
    Start {
        start: Start,
        #[serde(default)]
        extra_headers: Option<String>,
    },
    #[serde(rename = "media")]
    Media { media: Media },
    #[serde(rename = "dtmf")]
    Dtmf { dtmf: Dtmf },
    #[serde(rename = "playedStream")]
    Played { name: String },
    #[serde(rename = "stop")]
    Stop {},
    /// An event of a kind that is not known here, `clearedAudio` among
    /// them.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    call_id: String,
    stream_id: String,
    #[serde(default)]
    account_id: Option<String>,
    media_format: MediaFormat,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MediaFormat {
    encoding: String,
    /// A number, which some of the documentation writes as text.
    sample_rate: serde_json::Value,
    #[serde(default)]
    channels: Option<u32>,
}

#[derive(Deserialize)]
struct Media {
    #[serde(default)]
    track: Option<String>,
    payload: String,
}

#[derive(Deserialize)]
struct Dtmf {
    digit: String,
}

/// A number, written as one or as text.
fn number(value: &serde_json::Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

/// What the stream was given to say, as `extraHeaders` writes it: pairs
/// of a name and a value, the value in the hex digits of its bytes, with
/// either of the separators the documentation names between them. A
/// pair that is not written so is not one of this module's.
fn parameters(extra: &str) -> BTreeMap<String, String> {
    extra
        .split([';', ','])
        .filter_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            Some((name.to_owned(), unhexed(value)?))
        })
        .collect()
}

fn unhexed(text: &str) -> Option<String> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
}

fn hexed(text: &str) -> String {
    use core::fmt::Write as _;
    text.bytes().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// What Plivo says in one message.
pub(crate) fn read(text: &str) -> Result<Heard, Malformed> {
    let said: Said = serde_json::from_str(text).map_err(|_| Malformed::Message)?;
    Ok(match said {
        Said::Start {
            start,
            extra_headers,
        } => {
            // It is what the answer asked for, or the session's audio
            // would be played as noise.
            let format = start.media_format;
            let ours = format.encoding == ENCODING
                && number(&format.sample_rate) == Some(u64::from(RATE))
                && format.channels.is_none_or(|channels| channels == 1);
            if !ours {
                return Err(Malformed::Format);
            }
            Heard::Start(Started {
                stream: start.stream_id,
                call: start.call_id,
                account: start.account_id,
                parameters: extra_headers
                    .as_deref()
                    .map_or_else(BTreeMap::new, parameters),
                heard: Codec::Pcm(Rate::Hz16000),
            })
        }
        Said::Media { media } => {
            if media
                .track
                .as_deref()
                .is_some_and(|track| track != "inbound")
            {
                return Ok(Heard::Other);
            }
            let audio = STANDARD
                .decode(media.payload)
                .map_err(|_| Malformed::Audio)?;
            Heard::Audio(Bytes::from(audio))
        }
        Said::Dtmf { dtmf } => key_of(&dtmf.digit).map_or(Heard::Other, Heard::Key),
        Said::Played { name } => Heard::Mark(name),
        Said::Stop {} => Heard::Stop,
        Said::Other => Heard::Other,
    })
}

/// What is sent to Plivo.
#[derive(Serialize)]
#[serde(tag = "event")]
enum Sent<'a> {
    #[serde(rename = "playAudio")]
    Play { media: Play },
    #[serde(rename = "checkpoint")]
    Checkpoint {
        #[serde(rename = "streamId")]
        stream: &'a str,
        name: &'a str,
    },
    #[serde(rename = "clearAudio")]
    Clear {
        #[serde(rename = "streamId")]
        stream: &'a str,
    },
    #[serde(rename = "sendDTMF")]
    Press { dtmf: String },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Play {
    content_type: &'static str,
    sample_rate: u32,
    payload: String,
}

fn written(message: &Sent<'_>) -> String {
    // A value of these shapes is always written.
    serde_json::to_string(message).unwrap_or_default()
}

/// Audio for the caller: samples of two bytes, low byte first, at
/// 16 kHz, as the stream carries them.
pub(crate) fn media(audio: &[u8]) -> String {
    let media = Play {
        content_type: ENCODING,
        sample_rate: RATE,
        payload: STANDARD.encode(audio),
    };
    written(&Sent::Play { media })
}

/// A place in the audio that was sent, which Plivo says back as played
/// when the caller has been played everything before it.
pub(crate) fn checkpoint(stream: &str, name: &str) -> String {
    written(&Sent::Checkpoint { stream, name })
}

/// What Plivo holds and has not played is to be discarded.
pub(crate) fn clear(stream: &str) -> String {
    written(&Sent::Clear { stream })
}

/// The key `key` is to be pressed for the caller.
pub(crate) fn press(key: Key) -> String {
    written(&Sent::Press {
        dtmf: key.as_char().to_string(),
    })
}

/// The document a call is answered with: a stream at `stream` that
/// keeps the call for as long as it is there, carries 16-bit samples at
/// 16 kHz both ways, and is given `parameters` to say as it begins.
pub(crate) fn answer(stream: &str, parameters: &[(&str, &str)]) -> Result<String, Unanswerable> {
    if !stream.starts_with("wss://") {
        return Err(Unanswerable::NotSecure);
    }
    if stream.contains(['?', '#']) {
        return Err(Unanswerable::Query);
    }
    let mut extra = String::new();
    for (name, value) in parameters {
        // The documentation names letters and digits, and nothing else.
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err(Unanswerable::Parameter);
        }
        if !extra.is_empty() {
            extra.push(';');
        }
        extra.push_str(name);
        extra.push('=');
        extra.push_str(&hexed(value));
    }
    if extra.len() > PARAMETERS_AT_MOST {
        return Err(Unanswerable::Parameter);
    }
    let mut document = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response><Stream bidirectional=\"true\" \
         keepCallAlive=\"true\" contentType=\"audio/x-l16;rate=16000\"",
    );
    if !extra.is_empty() {
        document.push_str(" extraHeaders=\"");
        document.push_str(&extra);
        document.push('"');
    }
    document.push('>');
    attribute(stream, &mut document)?;
    document.push_str("</Stream></Response>");
    Ok(document)
}

/// `text` with what is written `%` and two hex digits put back, and, in
/// a query, `+` taken for a space.
fn decoded(text: &str, query: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let escaped = (byte == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escaped {
            out.push(byte);
            at += 3;
        } else {
            out.push(if query && byte == b'+' { b' ' } else { byte });
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The parts of an address: its scheme and authority as they are, its
/// path decoded, and its query.
fn parts(url: &str) -> Option<(&str, &str, String, &str)> {
    let url = url.split('#').next().unwrap_or(url);
    let (scheme, rest) = url.split_once("://")?;
    let ends = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, rest) = rest.split_at(ends);
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    Some((scheme, authority, decoded(path, false), query))
}

/// The query of an address as Plivo signs it: its fields decoded,
/// sorted by name, the first value of a name that is given twice, as
/// `name=value` joined by `&`.
fn sorted_query(query: &str) -> String {
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    for field in query.split('&').filter(|field| !field.is_empty()) {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        fields
            .entry(decoded(name, true))
            .or_insert_with(|| decoded(value, true));
    }
    let pairs: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.join("&")
}

/// The fields of a form as Plivo signs them: by name, and the values of
/// a name that is given twice in their order, each as the name and the
/// value with nothing between.
fn sorted_form(form: &[(String, String)]) -> String {
    let mut fields: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, value) in form {
        fields.entry(name).or_default().push(value);
    }
    let mut text = String::new();
    for (name, mut values) in fields {
        values.sort_unstable();
        for value in values {
            text.push_str(name);
            text.push_str(value);
        }
    }
    text
}

/// What Plivo signs, before the number used once, of a request to `url`
/// with `form`: for the request for a stream, the two ways it has been
/// signed, the newer first.
fn as_signed(url: &str, form: &[(String, String)], body: &[u8]) -> Vec<String> {
    let Some((scheme, authority, path, query)) = parts(url) else {
        return Vec::new();
    };
    let base = format!("{scheme}://{authority}{path}");
    let query = sorted_query(query);
    let streams = matches!(scheme, "ws" | "wss") && form.is_empty() && body.is_empty();
    if streams {
        let newer = if query.is_empty() {
            base
        } else {
            format!("{base}?{query}")
        };
        // Until 23 November 2026, as an address of the web, and without
        // its query.
        let older = format!("http://{authority}{path}");
        return vec![newer, older];
    }
    let mut text = base;
    if !query.is_empty() || !form.is_empty() {
        text.push('?');
        text.push_str(&query);
    }
    if !query.is_empty() && !form.is_empty() {
        text.push('.');
    }
    text.push_str(&sorted_form(form));
    vec![text]
}

fn key_of_token(token: &Secret) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, token.expose().as_bytes())
}

/// Whether a request was signed with `token`.
pub(crate) fn verify(token: &Secret, asked: &Asked<'_>) -> Result<(), Unverified> {
    let said = asked.header(SIGNATURE).ok_or(Unverified::Unsigned)?;
    let nonce = asked.header(NONCE).ok_or(Unverified::Unsigned)?;
    let key = key_of_token(token);
    let signed = as_signed(asked.url, asked.form, asked.body);
    // Each is compared in a time that does not tell how much of it fits.
    let fits = said
        .split(',')
        .filter_map(|one| STANDARD.decode(one.trim()).ok())
        .any(|one| {
            signed.iter().any(|text| {
                let text = format!("{text}.{nonce}");
                hmac::verify(&key, text.as_bytes(), &one).is_ok()
            })
        });
    if fits {
        Ok(())
    } else {
        Err(Unverified::Mismatch)
    }
}

/// The headers Plivo signs `asking` with, for the account whose token
/// is `token`, the newer way.
pub(crate) fn signed(token: &Secret, asking: &Asking<'_>) -> Vec<(&'static str, String)> {
    let Some(text) = as_signed(asking.url, asking.form, asking.body)
        .into_iter()
        .next()
    else {
        return Vec::new();
    };
    let text = format!("{text}.{}", asking.nonce);
    let tag = hmac::sign(&key_of_token(token), text.as_bytes());
    vec![
        (SIGNATURE, STANDARD.encode(tag.as_ref())),
        (NONCE, asking.nonce.to_owned()),
    ]
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use ring::hmac;
    use waveport_adapter_kit::secret::Secret;
    use waveport_domain::event::Key;
    use waveport_ports::audio::{Codec, Rate};

    use super::{
        answer, as_signed, checkpoint, clear, hexed, media, parameters, press, read, signed, verify,
    };
    use crate::{Asked, Asking, Heard, Malformed, Unanswerable, Unverified};

    const FROM_CARRIER: &str = include_str!("../tests/fixtures/plivo/from_carrier.jsonl");
    const TO_CARRIER: &str = include_str!("../tests/fixtures/plivo/to_carrier.jsonl");

    const STREAM: &str = "20170ada-f610-433b-8758-c02a2aab3662";

    #[test]
    fn what_the_documentation_shows_plivo_saying_is_read() {
        let heard: Vec<Heard> = FROM_CARRIER
            .lines()
            .map(|line| read(line).unwrap())
            .collect();
        let [start, audio, key, played, cleared, stop] = heard.as_slice() else {
            panic!("six messages are shown: {heard:?}");
        };
        let Heard::Start(started) = start else {
            panic!("the first begins the call: {start:?}");
        };
        assert_eq!(started.stream, STREAM);
        assert_eq!(started.call, "6b3f7d6c-3c1e-4c8e-9f1a-2a6e0d8c1b11");
        assert_eq!(started.account.as_deref(), Some("MAMADEUPACCOUNTID00"));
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
        assert_eq!(*played, Heard::Mark("r0.320".to_owned()));
        assert_eq!(*cleared, Heard::Other);
        assert_eq!(*stop, Heard::Stop);
    }

    #[test]
    fn a_stream_of_other_audio_than_was_asked_for_is_not_taken() {
        let start = |encoding: &str, rate: &str| {
            format!(
                "{{\"event\":\"start\",\"start\":{{\"callId\":\"c\",\"streamId\":\"s\",\
                 \"mediaFormat\":{{\"encoding\":\"{encoding}\",\"sampleRate\":{rate}}}}}}}"
            )
        };
        // A rate written as text is the same rate.
        for rate in ["16000", "\"16000\""] {
            assert!(
                matches!(read(&start("audio/x-l16", rate)), Ok(Heard::Start(_))),
                "{rate}"
            );
        }
        for (encoding, rate) in [
            ("audio/x-l16", "8000"),
            ("audio/x-mulaw", "8000"),
            ("audio/x-mulaw", "16000"),
            ("audio/x-l16", "\"x\""),
        ] {
            assert_eq!(
                read(&start(encoding, rate)),
                Err(Malformed::Format),
                "{encoding} {rate}"
            );
        }
        assert_eq!(read(r#"{"event":"start"}"#), Err(Malformed::Message));
    }

    #[test]
    fn what_a_stream_was_given_to_say_is_read_with_either_separator() {
        let written = format!("ticket={};note={}", hexed("wpc1_a"), hexed("a b"));
        let read = parameters(&written);
        assert_eq!(read.get("ticket").map(String::as_str), Some("wpc1_a"));
        assert_eq!(read.get("note").map(String::as_str), Some("a b"));
        assert_eq!(parameters(&written.replace(';', ",")), read);
        // What is not written as this module writes it is not one of its
        // parameters.
        for none in ["", "ticket", "ticket=xyz", "ticket=abc", "=6162"] {
            assert!(!parameters(none).contains_key("ticket"), "{none}");
        }
    }

    #[test]
    fn what_is_sent_is_what_the_documentation_shows() {
        let shown: Vec<&str> = TO_CARRIER.lines().collect();
        assert_eq!(
            [
                media(&[0, 0, 1, 0, 2, 0, 3, 0, 4, 0]),
                checkpoint(STREAM, "r0.320"),
                clear(STREAM),
                press(Key::Five),
            ],
            shown[..]
        );
    }

    #[test]
    fn a_call_is_answered_with_a_stream_that_keeps_it_and_says_what_it_was_given() {
        let answered = answer("wss://voice.example/stream", &[("ticket", "wpc1_a&b")]).unwrap();
        assert_eq!(
            answered,
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response><Stream bidirectional=\"true\" \
                 keepCallAlive=\"true\" contentType=\"audio/x-l16;rate=16000\" \
                 extraHeaders=\"ticket={}\">wss://voice.example/stream</Stream></Response>",
                hexed("wpc1_a&b")
            )
        );
        let two = answer("wss://voice.example/stream", &[("a", "1"), ("b", "2")]).unwrap();
        assert!(two.contains("extraHeaders=\"a=31;b=32\""), "{two}");
        let none = answer("wss://voice.example/stream", &[]).unwrap();
        assert!(!none.contains("extraHeaders"), "{none}");
        let long = "x".repeat(300);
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
                &[("a_b", "x")],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[("a", long.as_str())],
                Unanswerable::Parameter,
            ),
        ] {
            assert_eq!(
                answer(stream, parameters),
                Err(why),
                "{stream} {parameters:?}"
            );
        }
    }

    fn form(fields: &[(&str, &str)]) -> Vec<(String, String)> {
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn what_is_signed_is_what_plivo_s_libraries_sign() {
        // A form that is posted: the address, a `?`, and its fields by
        // name, each with its value.
        let posted = form(&[
            ("To", "+15550101"),
            ("CallUUID", "u1"),
            ("From", "+15550100"),
        ]);
        assert_eq!(
            as_signed(
                "https://voice.example/v1/telephony/plivo/voice",
                &posted,
                b"x"
            ),
            ["https://voice.example/v1/telephony/plivo/voice?CallUUIDu1From+15550100To+15550101"]
        );
        // A query is sorted, and comes before them with a point.
        assert_eq!(
            as_signed(
                "https://voice.example:8443/a%20b?z=1&a=2&a=3",
                &posted,
                b"x"
            ),
            ["https://voice.example:8443/a b?a=2&z=1.CallUUIDu1From+15550100To+15550101"]
        );
        // Nothing posted: the address alone, with its query.
        assert_eq!(
            as_signed("https://voice.example/voice", &[], b""),
            ["https://voice.example/voice"]
        );
        assert_eq!(
            as_signed("https://voice.example/voice?b=1&a=2", &[], b""),
            ["https://voice.example/voice?a=2&b=1"]
        );
        // A field given twice is signed with each of its values, sorted.
        let twice = form(&[("A", "2"), ("A", "1")]);
        assert_eq!(
            as_signed("https://v.example/x", &twice, b"x"),
            ["https://v.example/x?A1A2"]
        );
        // A stream, the newer way and the older.
        assert_eq!(
            as_signed("wss://voice.example/v1/telephony/plivo/stream", &[], b""),
            [
                "wss://voice.example/v1/telephony/plivo/stream",
                "http://voice.example/v1/telephony/plivo/stream"
            ]
        );
    }

    #[test]
    fn a_request_is_the_carrier_s_when_one_of_its_signatures_was_made_with_the_token() {
        let token = Secret::new("a-made-up-token");
        let posted = form(&[("CallUUID", "u1"), ("From", "+15550100")]);
        let url = "https://voice.example/v1/telephony/plivo/voice";
        let asking = Asking {
            url,
            form: &posted,
            body: b"CallUUID=u1&From=%2B15550100",
            at: UNIX_EPOCH,
            nonce: "05429567804466091622",
        };
        let headers = signed(&token, &asking);
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let asked = |headers, form| Asked {
            url,
            headers,
            form,
            body: b"CallUUID=u1&From=%2B15550100",
            at: UNIX_EPOCH,
        };
        assert_eq!(verify(&token, &asked(&headers, &posted)), Ok(()));
        // One of several, for an account with more than one token.
        let several = format!("bm90IHRoaXMgb25l, {}", headers[0].1);
        let headers_of_several = [(headers[0].0, several.as_str()), headers[1]];
        assert_eq!(verify(&token, &asked(&headers_of_several, &posted)), Ok(()));
        // Another token, other fields, another number.
        assert_eq!(
            verify(&Secret::new("another"), &asked(&headers, &posted)),
            Err(Unverified::Mismatch)
        );
        let other = form(&[("CallUUID", "u2"), ("From", "+15550100")]);
        assert_eq!(
            verify(&token, &asked(&headers, &other)),
            Err(Unverified::Mismatch)
        );
        let renumbered = [headers[0], (headers[1].0, "1")];
        assert_eq!(
            verify(&token, &asked(&renumbered, &posted)),
            Err(Unverified::Mismatch)
        );
        assert_eq!(
            verify(&token, &asked(&headers[..1], &posted)),
            Err(Unverified::Unsigned)
        );
        assert_eq!(
            verify(&token, &asked(&[], &posted)),
            Err(Unverified::Unsigned)
        );
    }

    #[test]
    fn a_stream_signed_the_older_way_is_taken_too() {
        let token = Secret::new("a-made-up-token");
        let url = "wss://voice.example/v1/telephony/plivo/stream";
        let older = "http://voice.example/v1/telephony/plivo/stream.7";
        let key = hmac::Key::new(hmac::HMAC_SHA256, token.expose().as_bytes());
        let signature = STANDARD.encode(hmac::sign(&key, older.as_bytes()).as_ref());
        let headers = [
            ("x-plivo-signature-v3", signature.as_str()),
            ("x-plivo-signature-v3-nonce", "7"),
        ];
        let asked = Asked {
            url,
            headers: &headers,
            form: &[],
            body: &[],
            at: UNIX_EPOCH,
        };
        assert_eq!(verify(&token, &asked), Ok(()));
    }

    #[test]
    fn what_is_not_the_caller_s_or_not_known_is_passed_over_and_what_is_no_message_is_not_taken() {
        for other in [
            r#"{"event":"media","media":{"track":"outbound","payload":"AAA="}}"#,
            r#"{"event":"dtmf","dtmf":{"digit":"12"}}"#,
            r#"{"event":"clearedAudio","streamId":"s"}"#,
            r#"{"event":"what_comes_next"}"#,
        ] {
            assert_eq!(read(other), Ok(Heard::Other), "{other}");
        }
        assert_eq!(
            read(r#"{"event":"media","media":{"payload":"not base64!"}}"#),
            Err(Malformed::Audio)
        );
        let two = r#"{"event":"start","start":{"callId":"c","streamId":"s","mediaFormat":{"encoding":"audio/x-l16","sampleRate":16000,"channels":2}}}"#;
        assert_eq!(read(two), Err(Malformed::Format));
    }

    #[test]
    fn a_pair_is_read_with_space_around_it_and_a_value_that_is_no_text_is_not() {
        let spaced = format!("ticket={} ; note={}", hexed("t"), hexed("n"));
        let read = parameters(&spaced);
        assert_eq!(read.get("ticket").map(String::as_str), Some("t"));
        assert_eq!(read.get("note").map(String::as_str), Some("n"));
        assert!(!parameters("ticket=ff").contains_key("ticket"));
    }

    #[test]
    fn what_a_stream_is_to_say_holds_512_bytes_and_its_address_is_written_as_text() {
        // `tickets=` and 504 hex digits are 512 bytes; two more are too
        // many.
        let value = "a".repeat(252);
        let at_most = answer("wss://voice.example/stream", &[("tickets", &value)]);
        assert!(at_most.is_ok(), "{at_most:?}");
        let value = "a".repeat(253);
        assert_eq!(
            answer("wss://voice.example/stream", &[("tickets", &value)]),
            Err(Unanswerable::Parameter)
        );
        let answered = answer("wss://voice.example/a&b", &[]).unwrap();
        assert!(
            answered.contains(">wss://voice.example/a&amp;b</Stream>"),
            "{answered}"
        );
    }

    #[test]
    fn a_query_is_signed_as_its_fields_read() {
        assert_eq!(
            as_signed("https://voice.example/voice?b=a+b%2Bc&a=1", &[], b""),
            ["https://voice.example/voice?a=1&b=a b+c"]
        );
        // The request for a stream with a query, the newer way.
        assert_eq!(
            as_signed("wss://voice.example/stream?id=2&a=1", &[], b"")[0],
            "wss://voice.example/stream?a=1&id=2"
        );
    }
}
