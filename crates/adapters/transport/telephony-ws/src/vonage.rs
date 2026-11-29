//! Vonage's Voice API with a WebSocket, as its documentation has it.
//!
//! Read on 29 November 2026: the page on the WebSocket in the concepts of the Voice
//! API, the reference of the NCCO action `connect`, the webhook
//! reference, and "Decoding signed webhooks"; where those do not say,
//! the JWT check of Vonage's Python library. Nothing here was held
//! against a call yet.
//!
//! Everything in this module is a function of what it is given: what a
//! message says, what is written, what an answer holds, and whether a
//! request was signed with the account's signature secret.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::{digest, hmac};
use serde_json::{Value, json};
use waveport_adapter_kit::secret::Secret;
use waveport_ports::audio::{Codec, Rate};

use crate::{
    Asked, AskedAbout, Asking, Heard, Malformed, Started, Unanswerable, Unverified, key_of,
};

/// The header a request of Vonage's is signed in, as a bearer token.
const AUTHORIZATION: &str = "authorization";

/// How far from when it arrives a request may say it was signed.
const WITHIN_SECONDS: u64 = 5 * 60;

/// How the audio is written, both ways.
const CONTENT: &str = "audio/l16;rate=16000";

/// The header that gives the stream the name of the call it was asked
/// about, which the stream does not say otherwise.
pub(crate) const CALL: &str = "waveport_call";

/// How long what the stream is given to say may be: 2000 bytes,
/// "counting 2 bytes per character".
const HEADERS_AT_MOST: usize = 2_000;

/// The names the first message of a stream has of its own.
const ITS_OWN: [&str; 3] = ["event", "content-type", "reconnect_attempt"];

/// What Vonage says in one message of text. Its audio comes in messages
/// of bytes.
pub(crate) fn read(text: &str) -> Result<Heard, Malformed> {
    let said: Value = serde_json::from_str(text).map_err(|_| Malformed::Message)?;
    let event = said
        .get("event")
        .and_then(Value::as_str)
        .ok_or(Malformed::Message)?;
    Ok(match event {
        "websocket:connected" => {
            // What the answer asked for, or the session's audio would be
            // played as noise.
            if said.get("content-type").and_then(Value::as_str) != Some(CONTENT) {
                return Err(Malformed::Format);
            }
            // What the answer gave the stream to say, as Vonage puts it
            // beside its own.
            let mut parameters: BTreeMap<String, String> = said
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(name, _)| !ITS_OWN.contains(&name.as_str()))
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect();
            // A stream of another answer's names no call, and is let in
            // by none.
            let call = parameters.remove(CALL).unwrap_or_default();
            Heard::Start(Started {
                stream: call.clone(),
                call,
                account: None,
                parameters,
                heard: Codec::Pcm(Rate::Hz16000),
            })
        }
        "websocket:dtmf" => said
            .get("digit")
            .and_then(Value::as_str)
            .and_then(key_of)
            .map_or(Heard::Other, Heard::Key),
        "websocket:notify" => said
            .pointer("/payload/name")
            .and_then(Value::as_str)
            .map_or(Heard::Other, |name| Heard::Mark(name.to_owned())),
        // `websocket:cleared` among them.
        _ => Heard::Other,
    })
}

/// A place in the audio that was sent, which Vonage says back when the
/// caller has been played everything before it.
pub(crate) fn notify(name: &str) -> String {
    json!({"action": "notify", "payload": {"name": name}}).to_string()
}

/// What Vonage holds and has not played is to be discarded.
pub(crate) fn clear() -> String {
    json!({"action": "clear"}).to_string()
}

/// The NCCO a call is answered with: connect the call `about` to a
/// WebSocket at `stream` that carries 16-bit samples at 16 kHz, whose
/// request is signed as Vonage signs a webhook, and give the stream
/// `parameters` to say as it begins, with the call it is of.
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
    let mut headers = serde_json::Map::new();
    for (name, value) in parameters {
        // The names the stream says its own things and its call by.
        if name.is_empty() || ITS_OWN.contains(name) || *name == CALL {
            return Err(Unanswerable::Parameter);
        }
        headers.insert((*name).to_owned(), json!(value));
    }
    headers.insert(CALL.to_owned(), json!(about.call));
    let written = Value::Object(headers.clone()).to_string();
    if written.chars().count() * 2 > HEADERS_AT_MOST {
        return Err(Unanswerable::Parameter);
    }
    let ncco = json!([{
        "action": "connect",
        "endpoint": [{
            "type": "websocket",
            "uri": stream,
            "content-type": CONTENT,
            "headers": headers,
            "authorization": {"type": "vonage"},
        }],
    }]);
    Ok(ncco.to_string())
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

fn key_of_secret(secret: &Secret) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes())
}

/// Whether a request was signed with the signature secret `secret`: a
/// JWT signed with HS256, made in the last five minutes, whose hash of
/// the payload is that of the body it came with, if it has one.
pub(crate) fn verify(secret: &Secret, asked: &Asked<'_>) -> Result<(), Unverified> {
    let said = asked.header(AUTHORIZATION).ok_or(Unverified::Unsigned)?;
    let token = said
        .trim()
        .strip_prefix("Bearer ")
        .ok_or(Unverified::Unsigned)?
        .trim();
    let mut parts = token.split('.');
    let (Some(header), Some(claims), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Unverified::Mismatch);
    };
    let read = |part: &str| -> Result<Value, Unverified> {
        let bytes = URL_SAFE_NO_PAD
            .decode(part)
            .map_err(|_| Unverified::Mismatch)?;
        serde_json::from_slice(&bytes).map_err(|_| Unverified::Mismatch)
    };
    // Signed with the secret, and in no other way: a token that says
    // another algorithm is not taken for one.
    if read(header)?.get("alg").and_then(Value::as_str) != Some("HS256") {
        return Err(Unverified::SignedOtherwise);
    }
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| Unverified::Mismatch)?;
    let signed = format!("{header}.{claims}");
    hmac::verify(&key_of_secret(secret), signed.as_bytes(), &signature)
        .map_err(|_| Unverified::Mismatch)?;
    let claims = read(claims)?;
    let when = claims
        .get("iat")
        .and_then(Value::as_u64)
        .ok_or(Unverified::Mismatch)?;
    if seconds(asked.at).abs_diff(when) > WITHIN_SECONDS {
        return Err(Unverified::Stale);
    }
    // A body is the one that was signed: its hash is in the token. The
    // request for a stream has none.
    if !asked.body.is_empty() {
        let hash = hex(digest::digest(&digest::SHA256, asked.body).as_ref());
        let said = claims.get("payload_hash").and_then(Value::as_str);
        if !said.is_some_and(|said| said.eq_ignore_ascii_case(&hash)) {
            return Err(Unverified::Body);
        }
    }
    Ok(())
}

/// The header Vonage signs `asking` with, for the account whose
/// signature secret is `secret`.
pub(crate) fn signed(secret: &Secret, asking: &Asking<'_>) -> Vec<(&'static str, String)> {
    let at = seconds(asking.at);
    let mut claims = json!({
        "iat": at,
        "jti": format!("made-up-{at}-{}", asking.nonce),
        "iss": "Vonage",
        "api_key": "made-up-key",
        "application_id": "made-up-application",
    });
    if !asking.body.is_empty()
        && let Some(claims) = claims.as_object_mut()
    {
        let hash = hex(digest::digest(&digest::SHA256, asking.body).as_ref());
        claims.insert("payload_hash".to_owned(), json!(hash));
    }
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
    let signed = format!("{header}.{claims}");
    let tag = hmac::sign(&key_of_secret(secret), signed.as_bytes());
    let token = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(tag.as_ref()));
    vec![(AUTHORIZATION, format!("Bearer {token}"))]
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::UNIX_EPOCH;

    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use ring::hmac;
    use waveport_adapter_kit::secret::Secret;
    use waveport_domain::event::Key;
    use waveport_ports::audio::{Codec, Rate};

    use super::{CALL, answer, clear, notify, read, signed, verify};
    use crate::{Asked, AskedAbout, Asking, Heard, Malformed, Unanswerable, Unverified};

    const FROM_CARRIER: &str = include_str!("../tests/fixtures/vonage/from_carrier.jsonl");
    const TO_CARRIER: &str = include_str!("../tests/fixtures/vonage/to_carrier.jsonl");

    const ABOUT: AskedAbout<'static> = AskedAbout {
        call: "63f61863-4a51-4f6b-86e1-46edebcf9356",
        account: None,
    };

    #[test]
    fn what_the_documentation_shows_vonage_saying_is_read() {
        let heard: Vec<Heard> = FROM_CARRIER
            .lines()
            .map(|line| read(line).unwrap())
            .collect();
        let [start, key, marked, cleared] = heard.as_slice() else {
            panic!("four messages are shown: {heard:?}");
        };
        let Heard::Start(started) = start else {
            panic!("the first begins the call: {start:?}");
        };
        assert_eq!(started.call, ABOUT.call);
        assert_eq!(started.account, None);
        let parameters: Vec<(&str, &str)> = started
            .parameters
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(parameters, [("ticket", "wpc1_madeup")]);
        assert_eq!(started.heard, Codec::Pcm(Rate::Hz16000));
        assert_eq!(*key, Heard::Key(Key::Five));
        assert_eq!(*marked, Heard::Mark("r0.320".to_owned()));
        assert_eq!(*cleared, Heard::Other);
    }

    #[test]
    fn a_stream_of_other_audio_or_of_no_answer_of_ours_is_not_taken_as_one() {
        for (other, why) in [
            (
                r#"{"event":"websocket:connected","content-type":"audio/l16;rate=8000"}"#,
                Malformed::Format,
            ),
            (r#"{"event":"websocket:connected"}"#, Malformed::Format),
            ("", Malformed::Message),
            ("{}", Malformed::Message),
            (r#"{"event":5}"#, Malformed::Message),
        ] {
            assert_eq!(read(other), Err(why), "{other}");
        }
        // One of another answer's names no call.
        let bare =
            r#"{"event":"websocket:connected","content-type":"audio/l16;rate=16000","note":1}"#;
        let Ok(Heard::Start(started)) = read(bare) else {
            panic!("{bare}");
        };
        assert_eq!(started.call, "");
        assert!(started.parameters.is_empty());
        for passed in [
            r#"{"event":"websocket:dtmf","digit":"55"}"#,
            r#"{"event":"websocket:dtmf"}"#,
            r#"{"event":"websocket:notify","payload":{}}"#,
            r#"{"event":"websocket:what_comes_next"}"#,
        ] {
            assert_eq!(read(passed), Ok(Heard::Other), "{passed}");
        }
    }

    #[test]
    fn what_is_sent_is_what_the_documentation_shows() {
        let shown: Vec<&str> = TO_CARRIER.lines().collect();
        assert_eq!([notify("r0.320"), clear()], shown[..]);
    }

    #[test]
    fn a_call_is_connected_to_a_websocket_of_sixteen_kilohertz_that_says_its_call() {
        let ncco = answer("wss://voice.example/stream", ABOUT, &[("ticket", "wpc1_a")]).unwrap();
        let ncco: serde_json::Value = serde_json::from_str(&ncco).unwrap();
        assert_eq!(
            ncco,
            serde_json::json!([{
                "action": "connect",
                "endpoint": [{
                    "type": "websocket",
                    "uri": "wss://voice.example/stream",
                    "content-type": "audio/l16;rate=16000",
                    "headers": {"ticket": "wpc1_a", "waveport_call": ABOUT.call},
                    "authorization": {"type": "vonage"},
                }],
            }])
        );
        let long = "x".repeat(990);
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
                &[("event", "x")],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[("content-type", "x")],
                Unanswerable::Parameter,
            ),
            (
                "wss://voice.example/stream",
                &[(CALL, "x")],
                Unanswerable::Parameter,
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

    fn at(seconds: u64) -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn a_request_is_the_carrier_s_when_its_token_was_signed_with_the_secret_for_its_body() {
        let secret = Secret::new("a-made-up-signature-secret");
        let body = br#"{"uuid":"u1","from":"+15550100"}"#;
        let url = "https://voice.example/v1/telephony/vonage/voice";
        let asking = Asking {
            url,
            form: &[],
            body,
            at: at(1_800_000_000),
            nonce: "1",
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
        // Another body, another secret.
        assert_eq!(
            verify(
                &secret,
                &asked(&headers, br#"{"uuid":"u2"}"#, 1_800_000_000)
            ),
            Err(Unverified::Body)
        );
        assert_eq!(
            verify(
                &Secret::new("another"),
                &asked(&headers, body, 1_800_000_000)
            ),
            Err(Unverified::Mismatch)
        );
        // A request without a body, as a GET or the request for a
        // stream, is held to its token alone.
        let bare = Asking {
            body: &[],
            ..asking
        };
        let headers = signed(&secret, &bare);
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        assert_eq!(
            verify(&secret, &asked(&headers, b"", 1_800_000_000)),
            Ok(())
        );
        // And one with a body whose token says no hash of it is not
        // taken.
        assert_eq!(
            verify(&secret, &asked(&headers, body, 1_800_000_000)),
            Err(Unverified::Body)
        );
        for (none, why) in [
            (&[][..], Unverified::Unsigned),
            (&[("authorization", "Basic AAAA")][..], Unverified::Unsigned),
            (&[("authorization", "Bearer a.b")][..], Unverified::Mismatch),
            (
                &[("authorization", "Bearer a.b.c.d")][..],
                Unverified::Mismatch,
            ),
            (
                &[("authorization", "Bearer !.!.!")][..],
                Unverified::Mismatch,
            ),
        ] {
            assert_eq!(
                verify(&secret, &asked(none, b"", 1_800_000_000)),
                Err(why),
                "{none:?}"
            );
        }
    }

    #[test]
    fn a_token_is_one_of_hs256_made_as_its_standard_says() {
        // Made here as RFC 7519 makes one, and not by this module.
        let secret = Secret::new("a-made-up-signature-secret");
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"HS256"}"#);
        let claims = URL_SAFE_NO_PAD.encode(br#"{"iat":1800000000,"jti":"j"}"#);
        let key = hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes());
        let tag = hmac::sign(&key, format!("{header}.{claims}").as_bytes());
        let token = format!(
            "Bearer {header}.{claims}.{}",
            URL_SAFE_NO_PAD.encode(tag.as_ref())
        );
        let headers = [("authorization", token.as_str())];
        let asked = Asked {
            url: "wss://voice.example/v1/telephony/vonage/stream",
            headers: &headers,
            form: &[],
            body: &[],
            at: at(1_800_000_010),
        };
        assert_eq!(verify(&secret, &asked), Ok(()));
        // A token that says another algorithm is not taken, whatever it
        // is signed with.
        let other = URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#);
        let tag = hmac::sign(&key, format!("{other}.{claims}").as_bytes());
        let token = format!(
            "Bearer {other}.{claims}.{}",
            URL_SAFE_NO_PAD.encode(tag.as_ref())
        );
        let headers = [("authorization", token.as_str())];
        let asked = Asked {
            headers: &headers,
            ..asked
        };
        assert_eq!(verify(&secret, &asked), Err(Unverified::SignedOtherwise));
        // One without a time it was made fits nothing.
        let claims = URL_SAFE_NO_PAD.encode(br#"{"jti":"j"}"#);
        let tag = hmac::sign(&key, format!("{header}.{claims}").as_bytes());
        let token = format!(
            "Bearer {header}.{claims}.{}",
            URL_SAFE_NO_PAD.encode(tag.as_ref())
        );
        let headers = [("authorization", token.as_str())];
        let asked = Asked {
            headers: &headers,
            ..asked
        };
        assert_eq!(verify(&secret, &asked), Err(Unverified::Mismatch));
    }
}
