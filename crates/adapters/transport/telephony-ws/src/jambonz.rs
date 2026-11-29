//! jambonz's `listen`, as its documentation has it.
//!
//! Read on 29 November 2026: the page of the verb `listen`, the call
//! webhook, and "Securing HTTP endpoints"; where those do not say, the
//! source of its feature server and of its Node library, which is said
//! beside each. Nothing here was held against a call yet.
//!
//! Everything in this module is a function of what it is given: what a
//! message says, what is written, what an answer holds, and whether a
//! request was signed with the account's webhook secret.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;
use serde_json::{Value, json};
use waveport_adapter_kit::secret::Secret;
use waveport_ports::audio::{Codec, Rate};

use crate::{Asked, Asking, Heard, Malformed, Started, Unanswerable, Unverified, key_of};

/// The subprotocol jambonz asks its stream to speak (its Node library).
pub(crate) const SUBPROTOCOL: &str = "audio.drachtio.org";

/// What jambonz is told when the stream is over and it asks what
/// follows: that the call ends.
pub(crate) const HANG_UP: &str = r#"[{"verb":"hangup"}]"#;

/// The header a request of jambonz's is signed in: `t=<seconds>,v1=<hex>`.
const SIGNATURE: &str = "jambonz-signature";

/// The header the stream's name and password are in.
const AUTHORIZATION: &str = "authorization";

/// The name the stream is asked for with. Its password is the account's
/// webhook secret, which jambonz holds already.
const NAME: &str = "jambonz";

/// How far from when it arrives a request may say it was signed (its
/// Node library).
const WITHIN_SECONDS: u64 = 5 * 60;

/// The name what the answer gives the stream to say is kept under: jambonz
/// puts it beside what it says of the call, and would let it take the
/// place of that.
const OURS: &str = "waveport";

/// What jambonz says in one message of text. Its audio comes in messages
/// of bytes.
pub(crate) fn read(text: &str) -> Result<Heard, Malformed> {
    let said: Value = serde_json::from_str(text).map_err(|_| Malformed::Message)?;
    if !said.is_object() {
        return Err(Malformed::Message);
    }
    // The first message, which is what is known of the call.
    if let Some(call) = said.get("callSid").and_then(Value::as_str) {
        if said.get("sampleRate").and_then(Value::as_u64) != Some(16_000) {
            return Err(Malformed::Format);
        }
        let parameters: BTreeMap<String, String> = said
            .get(OURS)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
            .collect();
        return Ok(Heard::Start(Started {
            stream: call.to_owned(),
            call: call.to_owned(),
            account: said
                .get("accountSid")
                .and_then(Value::as_str)
                .map(str::to_owned),
            parameters,
            heard: Codec::Pcm(Rate::Hz16000),
        }));
    }
    if said.get("event").and_then(Value::as_str) == Some("dtmf") {
        let key = said.get("dtmf").and_then(Value::as_str).and_then(key_of);
        return Ok(key.map_or(Heard::Other, Heard::Key));
    }
    // A mark that was played. One that was thrown away is of audio
    // nobody heard.
    let played = said.get("type").and_then(Value::as_str) == Some("mark")
        && said.pointer("/data/event").and_then(Value::as_str) == Some("playout");
    if played && let Some(name) = said.pointer("/data/name").and_then(Value::as_str) {
        return Ok(Heard::Mark(name.to_owned()));
    }
    Ok(Heard::Other)
}

/// A place in the audio that was sent, which jambonz says back when the
/// caller has been played everything before it.
pub(crate) fn mark(name: &str) -> String {
    json!({"type": "mark", "data": {"name": name}}).to_string()
}

/// What jambonz holds and has not played is to be discarded.
pub(crate) fn kill_audio() -> String {
    json!({"type": "killAudio"}).to_string()
}

/// The verbs a call is answered with: `listen` on a stream at `stream`
/// that carries 16-bit samples at 16 kHz both ways and the keys the
/// caller presses, asked for with the account's webhook secret `key`,
/// which gives the stream `parameters` to say, and when it is over asks
/// beside it what follows (`done`, where the stream is `stream`).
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
    // Where it asks what follows the stream: beside it, over HTTPS.
    let Some((place, _)) = rest.rsplit_once('/') else {
        return Err(Unanswerable::Query);
    };
    let done = format!("https://{place}/done");
    let mut ours = serde_json::Map::new();
    for (name, value) in parameters {
        if name.is_empty() {
            return Err(Unanswerable::Parameter);
        }
        ours.insert((*name).to_owned(), json!(value));
    }
    let verbs = json!([{
        "verb": "listen",
        "url": stream,
        "actionHook": done,
        "sampleRate": 16_000,
        "mixType": "mono",
        "bidirectionalAudio": {"enabled": true, "streaming": true, "sampleRate": 16_000},
        "passDtmf": true,
        "metadata": {OURS: ours},
        "wsAuth": {"username": NAME, "password": key.expose()},
    }]);
    Ok(verbs.to_string())
}

/// Seconds since 1970 at `at`. A time before is none.
fn seconds(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn hex(bytes: &[u8]) -> String {
    use core::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

fn unhexed(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// Whether the request for a stream is one: a WebSocket's address, with
/// no body.
fn streams(url: &str, body: &[u8]) -> bool {
    (url.starts_with("wss://") || url.starts_with("ws://")) && body.is_empty()
}

/// Whether a request was signed with the webhook secret `secret`: its
/// body and the time it was signed, in the last five minutes; or, for
/// the request for a stream, whether it came with the secret it was
/// given to ask with.
pub(crate) fn verify(secret: &Secret, asked: &Asked<'_>) -> Result<(), Unverified> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes());
    if streams(asked.url, asked.body) {
        let said = asked.header(AUTHORIZATION).ok_or(Unverified::Unsigned)?;
        let said = said
            .trim()
            .strip_prefix("Basic ")
            .ok_or(Unverified::Unsigned)?
            .trim();
        let said = STANDARD.decode(said).map_err(|_| Unverified::Mismatch)?;
        // Compared by what the secret makes of each, in a time that tells
        // nothing of how much of them is alike.
        let expected = hmac::sign(&key, format!("{NAME}:{}", secret.expose()).as_bytes());
        return hmac::verify(&key, &said, expected.as_ref()).map_err(|_| Unverified::Mismatch);
    }
    let said = asked.header(SIGNATURE).ok_or(Unverified::Unsigned)?;
    let mut signed_at = None;
    let mut signatures = Vec::new();
    for part in said.split(',') {
        match part.trim().split_once('=') {
            Some(("t", at)) => signed_at = Some(at),
            Some(("v1", signature)) => signatures.push(signature),
            _ => {}
        }
    }
    let signed_at = signed_at.ok_or(Unverified::Mismatch)?;
    let when: u64 = signed_at.parse().map_err(|_| Unverified::Mismatch)?;
    if seconds(asked.at).abs_diff(when) > WITHIN_SECONDS {
        return Err(Unverified::Stale);
    }
    let mut text = Vec::with_capacity(signed_at.len() + 1 + asked.body.len());
    text.extend_from_slice(signed_at.as_bytes());
    text.push(b'.');
    text.extend_from_slice(asked.body);
    let fits = signatures
        .iter()
        .filter_map(|signature| unhexed(signature))
        .any(|signature| hmac::verify(&key, &text, &signature).is_ok());
    if fits {
        Ok(())
    } else {
        Err(Unverified::Mismatch)
    }
}

/// The header jambonz signs `asking` with, for the account whose webhook
/// secret is `secret`: for the request for a stream, the name and the
/// password it was given.
pub(crate) fn signed(secret: &Secret, asking: &Asking<'_>) -> Vec<(&'static str, String)> {
    if streams(asking.url, asking.body) {
        let credentials = STANDARD.encode(format!("{NAME}:{}", secret.expose()));
        return vec![(AUTHORIZATION, format!("Basic {credentials}"))];
    }
    let at = seconds(asking.at);
    let mut text = format!("{at}.").into_bytes();
    text.extend_from_slice(asking.body);
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes());
    let signature = hex(hmac::sign(&key, &text).as_ref());
    vec![(SIGNATURE, format!("t={at},v1={signature}"))]
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::UNIX_EPOCH;

    use ring::hmac;
    use waveport_adapter_kit::secret::Secret;
    use waveport_domain::event::Key;
    use waveport_ports::audio::{Codec, Rate};

    use super::{answer, hex, kill_audio, mark, read, signed, verify};
    use crate::{Asked, Asking, Heard, Malformed, Unanswerable, Unverified};

    const FROM_CARRIER: &str = include_str!("../tests/fixtures/jambonz/from_carrier.jsonl");
    const TO_CARRIER: &str = include_str!("../tests/fixtures/jambonz/to_carrier.jsonl");

    #[test]
    fn what_the_documentation_shows_jambonz_saying_is_read() {
        let heard: Vec<Heard> = FROM_CARRIER
            .lines()
            .map(|line| read(line).unwrap())
            .collect();
        let [start, key, played, cleared] = heard.as_slice() else {
            panic!("four messages are shown: {heard:?}");
        };
        let Heard::Start(started) = start else {
            panic!("the first begins the call: {start:?}");
        };
        assert_eq!(started.call, "8d8c7a6e-1ad6-4c4b-8f3a-6d1b0b1e0a11");
        assert_eq!(
            started.account.as_deref(),
            Some("5e3c7a6e-0000-4c4b-8f3a-6d1b0b1e0a22")
        );
        let parameters: Vec<(&str, &str)> = started
            .parameters
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        // What the answer gave, and not what jambonz says of the call.
        assert_eq!(parameters, [("ticket", "wpc1_madeup")]);
        assert_eq!(started.heard, Codec::Pcm(Rate::Hz16000));
        assert_eq!(*key, Heard::Key(Key::Two));
        assert_eq!(*played, Heard::Mark("r0.320".to_owned()));
        // A mark that was thrown away is of audio nobody heard.
        assert_eq!(*cleared, Heard::Other);
    }

    #[test]
    fn a_stream_of_another_rate_is_not_taken_and_what_is_not_known_is_passed_over() {
        for (other, why) in [
            (r#"{"callSid":"c","sampleRate":8000}"#, Malformed::Format),
            (r#"{"callSid":"c"}"#, Malformed::Format),
            ("", Malformed::Message),
            ("[1]", Malformed::Message),
        ] {
            assert_eq!(read(other), Err(why), "{other}");
        }
        for passed in [
            r#"{"event":"dtmf","dtmf":"12"}"#,
            r#"{"type":"playDone"}"#,
            r#"{"type":"mark","data":{"event":"playout"}}"#,
            r#"{"what":"comes next"}"#,
        ] {
            assert_eq!(read(passed), Ok(Heard::Other), "{passed}");
        }
    }

    #[test]
    fn what_is_sent_is_what_the_documentation_shows() {
        let read = |line: &str| -> serde_json::Value { serde_json::from_str(line).unwrap() };
        let shown: Vec<serde_json::Value> = TO_CARRIER.lines().map(read).collect();
        assert_eq!([read(&mark("r0.320")), read(&kill_audio())], shown[..]);
    }

    #[test]
    fn a_call_is_answered_with_listen_on_a_stream_of_sixteen_kilohertz() {
        let key = Secret::new("a-made-up-webhook-secret");
        let verbs = answer(
            "wss://voice.example/v1/telephony/jambonz/stream",
            &key,
            &[("ticket", "t")],
        )
        .unwrap();
        let verbs: serde_json::Value = serde_json::from_str(&verbs).unwrap();
        assert_eq!(
            verbs,
            serde_json::json!([{
                "verb": "listen",
                "url": "wss://voice.example/v1/telephony/jambonz/stream",
                "actionHook": "https://voice.example/v1/telephony/jambonz/done",
                "sampleRate": 16_000,
                "mixType": "mono",
                "bidirectionalAudio": {"enabled": true, "streaming": true, "sampleRate": 16_000},
                "passDtmf": true,
                "metadata": {"waveport": {"ticket": "t"}},
                "wsAuth": {"username": "jambonz", "password": "a-made-up-webhook-secret"},
            }])
        );
        for (stream, parameters, why) in [
            (
                "ws://voice.example/stream",
                &[][..],
                Unanswerable::NotSecure,
            ),
            ("wss://voice.example/stream?a=1", &[], Unanswerable::Query),
            ("wss://voice.example", &[], Unanswerable::Query),
            (
                "wss://voice.example/stream",
                &[("", "x")],
                Unanswerable::Parameter,
            ),
        ] {
            assert_eq!(answer(stream, &key, parameters), Err(why), "{stream}");
        }
    }

    fn at(seconds: u64) -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn a_request_is_the_carrier_s_when_its_body_and_time_were_signed_with_the_secret() {
        let secret = Secret::new("a-made-up-webhook-secret");
        let body = br#"{"call_sid":"c1","account_sid":"a1"}"#;
        let url = "https://voice.example/v1/telephony/jambonz/voice";
        let asking = Asking {
            url,
            form: &[],
            body,
            at: at(1_800_000_000),
            nonce: "",
        };
        let headers = signed(&secret, &asking);
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let asked = |headers, body: &'static [u8], when| Asked {
            url,
            headers,
            form: &[],
            body,
            at: at(when),
        };
        assert_eq!(
            verify(&secret, &asked(&headers, body, 1_800_000_000)),
            Ok(())
        );
        assert_eq!(
            verify(&secret, &asked(&headers, body, 1_800_000_300)),
            Ok(())
        );
        assert_eq!(
            verify(&secret, &asked(&headers, body, 1_800_000_301)),
            Err(Unverified::Stale)
        );
        assert_eq!(
            verify(&secret, &asked(&headers, body, 1_799_999_699)),
            Err(Unverified::Stale)
        );
        assert_eq!(
            verify(
                &secret,
                &asked(&headers, br#"{"call_sid":"c2"}"#, 1_800_000_000)
            ),
            Err(Unverified::Mismatch)
        );
        assert_eq!(
            verify(
                &Secret::new("another"),
                &asked(&headers, body, 1_800_000_000)
            ),
            Err(Unverified::Mismatch)
        );
        // Signed as jambonz's source signs it, and not by this module, and
        // one of several signatures fitting is enough.
        let key = hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes());
        let mut text = b"1800000000.".to_vec();
        text.extend_from_slice(body);
        let theirs = format!(
            "t=1800000000,v1=00ff,v1={}",
            hex(hmac::sign(&key, &text).as_ref())
        );
        let theirs = [("jambonz-signature", theirs.as_str())];
        assert_eq!(
            verify(&secret, &asked(&theirs, body, 1_800_000_000)),
            Ok(())
        );
        for (none, why) in [
            (&[][..], Unverified::Unsigned),
            (&[("jambonz-signature", "v1=00")][..], Unverified::Mismatch),
            (
                &[("jambonz-signature", "t=soon,v1=00")][..],
                Unverified::Mismatch,
            ),
            (
                &[("jambonz-signature", "t=1800000000,v1=zz")][..],
                Unverified::Mismatch,
            ),
        ] {
            assert_eq!(
                verify(&secret, &asked(none, body, 1_800_000_000)),
                Err(why),
                "{none:?}"
            );
        }
    }

    #[test]
    fn the_request_for_a_stream_comes_with_the_secret_it_was_given() {
        let secret = Secret::new("a-made-up-webhook-secret");
        let url = "wss://voice.example/v1/telephony/jambonz/stream";
        let asking = Asking {
            url,
            form: &[],
            body: &[],
            at: at(1_800_000_000),
            nonce: "",
        };
        let headers = signed(&secret, &asking);
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let asked = |headers| Asked {
            url,
            headers,
            form: &[],
            body: &[],
            at: at(1_800_000_000),
        };
        assert_eq!(verify(&secret, &asked(&headers)), Ok(()));
        assert_eq!(
            verify(&Secret::new("another"), &asked(&headers)),
            Err(Unverified::Mismatch)
        );
        assert_eq!(verify(&secret, &asked(&[])), Err(Unverified::Unsigned));
    }
}
