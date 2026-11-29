//! Calls placed through the carriers' APIs, as their references have
//! them.
//!
//! Read on 29 November 2026: Twilio's Calls resource; Telnyx's TeXML
//! "Initiate an outbound call"; Plivo's Call resource; Vonage's "Create
//! an outbound call" and how its API is authenticated; Exotel's "Connect
//! Voice AI"; and jambonz's "Create call". Nothing here was held against
//! a carrier yet.
//!
//! What is asked and what an answer says are functions of what they are
//! given ([`Carrier::placement`], [`Carrier::placed`]). Only
//! [`Carrier::place`] asks.
//!
//! Every carrier but Exotel asks the address it is given what to do with
//! the call once it is answered, as it asks for one that comes in: the
//! daemon's voice address answers both. Exotel connects a call it places
//! to the stream it is given straight away.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde_json::{Value, json};
use waveport_adapter_kit::http::{Auth, Body, HttpClient, HttpRequest};
use waveport_adapter_kit::secret::Secret;
use waveport_ports::error::PortError;

use crate::Carrier;

/// How long an answer to a call that was placed may be, read.
const ANSWER_AT_MOST: usize = 64 * 1024;

/// How long a token Vonage is asked with is good for: its library's 15
/// minutes.
const VONAGE_TOKEN_SECONDS: u64 = 15 * 60;

/// How a carrier's API is reached, and asked with.
#[derive(Clone, Debug)]
pub struct Api {
    /// Where the API is: `https://…`, with nothing after the name but a
    /// port. Its carrier's own ([`Carrier::api`]), or another, for a test.
    pub base: String,
    /// The account as the API names it in its addresses: Twilio's
    /// Account SID, Telnyx's account, Plivo's Auth ID, Exotel's SID,
    /// jambonz's account. Vonage names none.
    pub account: String,
    /// The name the API is asked with, for one that is asked with a name
    /// and a password: Twilio's Account SID or an API key's, Plivo's Auth
    /// ID, Exotel's API key.
    pub user: String,
    /// What it is asked with: Twilio's and Plivo's token, Telnyx's and
    /// jambonz's API key, Exotel's API token, and for Vonage the
    /// application's private key, as the PEM its dashboard gives.
    pub key: Secret,
    /// The application a call is of: Telnyx's TeXML application, Vonage's
    /// application, jambonz's application.
    pub application: String,
}

/// A call to place.
#[derive(Clone, Copy, Debug)]
pub struct Placing<'a> {
    /// The number that is called.
    pub to: &'a str,
    /// The number it is called from: one of the account's.
    pub from: &'a str,
    /// Where the carrier asks what to do with the call once it is
    /// answered: the voice address of the daemon.
    pub answer: &'a str,
    /// For Exotel, the stream the call is connected to, with what it is
    /// to say in its address.
    pub stream: Option<&'a str>,
    /// Now, for a carrier that is asked with a token that says when it
    /// was made.
    pub at: SystemTime,
}

/// What a carrier is asked to place a call with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Where it is asked, with a `POST`.
    pub url: String,
    /// How it is asked.
    pub with: AskedWith,
    /// What is posted.
    pub body: Posted,
}

/// How a carrier's API is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskedWith {
    /// A name and the key, as Basic authentication.
    Basic(String),
    /// The key, as a bearer token.
    Key,
    /// A token made of the key, as a bearer token: Vonage's.
    Token(String),
}

/// What is posted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Posted {
    /// A form.
    Form(Vec<(String, String)>),
    /// JSON.
    Json(String),
}

/// What a carrier said of a call it was asked to place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Its name for the call, where it says one: Twilio's, Vonage's,
    /// Exotel's and jambonz's do. Telnyx's and Plivo's say it only when
    /// they ask what to do with the call.
    pub call: Option<String>,
    /// Its name for the request, where it has one: Plivo's.
    pub request: Option<String>,
}

/// Why a call cannot be placed through a carrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unplaceable {
    /// Exotel places a call only with the stream it is connected to.
    NoStream,
    /// The key is not one the carrier's API is asked with: for Vonage, no
    /// private key of RSA in PEM.
    Key,
    /// Something to be said is empty: a number, the account, or the
    /// application.
    Empty,
}

impl core::fmt::Display for Unplaceable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::NoStream => "Exotel places a call with the stream it is connected to",
            Self::Key => {
                "the key is not one the carrier's API is asked with: Vonage's is an \
                 application's private key, in PEM"
            }
            Self::Empty => "a number, the account or the application is empty",
        })
    }
}

impl core::error::Error for Unplaceable {}

/// Seconds since 1970 at `at`.
fn seconds(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// A number as Vonage writes one: its digits, with no `+`.
fn digits(number: &str) -> &str {
    number.strip_prefix('+').unwrap_or(number)
}

/// The bytes of a PKCS#8 key in PEM: what is between its first line and
/// its last, in base64.
fn pem(text: &str) -> Option<Vec<u8>> {
    let inside: String = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(inside)
        .ok()
}

/// The token Vonage's API is asked with: a JWT signed with RS256 with the
/// application's private key, saying which application, when it was made,
/// when it goes, and a name used once.
fn vonage_token(api: &Api, at: SystemTime) -> Result<String, Unplaceable> {
    let der = pem(api.key.expose()).ok_or(Unplaceable::Key)?;
    let pair = RsaKeyPair::from_pkcs8(&der).map_err(|_| Unplaceable::Key)?;
    let random = SystemRandom::new();
    let mut once = [0_u8; 16];
    random.fill(&mut once).map_err(|_| Unplaceable::Key)?;
    let at = seconds(at);
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = json!({
        "application_id": api.application,
        "iat": at,
        "exp": at + VONAGE_TOKEN_SECONDS,
        "jti": URL_SAFE_NO_PAD.encode(once),
    });
    let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
    let signed = format!("{header}.{claims}");
    let mut signature = vec![0; pair.public().modulus_len()];
    pair.sign(
        &RSA_PKCS1_SHA256,
        &random,
        signed.as_bytes(),
        &mut signature,
    )
    .map_err(|_| Unplaceable::Key)?;
    Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

fn form(fields: &[(&str, &str)]) -> Posted {
    Posted::Form(
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
    )
}

impl Carrier {
    /// Where the carrier's API is.
    #[must_use]
    pub const fn api(self) -> &'static str {
        match self {
            Self::Twilio => "https://api.twilio.com",
            Self::Telnyx => "https://api.telnyx.com",
            Self::Plivo => "https://api.plivo.com",
            Self::Vonage => "https://api.nexmo.com",
            // Its documentation's other is `https://api.in.exotel.com`, for
            // an account in Mumbai.
            Self::Exotel => "https://api.exotel.com",
            Self::Jambonz => "https://api.jambonz.cloud",
        }
    }

    /// What the carrier is asked to place `placing` with, through `api`.
    ///
    /// # Errors
    ///
    /// It cannot be asked so: Exotel's call has no stream, Vonage's key
    /// is no private key, or something to be said is empty.
    pub fn placement(self, api: &Api, placing: &Placing<'_>) -> Result<Placement, Unplaceable> {
        if placing.to.is_empty() || placing.from.is_empty() {
            return Err(Unplaceable::Empty);
        }
        let needs_account = !matches!(self, Self::Vonage);
        let needs_application = matches!(self, Self::Telnyx | Self::Vonage | Self::Jambonz);
        if (needs_account && api.account.is_empty())
            || (needs_application && api.application.is_empty())
        {
            return Err(Unplaceable::Empty);
        }
        let base = api.base.trim_end_matches('/');
        let account = &api.account;
        let user = || {
            if api.user.is_empty() {
                account.clone()
            } else {
                api.user.clone()
            }
        };
        Ok(match self {
            Self::Twilio => Placement {
                url: format!("{base}/2010-04-01/Accounts/{account}/Calls.json"),
                with: AskedWith::Basic(user()),
                body: form(&[
                    ("To", placing.to),
                    ("From", placing.from),
                    ("Url", placing.answer),
                    ("Method", "POST"),
                ]),
            },
            Self::Telnyx => Placement {
                url: format!("{base}/v2/texml/Accounts/{account}/Calls"),
                with: AskedWith::Key,
                body: Posted::Json(
                    json!({
                        "To": placing.to,
                        "From": placing.from,
                        "ApplicationSid": api.application,
                        "Url": placing.answer,
                        "UrlMethod": "POST",
                    })
                    .to_string(),
                ),
            },
            Self::Plivo => Placement {
                url: format!("{base}/v1/Account/{account}/Call/"),
                with: AskedWith::Basic(user()),
                body: Posted::Json(
                    json!({
                        "from": placing.from,
                        "to": placing.to,
                        "answer_url": placing.answer,
                        "answer_method": "POST",
                    })
                    .to_string(),
                ),
            },
            Self::Vonage => Placement {
                url: format!("{base}/v1/calls"),
                with: AskedWith::Token(vonage_token(api, placing.at)?),
                body: Posted::Json(
                    json!({
                        "to": [{"type": "phone", "number": digits(placing.to)}],
                        "from": {"type": "phone", "number": digits(placing.from)},
                        "answer_url": [placing.answer],
                        "answer_method": "GET",
                    })
                    .to_string(),
                ),
            },
            Self::Exotel => {
                let stream = placing.stream.ok_or(Unplaceable::NoStream)?;
                Placement {
                    url: format!("{base}/v1/Accounts/{account}/Calls/connect"),
                    with: AskedWith::Basic(user()),
                    // `From` is the number that is called, and `CallerId`
                    // the account's that calls it.
                    body: form(&[
                        ("From", placing.to),
                        ("CallerId", placing.from),
                        ("StreamUrl", stream),
                        ("StreamType", "bidirectional"),
                    ]),
                }
            }
            Self::Jambonz => Placement {
                url: format!("{base}/v1/Accounts/{account}/Calls"),
                with: AskedWith::Key,
                body: Posted::Json(
                    json!({
                        "from": placing.from,
                        "to": {"type": "phone", "number": placing.to},
                        "application_sid": api.application,
                    })
                    .to_string(),
                ),
            },
        })
    }

    /// What the carrier's answer to a placed call says of it, if it is
    /// JSON.
    #[must_use]
    pub fn placed(self, body: &[u8]) -> Option<Placed> {
        let said: Value = serde_json::from_slice(body).ok()?;
        let text = |pointer: &str| {
            said.pointer(pointer)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        Some(match self {
            Self::Twilio | Self::Jambonz => Placed {
                call: text("/sid"),
                request: None,
            },
            Self::Telnyx => Placed {
                call: None,
                request: None,
            },
            Self::Plivo => Placed {
                call: None,
                request: text("/request_uuid"),
            },
            Self::Vonage => Placed {
                call: text("/uuid"),
                request: None,
            },
            Self::Exotel => Placed {
                call: text("/Call/Sid"),
                request: None,
            },
        })
    }

    /// Places a call through `api` with `http`.
    ///
    /// # Errors
    ///
    /// It cannot be asked ([`placement`](Self::placement)), the carrier
    /// refused it, with what it said and nothing of the key, or what it
    /// answered is no answer of its.
    pub async fn place(
        self,
        http: &HttpClient,
        api: &Api,
        placing: &Placing<'_>,
    ) -> Result<Placed, PortError> {
        let placement = self
            .placement(api, placing)
            .map_err(|why| PortError::permanent(why.to_string()))?;
        let token;
        let auth = match &placement.with {
            AskedWith::Basic(user) => Auth::Basic {
                user,
                key: &api.key,
            },
            AskedWith::Key => Auth::Bearer(&api.key),
            AskedWith::Token(made) => {
                token = Secret::new(made.as_str());
                Auth::Bearer(&token)
            }
        };
        let fields: Vec<(&str, &str)>;
        let body = match &placement.body {
            Posted::Form(posted) => {
                fields = posted
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect();
                Body::Form(&fields)
            }
            Posted::Json(json) => Body::Json(json.as_bytes()),
        };
        let request = HttpRequest {
            url: &placement.url,
            headers: &[],
            auth,
            body,
        };
        let answer = http.post(request).await?;
        let read = answer.body(ANSWER_AT_MOST).await?;
        self.placed(&read).ok_or_else(|| {
            PortError::permanent("the carrier's answer to a call it was asked to place is no JSON")
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use ring::signature::{
        KeyPair as _, RSA_PKCS1_2048_8192_SHA256, RsaKeyPair, UnparsedPublicKey,
    };
    use waveport_adapter_kit::secret::Secret;

    use super::{Api, AskedWith, Placed, Placement, Placing, Posted, Unplaceable};
    use crate::Carrier;

    const MADE_UP_KEY: &str = include_str!("../tests/fixtures/vonage/made_up_key.pkcs8.hex");

    fn key_bytes() -> Vec<u8> {
        let hex: String = MADE_UP_KEY.split_whitespace().collect();
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    /// The made-up key, as the PEM a dashboard gives.
    fn key_pem() -> String {
        let body = STANDARD.encode(key_bytes());
        let lines: Vec<&str> = body
            .as_bytes()
            .chunks(64)
            .map(|line| core::str::from_utf8(line).unwrap())
            .collect();
        format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            lines.join("\n")
        )
    }

    fn api(carrier: Carrier) -> Api {
        Api {
            base: carrier.api().to_owned(),
            account: "ACmadeup".to_owned(),
            user: String::new(),
            key: if carrier == Carrier::Vonage {
                Secret::new(key_pem())
            } else {
                Secret::new("a-made-up-token")
            },
            application: "made-up-application".to_owned(),
        }
    }

    const PLACING: Placing<'static> = Placing {
        to: "+15550101",
        from: "+15550100",
        answer: "https://voice.example/v1/telephony/twilio/voice",
        stream: Some(
            "wss://u:p@voice.example/v1/telephony/exotel/stream?sample-rate=16000&ticket=t",
        ),
        at: UNIX_EPOCH,
    };

    fn json(posted: &Posted) -> serde_json::Value {
        let Posted::Json(json) = posted else {
            panic!("JSON is posted: {posted:?}");
        };
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_call_is_placed_as_each_carrier_s_reference_shows() {
        let owned = |fields: &[(&str, &str)]| -> Posted {
            Posted::Form(
                fields
                    .iter()
                    .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                    .collect(),
            )
        };
        let twilio = Carrier::Twilio
            .placement(&api(Carrier::Twilio), &PLACING)
            .unwrap();
        assert_eq!(
            twilio,
            Placement {
                url: "https://api.twilio.com/2010-04-01/Accounts/ACmadeup/Calls.json".to_owned(),
                with: AskedWith::Basic("ACmadeup".to_owned()),
                body: owned(&[
                    ("To", "+15550101"),
                    ("From", "+15550100"),
                    ("Url", PLACING.answer),
                    ("Method", "POST"),
                ]),
            }
        );
        let telnyx = Carrier::Telnyx
            .placement(&api(Carrier::Telnyx), &PLACING)
            .unwrap();
        assert_eq!(
            telnyx.url,
            "https://api.telnyx.com/v2/texml/Accounts/ACmadeup/Calls"
        );
        assert_eq!(telnyx.with, AskedWith::Key);
        assert_eq!(
            json(&telnyx.body),
            serde_json::json!({
                "To": "+15550101",
                "From": "+15550100",
                "ApplicationSid": "made-up-application",
                "Url": PLACING.answer,
                "UrlMethod": "POST",
            })
        );
        let plivo = Carrier::Plivo
            .placement(&api(Carrier::Plivo), &PLACING)
            .unwrap();
        assert_eq!(plivo.url, "https://api.plivo.com/v1/Account/ACmadeup/Call/");
        assert_eq!(plivo.with, AskedWith::Basic("ACmadeup".to_owned()));
        assert_eq!(
            json(&plivo.body),
            serde_json::json!({"from": "+15550100", "to": "+15550101", "answer_url": PLACING.answer, "answer_method": "POST"})
        );
        let vonage = Carrier::Vonage
            .placement(&api(Carrier::Vonage), &PLACING)
            .unwrap();
        assert_eq!(vonage.url, "https://api.nexmo.com/v1/calls");
        assert!(matches!(vonage.with, AskedWith::Token(_)));
        assert_eq!(
            json(&vonage.body),
            serde_json::json!({
                "to": [{"type": "phone", "number": "15550101"}],
                "from": {"type": "phone", "number": "15550100"},
                "answer_url": [PLACING.answer],
                "answer_method": "GET",
            })
        );
        let exotel = Carrier::Exotel
            .placement(&api(Carrier::Exotel), &PLACING)
            .unwrap();
        assert_eq!(
            exotel.url,
            "https://api.exotel.com/v1/Accounts/ACmadeup/Calls/connect"
        );
        assert_eq!(
            exotel.body,
            owned(&[
                ("From", "+15550101"),
                ("CallerId", "+15550100"),
                ("StreamUrl", PLACING.stream.unwrap()),
                ("StreamType", "bidirectional"),
            ])
        );
        let jambonz = Carrier::Jambonz
            .placement(&api(Carrier::Jambonz), &PLACING)
            .unwrap();
        assert_eq!(
            jambonz.url,
            "https://api.jambonz.cloud/v1/Accounts/ACmadeup/Calls"
        );
        assert_eq!(jambonz.with, AskedWith::Key);
        assert_eq!(
            json(&jambonz.body),
            serde_json::json!({
                "from": "+15550100",
                "to": {"type": "phone", "number": "+15550101"},
                "application_sid": "made-up-application",
            })
        );
    }

    #[test]
    fn an_api_key_s_name_is_asked_with_where_one_is_given_and_another_address_is_used() {
        let mut twilio = api(Carrier::Twilio);
        twilio.user = "SKmadeup".to_owned();
        twilio.base = "http://127.0.0.1:9/".to_owned();
        let placement = Carrier::Twilio.placement(&twilio, &PLACING).unwrap();
        assert_eq!(placement.with, AskedWith::Basic("SKmadeup".to_owned()));
        assert_eq!(
            placement.url,
            "http://127.0.0.1:9/2010-04-01/Accounts/ACmadeup/Calls.json"
        );
    }

    #[test]
    fn what_cannot_be_asked_is_not() {
        let no_stream = Placing {
            stream: None,
            ..PLACING
        };
        assert_eq!(
            Carrier::Exotel.placement(&api(Carrier::Exotel), &no_stream),
            Err(Unplaceable::NoStream)
        );
        let mut vonage = api(Carrier::Vonage);
        vonage.key = Secret::new("not a key");
        assert_eq!(
            Carrier::Vonage.placement(&vonage, &PLACING),
            Err(Unplaceable::Key)
        );
        for carrier in Carrier::ALL {
            let nobody = Placing { to: "", ..PLACING };
            assert_eq!(
                carrier.placement(&api(carrier), &nobody),
                Err(Unplaceable::Empty),
                "{carrier}"
            );
            let mut accountless = api(carrier);
            accountless.account.clear();
            let placed = carrier.placement(&accountless, &PLACING);
            // Vonage names no account in its address.
            assert_eq!(placed.is_ok(), carrier == Carrier::Vonage, "{carrier}");
            let mut bare = api(carrier);
            bare.application.clear();
            let placed = carrier.placement(&bare, &PLACING);
            let needs = matches!(
                carrier,
                Carrier::Telnyx | Carrier::Vonage | Carrier::Jambonz
            );
            assert_eq!(placed.is_err(), needs, "{carrier}");
        }
    }

    /// `seconds` after 1970.
    fn after(seconds: u64) -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn vonage_is_asked_with_a_token_its_application_s_key_signed() {
        let at = after(1_800_000_000);
        let placing = Placing { at, ..PLACING };
        let Ok(Placement {
            with: AskedWith::Token(token),
            ..
        }) = Carrier::Vonage.placement(&api(Carrier::Vonage), &placing)
        else {
            panic!("Vonage is asked with a token");
        };
        let parts: Vec<&str> = token.split('.').collect();
        let [header, claims, signature] = parts[..] else {
            panic!("{token}");
        };
        let read = |part: &str| -> serde_json::Value {
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
        };
        assert_eq!(read(header)["alg"], "RS256");
        let claims = read(claims);
        assert_eq!(claims["application_id"], "made-up-application");
        assert_eq!(claims["iat"], 1_800_000_000);
        assert_eq!(claims["exp"], 1_800_000_900);
        assert!(claims["jti"].as_str().is_some_and(|once| !once.is_empty()));
        // Signed with the key, as RS256 is, which its public half shows.
        let pair = RsaKeyPair::from_pkcs8(&key_bytes()).unwrap();
        let public =
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref());
        let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
        assert!(
            public
                .verify(format!("{header}.{}", parts[1]).as_bytes(), &signature)
                .is_ok()
        );
        // A name used once is used once.
        let Ok(Placement {
            with: AskedWith::Token(again),
            ..
        }) = Carrier::Vonage.placement(&api(Carrier::Vonage), &placing)
        else {
            panic!("Vonage is asked with a token");
        };
        assert_ne!(read(again.split('.').nth(1).unwrap())["jti"], claims["jti"]);
    }

    #[test]
    fn what_each_carrier_answers_says_of_the_call() {
        for (carrier, answered, placed) in [
            (
                Carrier::Twilio,
                r#"{"sid":"CAmadeup","status":"queued"}"#,
                (Some("CAmadeup"), None),
            ),
            (
                Carrier::Telnyx,
                r#"{"from":"+15550100","to":"+15550101","status":"queued"}"#,
                (None, None),
            ),
            (
                Carrier::Plivo,
                r#"{"message":"call fired","request_uuid":"9834029e","api_id":"97ceeb52"}"#,
                (None, Some("9834029e")),
            ),
            (
                Carrier::Vonage,
                r#"{"uuid":"63f61863","status":"started","direction":"outbound"}"#,
                (Some("63f61863"), None),
            ),
            (
                Carrier::Exotel,
                r#"{"Call":{"Sid":"a1b2c3","Status":"in-progress"}}"#,
                (Some("a1b2c3"), None),
            ),
            (
                Carrier::Jambonz,
                r#"{"sid":"2531329f"}"#,
                (Some("2531329f"), None),
            ),
        ] {
            let expected = Placed {
                call: placed.0.map(str::to_owned),
                request: placed.1.map(str::to_owned),
            };
            assert_eq!(
                carrier.placed(answered.as_bytes()),
                Some(expected),
                "{carrier}"
            );
            assert_eq!(carrier.placed(b"<Response/>"), None, "{carrier}");
        }
    }
}
