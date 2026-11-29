//! Telnyx's media streaming, as its documentation has it.
//!
//! Read on 29 November 2026: "Media Streaming", "Stream call media over
//! WebSocket", the TeXML verbs `<Stream>` and `<Connect>`, "TeXML
//! instruction fetching", and "Receiving webhooks" for how a request is
//! signed. Nothing here was held against a call yet.
//!
//! Everything in this module is a function of what it is given: what a
//! message says, what is written, what an answer document holds, and
//! whether a request was signed with the account's key.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use ring::signature::{ED25519, Ed25519KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use waveport_adapter_kit::secret::Secret;
use waveport_ports::audio::{Codec, Law, Rate};

use crate::{
    Asked, AskedAbout, Asking, Heard, Malformed, Started, Unanswerable, Unverified, attribute,
    key_of,
};

/// The header a request of Telnyx's is signed in.
const SIGNATURE: &str = "telnyx-signature-ed25519";

/// The header that says when it was signed, in seconds since 1970.
const SIGNED_AT: &str = "telnyx-timestamp";

/// How far from when it arrives a request may say it was signed.
const WITHIN_SECONDS: u64 = 5 * 60;

/// The parameter that gives the stream the name of the call it was
/// asked about, which the stream names otherwise.
pub(crate) const CALL: &str = "waveport_call";

/// The parameter that gives the stream the account the call is of.
pub(crate) const ACCOUNT: &str = "waveport_account";

/// The least audio a message may hold: 20 ms of samples of two bytes at
/// 16 kHz.
const LEAST: usize = 640;

/// How long the name and the value of a `<Parameter>` may be together.
/// Telnyx's documentation does not say: this is Twilio's, whose
/// documents TeXML follows.
const PARAMETER_AT_MOST: usize = 500;

/// What Telnyx says on a stream.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Said {
    Connected {},
    Start {
        stream_id: String,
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
    /// An event of a kind that is not known here, an error among them.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Start {
    call_control_id: String,
    #[serde(default)]
    custom_parameters: BTreeMap<String, String>,
    media_format: MediaFormat,
}

#[derive(Deserialize)]
struct MediaFormat {
    encoding: String,
    sample_rate: u32,
    #[serde(default = "one")]
    channels: u32,
}

const fn one() -> u32 {
    1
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

#[derive(Deserialize, Serialize)]
struct Mark {
    name: String,
}

/// How audio that a stream says it carries is written, if it is taken.
fn heard(format: &MediaFormat) -> Result<Codec, Malformed> {
    // "The codec value is case sensitive", the reference of its commands
    // says.
    let is = |name: &str| format.encoding == name;
    match (format.sample_rate, format.channels) {
        (16_000, 1) if is("L16") => Ok(Codec::Pcm(Rate::Hz16000)),
        (8_000, 1) if is("PCMU") => Ok(Codec::G711(Law::Mu)),
        (8_000, 1) if is("PCMA") => Ok(Codec::G711(Law::A)),
        _ => Err(Malformed::Format),
    }
}

/// What Telnyx says in one message.
pub(crate) fn read(text: &str) -> Result<Heard, Malformed> {
    let said: Said = serde_json::from_str(text).map_err(|_| Malformed::Message)?;
    Ok(match said {
        Said::Connected {} => Heard::Hello,
        Said::Start { stream_id, start } => {
            let heard = heard(&start.media_format)?;
            let mut parameters = start.custom_parameters;
            // The name the call was asked about, which the answer gave
            // the stream to say. A stream of another answer's names the
            // call as Telnyx's commands do.
            let call = parameters.remove(CALL).unwrap_or(start.call_control_id);
            let account = parameters.remove(ACCOUNT);
            Heard::Start(Started {
                stream: stream_id,
                call,
                account,
                parameters,
                heard,
            })
        }
        Said::Media { media } => {
            // A stream that a call is connected to carries what the
            // caller says and nothing else.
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
        Said::Mark { mark } => Heard::Mark(mark.name),
        Said::Stop {} => Heard::Stop,
        Said::Other => Heard::Other,
    })
}

/// What is sent to Telnyx: `media`, `mark` and `clear`, which is all a
/// stream takes.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Sent {
    Media { media: Payload },
    Mark { mark: Mark },
    Clear {},
}

#[derive(Serialize)]
struct Payload {
    payload: String,
}

fn written(message: &Sent) -> String {
    // A value of these shapes is always written.
    serde_json::to_string(message).unwrap_or_default()
}

/// Audio for the caller: samples of two bytes, low byte first, at
/// 16 kHz. Less than 20 ms is made up to that with silence, which is
/// the least a message may hold.
pub(crate) fn media(audio: &[u8]) -> String {
    let payload = if audio.len() < LEAST {
        let mut padded = audio.to_vec();
        padded.resize(LEAST, 0);
        STANDARD.encode(padded)
    } else {
        STANDARD.encode(audio)
    };
    written(&Sent::Media {
        media: Payload { payload },
    })
}

/// A place in the audio that was sent, which Telnyx says back when the
/// caller has been played everything before it.
pub(crate) fn mark(name: &str) -> String {
    let mark = Mark {
        name: name.to_owned(),
    };
    written(&Sent::Mark { mark })
}

/// What Telnyx holds and has not played is to be discarded.
pub(crate) fn clear() -> String {
    written(&Sent::Clear {})
}

/// The document a call is answered with: connect it to a stream at
/// `stream` that plays 16-bit samples at 16 kHz and does not connect
/// again by itself, and give the stream `parameters` to say as it
/// begins, with the call it is of.
pub(crate) fn answer(
    stream: &str,
    about: AskedAbout<'_>,
    parameters: &[(&str, &str)],
) -> Result<String, Unanswerable> {
    if !stream.starts_with("wss://") {
        return Err(Unanswerable::NotSecure);
    }
    if stream.contains(['?', '#']) {
        return Err(Unanswerable::Query);
    }
    let mut document =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response><Connect><Stream url=\"");
    attribute(stream, &mut document)?;
    document.push_str(
        "\" bidirectionalMode=\"rtp\" bidirectionalCodec=\"L16\" \
         bidirectionalSamplingRate=\"16000\" enableReconnect=\"false\">",
    );
    let ours = [
        Some((CALL, about.call)),
        about.account.map(|account| (ACCOUNT, account)),
    ];
    let theirs = parameters.iter().map(|(name, value)| {
        // The names the stream says the call by are this module's.
        if [CALL, ACCOUNT].contains(name) {
            Err(Unanswerable::Parameter)
        } else {
            Ok((*name, *value))
        }
    });
    for parameter in theirs.chain(ours.into_iter().flatten().map(Ok)) {
        let (name, value) = parameter?;
        let long = name.chars().count() + value.chars().count() >= PARAMETER_AT_MOST;
        if name.is_empty() || long {
            return Err(Unanswerable::Parameter);
        }
        document.push_str("<Parameter name=\"");
        attribute(name, &mut document)?;
        document.push_str("\" value=\"");
        attribute(value, &mut document)?;
        document.push_str("\"/>");
    }
    document.push_str("</Stream></Connect></Response>");
    Ok(document)
}

/// The public key `key` holds: 32 bytes of Ed25519, in base64, as
/// Telnyx's portal shows it.
pub(crate) fn public_key(key: &Secret) -> Result<[u8; 32], &'static str> {
    STANDARD
        .decode(key.expose().trim())
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .ok_or("Telnyx's public key is 32 bytes of Ed25519, in base64, as its portal shows it")
}

/// Seconds since 1970 at `at`. A time before is none.
fn seconds(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// What is signed of a request that says it was signed at `signed_at`:
/// that, a stroke, and its body, or for the request for a stream, which
/// has none, the address of the stream.
fn signed_text(signed_at: &str, url: &str, body: &[u8], form: &[(String, String)]) -> Vec<u8> {
    let streams = (url.starts_with("wss://") || url.starts_with("ws://"))
        && body.is_empty()
        && form.is_empty();
    let mut text = Vec::with_capacity(signed_at.len() + 1 + body.len().max(url.len()));
    text.extend_from_slice(signed_at.as_bytes());
    text.push(b'|');
    text.extend_from_slice(if streams { url.as_bytes() } else { body });
    text
}

/// Whether a request was signed with the key whose public half is `key`,
/// in the last five minutes.
pub(crate) fn verify(key: &Secret, asked: &Asked<'_>) -> Result<(), Unverified> {
    let said = asked.header(SIGNATURE).ok_or(Unverified::Unsigned)?;
    let signed_at = asked.header(SIGNED_AT).ok_or(Unverified::Unsigned)?;
    let said = STANDARD
        .decode(said.trim())
        .map_err(|_| Unverified::Mismatch)?;
    let signed_at = signed_at.trim();
    let when: u64 = signed_at.parse().map_err(|_| Unverified::Mismatch)?;
    if seconds(asked.at).abs_diff(when) > WITHIN_SECONDS {
        return Err(Unverified::Stale);
    }
    // A key that is none was refused when it was given: nothing fits it.
    let key = public_key(key).map_err(|_| Unverified::Mismatch)?;
    let text = signed_text(signed_at, asked.url, asked.body, asked.form);
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&text, &said)
        .map_err(|_| Unverified::Mismatch)
}

/// The headers Telnyx signs `asking` with, for the account whose key
/// pair has the seed `seed`, in base64. None for a seed that is not 32
/// bytes.
pub(crate) fn signed(seed: &Secret, asking: &Asking<'_>) -> Vec<(&'static str, String)> {
    let Some(pair) = STANDARD
        .decode(seed.expose().trim())
        .ok()
        .and_then(|seed| Ed25519KeyPair::from_seed_unchecked(&seed).ok())
    else {
        return Vec::new();
    };
    let signed_at = seconds(asking.at).to_string();
    let text = signed_text(&signed_at, asking.url, asking.body, asking.form);
    let signature = STANDARD.encode(pair.sign(&text).as_ref());
    vec![(SIGNATURE, signature), (SIGNED_AT, signed_at)]
}

/// The public key of the key pair whose seed is `seed`, in base64. For
/// whoever stands in for Telnyx.
pub(crate) fn public_of(seed: &[u8; 32]) -> Option<String> {
    use ring::signature::KeyPair as _;
    let pair = Ed25519KeyPair::from_seed_unchecked(seed).ok()?;
    Some(STANDARD.encode(pair.public_key().as_ref()))
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::{SystemTime, UNIX_EPOCH};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use waveport_adapter_kit::secret::Secret;
    use waveport_domain::event::Key;
    use waveport_ports::audio::{Codec, Law, Rate};

    use super::{
        ACCOUNT, CALL, LEAST, answer, clear, mark, media, public_of, read, signed, verify,
    };
    use crate::{Asked, AskedAbout, Asking, Heard, Malformed, Unanswerable, Unverified};

    const FROM_CARRIER: &str = include_str!("../tests/fixtures/telnyx/from_carrier.jsonl");
    const TO_CARRIER: &str = include_str!("../tests/fixtures/telnyx/to_carrier.jsonl");

    const STREAM: &str = "32de0dea-53cb-4b21-89b4-9bbe2ebc4a8d";

    /// A seed of a key pair, made up for these tests.
    const SEED: [u8; 32] = [7; 32];

    const ABOUT: AskedAbout<'static> = AskedAbout {
        call: "CA-made-up",
        account: Some("AC-made-up"),
    };

    #[test]
    fn what_the_documentation_shows_telnyx_saying_is_read() {
        let heard: Vec<Heard> = FROM_CARRIER
            .lines()
            .map(|line| read(line).unwrap())
            .collect();
        let [hello, start, audio, key, marked, stop, error] = heard.as_slice() else {
            panic!("seven messages are shown: {heard:?}");
        };
        assert_eq!(*hello, Heard::Hello);
        let Heard::Start(started) = start else {
            panic!("the second begins the call: {start:?}");
        };
        assert_eq!(started.stream, STREAM);
        // The call and the account are what the answer gave the stream
        // to say, and are no parameters of the server's.
        assert_eq!(started.call, "CA-made-up");
        assert_eq!(started.account.as_deref(), Some("AC-made-up"));
        let parameters: Vec<(&str, &str)> = started
            .parameters
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(parameters, [("ticket", "wpc1_madeup")]);
        assert_eq!(started.heard, Codec::Pcm(Rate::Hz16000));
        assert_eq!(
            *audio,
            Heard::Audio(vec![0, 0, 1, 0, 2, 0, 3, 0, 4, 0].into())
        );
        assert_eq!(*key, Heard::Key(Key::One));
        assert_eq!(*marked, Heard::Mark("r0.320".to_owned()));
        assert_eq!(*stop, Heard::Stop);
        // An error is told where the daemon runs by whoever reads it;
        // the call goes on.
        assert_eq!(*error, Heard::Other);
    }

    #[test]
    fn a_stream_says_how_its_audio_is_written_and_a_stream_of_another_answer_says_its_call() {
        let start = |encoding: &str, rate: u32, parameters: &str| {
            format!(
                "{{\"event\":\"start\",\"stream_id\":\"s\",\"start\":{{\"call_control_id\":\"v3:c\",\
                 \"custom_parameters\":{{{parameters}}},\"media_format\":{{\"encoding\":\"{encoding}\",\
                 \"sample_rate\":{rate},\"channels\":1}}}}}}"
            )
        };
        for (encoding, rate, codec) in [
            ("L16", 16_000, Codec::Pcm(Rate::Hz16000)),
            ("PCMU", 8_000, Codec::G711(Law::Mu)),
            ("PCMA", 8_000, Codec::G711(Law::A)),
        ] {
            let Ok(Heard::Start(started)) = read(&start(encoding, rate, "")) else {
                panic!("{encoding} at {rate}");
            };
            assert_eq!(started.heard, codec);
            // No parameters of this module's: the call is as Telnyx's
            // commands name it.
            assert_eq!((started.call.as_str(), started.account), ("v3:c", None));
        }
        for (encoding, rate) in [
            ("L16", 8_000),
            ("G722", 8_000),
            ("OPUS", 16_000),
            ("PCMU", 16_000),
        ] {
            assert_eq!(
                read(&start(encoding, rate, "")),
                Err(Malformed::Format),
                "{encoding}"
            );
        }
        let stereo = start("L16", 16_000, "").replace("\"channels\":1", "\"channels\":2");
        assert_eq!(read(&stereo), Err(Malformed::Format));
        let two = start("L16", 16_000, "\"ticket\":\"t\",\"waveport_call\":\"CA1\"");
        let Ok(Heard::Start(started)) = read(&two) else {
            panic!("{two}");
        };
        assert_eq!((started.call.as_str(), started.account), ("CA1", None));
        assert_eq!(started.parameters.len(), 1);
    }

    #[test]
    fn what_is_not_the_caller_s_or_not_known_is_passed_over_and_what_is_no_message_is_not_taken() {
        for other in [
            r#"{"event":"media","media":{"track":"outbound","chunk":"1","timestamp":"0","payload":"AAA="}}"#,
            r#"{"event":"dtmf","dtmf":{"digit":"12"}}"#,
            r#"{"event":"dtmf","dtmf":{"digit":"x"}}"#,
            r#"{"event":"what_comes_next","what":"it is"}"#,
        ] {
            assert_eq!(read(other), Ok(Heard::Other), "{other}");
        }
        for (none, why) in [
            ("", Malformed::Message),
            ("{}", Malformed::Message),
            (r#"{"event":"media"}"#, Malformed::Message),
            (
                r#"{"event":"media","media":{"payload":"not base64!"}}"#,
                Malformed::Audio,
            ),
        ] {
            assert_eq!(read(none), Err(why), "{none}");
        }
    }

    #[test]
    fn what_is_sent_is_what_the_documentation_shows() {
        let audio: Vec<u8> = (0..LEAST).map(|n| u8::try_from(n % 251).unwrap()).collect();
        let [shown_media, shown_mark, shown_clear] = TO_CARRIER.lines().collect::<Vec<_>>()[..]
        else {
            panic!("three messages are shown");
        };
        let same = |written: &str, shown: &str| {
            let written: serde_json::Value = serde_json::from_str(written).unwrap();
            let shown: serde_json::Value = serde_json::from_str(shown).unwrap();
            // The same fields, whatever their values.
            let keys = |value: &serde_json::Value| {
                value["media"]
                    .as_object()
                    .map(|o| o.keys().cloned().collect::<Vec<_>>())
            };
            assert_eq!(written["event"], shown["event"]);
            assert_eq!(keys(&written), keys(&shown));
            assert_eq!(
                written.as_object().unwrap().len(),
                shown.as_object().unwrap().len()
            );
        };
        same(&media(&audio), shown_media);
        same(&mark("r0.320"), shown_mark);
        assert_eq!(clear(), shown_clear);
        assert_eq!(mark("r0.320"), shown_mark);
        // 20 ms or more is sent as it is, and less is made up to 20 ms
        // with silence.
        let payload = |written: &str| -> Vec<u8> {
            let value: serde_json::Value = serde_json::from_str(written).unwrap();
            STANDARD
                .decode(value["media"]["payload"].as_str().unwrap())
                .unwrap()
        };
        assert_eq!(payload(&media(&audio)), audio);
        let short = payload(&media(&[1, 0, 2, 0]));
        assert_eq!(short.len(), LEAST);
        assert_eq!(&short[..4], &[1, 0, 2, 0]);
        assert!(short[4..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_call_is_answered_with_a_stream_of_sixteen_kilohertz_that_says_its_call() {
        let answered = answer("wss://voice.example/stream", ABOUT, &[("ticket", "a&b")]).unwrap();
        assert_eq!(
            answered,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response><Connect>\
             <Stream url=\"wss://voice.example/stream\" bidirectionalMode=\"rtp\" \
             bidirectionalCodec=\"L16\" bidirectionalSamplingRate=\"16000\" \
             enableReconnect=\"false\"><Parameter name=\"ticket\" value=\"a&amp;b\"/>\
             <Parameter name=\"waveport_call\" value=\"CA-made-up\"/>\
             <Parameter name=\"waveport_account\" value=\"AC-made-up\"/></Stream></Connect></Response>"
        );
        let answered = answer("wss://voice.example/a&b", ABOUT, &[]).unwrap();
        assert!(
            answered.contains("url=\"wss://voice.example/a&amp;b\""),
            "{answered}"
        );
        let no_account = AskedAbout {
            account: None,
            ..ABOUT
        };
        let answered = answer("wss://voice.example/stream", no_account, &[]).unwrap();
        assert!(
            !answered.contains(ACCOUNT) && answered.contains(CALL),
            "{answered}"
        );
        let long = "x".repeat(499);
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
                &[(CALL, "x")],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[(ACCOUNT, "x")],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[("a", "\u{7}")],
                Unanswerable::Unwritable,
            ),
            (
                "wss://voice.example/stream",
                &[("a", long.as_str())],
                Unanswerable::Parameter,
            ),
        ] {
            assert_eq!(
                answer(stream, ABOUT, parameters),
                Err(why),
                "{stream} {parameters:?}"
            );
        }
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn keys() -> (Secret, Secret) {
        (
            Secret::new(STANDARD.encode(SEED)),
            Secret::new(public_of(&SEED).unwrap()),
        )
    }

    #[test]
    fn a_request_is_the_carrier_s_when_it_was_signed_with_its_key_in_the_last_five_minutes() {
        let (seed, public) = keys();
        let body = b"AccountSid=AC1&CallSid=CA1";
        let form = vec![
            ("AccountSid".to_owned(), "AC1".to_owned()),
            ("CallSid".to_owned(), "CA1".to_owned()),
        ];
        let url = "https://voice.example/v1/telephony/telnyx/voice";
        let asking = |when| Asking {
            url,
            form: &form,
            body,
            at: at(when),
            nonce: "",
        };
        let headers = signed(&seed, &asking(1_800_000_000));
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let asked = |headers, body: &'static [u8], when| Asked {
            url,
            headers,
            form: &form,
            body,
            at: at(when),
        };
        assert_eq!(
            verify(&public, &asked(&headers, body, 1_800_000_000)),
            Ok(())
        );
        // Five minutes either way is taken, and no more.
        assert_eq!(
            verify(&public, &asked(&headers, body, 1_800_000_300)),
            Ok(())
        );
        assert_eq!(
            verify(&public, &asked(&headers, body, 1_799_999_700)),
            Ok(())
        );
        for when in [1_800_000_301, 1_799_999_699, 0] {
            assert_eq!(
                verify(&public, &asked(&headers, body, when)),
                Err(Unverified::Stale),
                "{when}"
            );
        }
        // Another body, another key, or another time than was signed.
        assert_eq!(
            verify(
                &public,
                &asked(&headers, b"AccountSid=AC1&CallSid=CA2", 1_800_000_000)
            ),
            Err(Unverified::Mismatch)
        );
        let other = Secret::new(public_of(&[8; 32]).unwrap());
        assert_eq!(
            verify(&other, &asked(&headers, body, 1_800_000_000)),
            Err(Unverified::Mismatch)
        );
        let moved: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| {
                (
                    *name,
                    if *name == "telnyx-timestamp" {
                        "1800000001"
                    } else {
                        value
                    },
                )
            })
            .collect();
        assert_eq!(
            verify(&public, &asked(&moved, body, 1_800_000_000)),
            Err(Unverified::Mismatch)
        );
        // Without a signature, or without its time.
        assert_eq!(
            verify(&public, &asked(&[], body, 1_800_000_000)),
            Err(Unverified::Unsigned)
        );
        assert_eq!(
            verify(&public, &asked(&headers[..1], body, 1_800_000_000)),
            Err(Unverified::Unsigned)
        );
        // A key that is no key fits nothing.
        assert_eq!(
            verify(
                &Secret::new("not a key"),
                &asked(&headers, body, 1_800_000_000)
            ),
            Err(Unverified::Mismatch)
        );
    }

    #[test]
    fn the_request_for_a_stream_is_signed_over_its_address() {
        let (seed, public) = keys();
        let url = "wss://voice.example/v1/telephony/telnyx/stream";
        let asking = Asking {
            url,
            form: &[],
            body: &[],
            at: at(1_800_000_000),
            nonce: "",
        };
        let headers = signed(&seed, &asking);
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let asked = |url| Asked {
            url,
            headers: &headers,
            form: &[],
            body: &[],
            at: at(1_800_000_000),
        };
        assert_eq!(verify(&public, &asked(url)), Ok(()));
        assert_eq!(
            verify(
                &public,
                &asked("wss://voice.example/v1/telephony/telnyx/other")
            ),
            Err(Unverified::Mismatch)
        );
    }

    #[test]
    fn what_is_signed_is_the_time_a_stroke_and_the_body() {
        use ring::signature::Ed25519KeyPair;
        // Signed as the documentation and Telnyx's own library say, and
        // not by this module.
        let pair = Ed25519KeyPair::from_seed_unchecked(&SEED).unwrap();
        let signature = STANDARD.encode(pair.sign(b"1800000000|AccountSid=AC1").as_ref());
        let headers = [
            ("telnyx-signature-ed25519", signature.as_str()),
            ("telnyx-timestamp", "1800000000"),
        ];
        let (_, public) = keys();
        let asked = |headers, body: &'static [u8]| Asked {
            url: "https://voice.example/v1/telephony/telnyx/voice",
            headers,
            form: &[],
            body,
            at: at(1_800_000_000),
        };
        assert_eq!(verify(&public, &asked(&headers, b"AccountSid=AC1")), Ok(()));
        // A signature that is no base64, or a time that is no number, fit
        // nothing: they are not a request that is unsigned.
        let unreadable = [("telnyx-signature-ed25519", "not base64!"), headers[1]];
        assert_eq!(
            verify(&public, &asked(&unreadable, b"AccountSid=AC1")),
            Err(Unverified::Mismatch)
        );
        let timeless = [headers[0], ("telnyx-timestamp", "soon")];
        assert_eq!(
            verify(&public, &asked(&timeless, b"AccountSid=AC1")),
            Err(Unverified::Mismatch)
        );
    }

    #[test]
    fn a_public_key_is_thirty_two_bytes_in_base64() {
        let (_, public) = keys();
        assert!(super::public_key(&public).is_ok());
        // As it is pasted from a portal, with space around it.
        let spaced = Secret::new(format!("  {}\n", public.expose()));
        assert!(super::public_key(&spaced).is_ok());
        for none in [
            "",
            "not a key",
            "AAAA",
            &STANDARD.encode([1_u8; 31]),
            &STANDARD.encode([1_u8; 33]),
        ] {
            assert!(super::public_key(&Secret::new(none)).is_err(), "{none}");
        }
    }
}
