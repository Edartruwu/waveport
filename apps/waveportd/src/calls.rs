//! The calls a carrier brings.
//!
//! A carrier that takes a call asks `POST /v1/telephony/{carrier}/voice`
//! what to do with it, in a form it signs. A request that is the
//! carrier's makes a session of the agent that answers calls, and is
//! answered with the document that connects the call to a stream at
//! `GET /v1/telephony/{carrier}/stream`, and with a ticket for the
//! stream to say as it begins: the client token of the session, which is
//! good once and for a while.
//!
//! The carrier then asks for the stream, which becomes a WebSocket. The
//! address of a stream says nothing, so which call it is of is what it
//! says first: the ticket, and the carrier's name for the call, which
//! has to be the call the ticket was made for. The session is started
//! on that stream, and hears and speaks over the telephone.
//!
//! Nothing in a carrier's signature says when it was made, so a request
//! that was signed once is good again for whoever has seen it. A call
//! is therefore answered once: its name is remembered, and whoever asks
//! about it again while nothing has come with its ticket is given the
//! same answer, as a carrier that asks twice is, and after that is
//! refused. A daemon remembers the last [`REMEMBERED`] calls it
//! answered, and has forgotten them when it is started again.
//!
//! The session that is made for a call waits for the call: until its
//! stream has come, nobody starts it, whoever follows it or writes to
//! it. Once it runs it is a session like any other, which whoever holds
//! a control key may follow and write to.
//!
//! Nobody comes back to a telephone call. A caller who hangs up ends
//! the session, and nothing is kept of it. A call whose daemon stops or
//! dies is over for its caller too: what it had come to is kept, as it
//! is of any session, and is listed as one that broke off until whoever
//! holds a control key lets go of it.

use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use axum::body::to_bytes;
use axum::extract::{Path, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, SEC_WEBSOCKET_PROTOCOL};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use waveport_adapter_kit::http::{HttpClient, HttpSettings};
use waveport_adapter_kit::secret::Secret;
use waveport_adapter_kit::ws::{self, WsConn};
use waveport_assembly::Failure;
use waveport_ports::journal::SessionId;
use waveport_protocol::client::v1::ErrorCode;
use waveport_protocol::control::v1::Problem;
use waveport_transport_telephony_ws::{
    Answer, Api, Asked, AskedAbout, Call, Carrier, Placing, Posts, STARTS_WITHIN, Started,
};

use crate::config;
use crate::daemon::{Shared, raised};
use crate::http::{self, Refused, problem, said};
use crate::line;

/// What the answer to a call gives its stream to say, by name: the
/// client token of the session that was made for the call.
const TICKET: &str = "ticket";

/// How many calls are remembered as answered, at most. The oldest is
/// forgotten for the next.
pub(crate) const REMEMBERED: usize = 16_384;

/// What answers the calls of one carrier.
#[derive(Clone)]
pub(crate) struct Answering {
    /// The agent that answers, by its name.
    agent: String,
    /// What the carrier signs with.
    secret: Secret,
    /// The account whose calls are answered, if only one's are.
    account: Option<String>,
    /// Whether a stream whose request is not signed is turned away.
    signed_streams: bool,
    /// How calls are placed through the carrier's API, if they are.
    places: Option<Api>,
}

/// A call that was answered.
struct Answered {
    session: SessionId,
    /// The answer, which is given again while the ticket in it is good
    /// and unused.
    answer: Answer,
}

/// The calls that were answered, by the carrier and its name for each.
#[derive(Default)]
struct Calls {
    known: HashMap<(Carrier, String), Answered>,
    /// The same calls, the oldest first.
    order: VecDeque<(Carrier, String)>,
}

impl Calls {
    /// Remembers a call, and forgets the oldest for it where there are
    /// as many as are remembered.
    fn remember(&mut self, call: (Carrier, String), answered: Answered) {
        while self.order.len() >= REMEMBERED {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.known.remove(&oldest);
        }
        self.order.push_back(call.clone());
        self.known.insert(call, answered);
    }
}

/// What a daemon that answers calls is told, and what it remembers of
/// them.
pub(crate) struct Telephony {
    /// What follows `https://` in the address carriers reach the daemon
    /// at.
    authority: String,
    /// What asks the carriers' APIs to place calls.
    http: HttpClient,
    twilio: Option<Answering>,
    telnyx: Option<Answering>,
    plivo: Option<Answering>,
    vonage: Option<Answering>,
    exotel: Option<Answering>,
    jambonz: Option<Answering>,
    calls: Mutex<Calls>,
    /// Whether it has been said that a stream of each carrier came
    /// unsigned, in the order of [`Carrier::ALL`].
    said_unsigned: [AtomicBool; Carrier::ALL.len()],
}

impl Telephony {
    /// What answers calls as `config` says, if anything does.
    ///
    /// # Errors
    ///
    /// A variable that is to hold what a carrier signs with holds
    /// nothing.
    pub(crate) fn of(config: &config::Telephony) -> Result<Option<Self>, Failure> {
        Self::held_by(config, |name| std::env::var(name).ok())
    }

    /// The same, with the variables as `read` reads them.
    fn held_by(
        config: &config::Telephony,
        read: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<Self>, Failure> {
        let (Some(authority), true) = (config.authority(), config.answers()) else {
            return Ok(None);
        };
        let [twilio, telnyx, plivo, vonage, exotel, jambonz] = answerings(config, &read)?;
        let twilio = placing(
            twilio,
            Carrier::Twilio,
            config.twilio.as_ref().and_then(|set| set.places.as_ref()),
            true,
            &read,
        )?;
        let plivo = placing(
            plivo,
            Carrier::Plivo,
            config.plivo.as_ref().and_then(|set| set.places.as_ref()),
            true,
            &read,
        )?;
        let telnyx = placing(
            telnyx,
            Carrier::Telnyx,
            config.telnyx.as_ref().and_then(|set| set.places.as_ref()),
            false,
            &read,
        )?;
        let vonage = placing(
            vonage,
            Carrier::Vonage,
            config.vonage.as_ref().and_then(|set| set.places.as_ref()),
            false,
            &read,
        )?;
        let exotel = placing(
            exotel,
            Carrier::Exotel,
            config.exotel.as_ref().and_then(|set| set.places.as_ref()),
            false,
            &read,
        )?;
        let jambonz = placing(
            jambonz,
            Carrier::Jambonz,
            config.jambonz.as_ref().and_then(|set| set.places.as_ref()),
            false,
            &read,
        )?;
        let http = HttpClient::new(HttpSettings::default())
            .map_err(|error| Failure(format!("no client for the carriers' APIs: {error}")))?;
        Ok(Some(Self {
            authority: authority.to_owned(),
            http,
            twilio,
            telnyx,
            plivo,
            vonage,
            exotel,
            jambonz,
            calls: Mutex::default(),
            said_unsigned: Default::default(),
        }))
    }

    /// The name carriers reach the daemon by, as a request says it in
    /// `Host`.
    pub(crate) fn host(&self) -> &str {
        &self.authority
    }

    /// What whoever starts the daemon is told of the calls it answers:
    /// where each carrier is told to ask.
    pub(crate) fn notes(&self) -> impl Iterator<Item = String> {
        self.carriers().map(|carrier| {
            format!(
                "calls of {carrier} are answered: it is told to ask \
                 https://{}/v1/telephony/{carrier}/voice",
                self.authority
            )
        })
    }

    /// The carriers whose calls are answered.
    fn carriers(&self) -> impl Iterator<Item = Carrier> {
        Carrier::ALL
            .into_iter()
            .filter(|carrier| self.answering(*carrier).is_some())
    }

    fn answering(&self, carrier: Carrier) -> Option<&Answering> {
        match carrier {
            Carrier::Twilio => self.twilio.as_ref(),
            Carrier::Telnyx => self.telnyx.as_ref(),
            Carrier::Plivo => self.plivo.as_ref(),
            Carrier::Vonage => self.vonage.as_ref(),
            Carrier::Exotel => self.exotel.as_ref(),
            Carrier::Jambonz => self.jambonz.as_ref(),
            // A carrier this daemon has not learnt to be told of.
            _ => None,
        }
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where a carrier asked that asked for `path` and what followed
    /// its `?`, as the carrier wrote the address. `scheme` is `https`
    /// for a request and `wss` for a stream.
    fn asked_at(&self, scheme: &str, path: &str, query: Option<&str>) -> String {
        let mut url = format!("{scheme}://{}{path}", self.authority);
        if let Some(query) = query {
            url.push('?');
            url.push_str(query);
        }
        url
    }

    /// The address of the stream a call of `carrier` is connected to.
    fn stream_of(&self, carrier: Carrier) -> String {
        let path = format!("/v1/telephony/{}/stream", carrier.name());
        self.asked_at("wss", &path, None)
    }

    /// Says once, where the daemon runs, that a stream came whose
    /// request was not signed as its carrier signs.
    fn say_unsigned(&self, carrier: Carrier, why: &str) {
        let at = Carrier::ALL.iter().position(|known| *known == carrier);
        let said = at.and_then(|at| self.said_unsigned.get(at));
        if said.is_some_and(|said| !said.swap(true, Ordering::Relaxed)) {
            eprintln!(
                "waveportd: a request for a stream of {carrier} was not signed as {carrier} \
                 signs: {why}. Such a stream is let in by its ticket alone, and \
                 `telephony.{carrier}.signed_streams` turns it away"
            );
        }
    }
}

/// What answers the calls of each carrier, as `config` says, with the
/// variables as `read` reads them.
fn answerings(
    config: &config::Telephony,
    read: &impl Fn(&str) -> Option<String>,
) -> Result<[Option<Answering>; 6], Failure> {
    let token = |carrier: &str, name: &str| token_in(read, carrier, name);
    let twilio = match &config.twilio {
        None => None,
        Some(twilio) => Some(Answering {
            agent: twilio.agent.clone(),
            secret: token("twilio", &twilio.token_env)?,
            account: twilio.account.clone(),
            signed_streams: twilio.signed_streams,
            places: None,
        }),
    };
    let telnyx = match &config.telnyx {
        None => None,
        Some(telnyx) => {
            // A public key, which is written in the settings as it is.
            let key = Secret::new(telnyx.public_key.trim());
            Carrier::Telnyx.takes(&key).map_err(|what| {
                Failure(format!("`telephony.telnyx.public_key` is not one: {what}"))
            })?;
            Some(Answering {
                agent: telnyx.agent.clone(),
                secret: key,
                account: telnyx.account.clone(),
                signed_streams: telnyx.signed_streams,
                places: None,
            })
        }
    };
    let vonage = match &config.vonage {
        None => None,
        Some(vonage) => Some(Answering {
            agent: vonage.agent.clone(),
            secret: token("vonage", &vonage.secret_env)?,
            // Vonage names no account where it asks: its signature
            // says whose a call is.
            account: None,
            signed_streams: vonage.signed_streams,
            places: None,
        }),
    };
    let exotel = match &config.exotel {
        None => None,
        Some(exotel) => {
            let password = token("exotel", &exotel.password_env)?;
            let key = Secret::new(format!("{}:{}", exotel.username, password.expose()));
            Carrier::Exotel.takes(&key).map_err(|what| {
                Failure(format!("`telephony.exotel` is not asked for so: {what}"))
            })?;
            Some(Answering {
                agent: exotel.agent.clone(),
                secret: key,
                account: None,
                signed_streams: exotel.signed_streams,
                places: None,
            })
        }
    };
    let jambonz = match &config.jambonz {
        None => None,
        Some(jambonz) => Some(Answering {
            agent: jambonz.agent.clone(),
            secret: token("jambonz", &jambonz.secret_env)?,
            account: jambonz.account.clone(),
            signed_streams: jambonz.signed_streams,
            places: None,
        }),
    };
    let plivo = match &config.plivo {
        None => None,
        Some(plivo) => Some(Answering {
            agent: plivo.agent.clone(),
            secret: token("plivo", &plivo.token_env)?,
            // Plivo names no account where it asks: its signature
            // says whose a call is.
            account: None,
            signed_streams: plivo.signed_streams,
            places: None,
        }),
    };
    Ok([twilio, telnyx, plivo, vonage, exotel, jambonz])
}

/// A token, in the variable `name` that the settings of `carrier` name,
/// as `read` reads it.
fn token_in(
    read: &impl Fn(&str) -> Option<String>,
    carrier: &str,
    name: &str,
) -> Result<Secret, Failure> {
    let token = read(name).unwrap_or_default();
    let token = token.trim();
    if token.is_empty() {
        return Err(Failure(format!(
            "the environment variable {name} holds no auth token or secret, and \
             `telephony.{carrier}` names it"
        )));
    }
    Ok(Secret::new(token))
}

/// `answering`, with how calls are placed through the API of `carrier`
/// where `places` says: through the key its requests are checked with, if
/// `same_key`, or the one `places` names. What cannot be asked so is said
/// now, and not at the first call.
fn placing(
    answering: Option<Answering>,
    carrier: Carrier,
    places: Option<&config::Places>,
    same_key: bool,
    read: &impl Fn(&str) -> Option<String>,
) -> Result<Option<Answering>, Failure> {
    let (Some(mut answering), Some(places)) = (answering.clone(), places) else {
        return Ok(answering);
    };
    let name = carrier.name();
    let key = match &places.key_env {
        Some(variable) => token_in(read, name, variable)?,
        None if same_key => answering.secret.clone(),
        None => {
            return Err(Failure(format!(
                "`telephony.{name}.places.key_env` names the environment variable that holds \
                 what {name}'s API is asked with"
            )));
        }
    };
    let api = Api {
        base: places
            .api
            .clone()
            .unwrap_or_else(|| carrier.api().to_owned()),
        account: places.account.clone().unwrap_or_default(),
        user: places.user.clone().unwrap_or_default(),
        key,
        application: places.application.clone().unwrap_or_default(),
    };
    let trial = Placing {
        to: "+15550101",
        from: "+15550100",
        answer: "https://voice.example/",
        stream: Some("wss://voice.example/"),
        at: SystemTime::now(),
    };
    carrier.placement(&api, &trial).map_err(|why| {
        Failure(format!(
            "`telephony.{name}.places` cannot place a call: {why}"
        ))
    })?;
    answering.places = Some(api);
    Ok(Some(answering))
}

/// What a form holds: its fields, as they read once they are decoded.
/// `None` for what is no form.
fn form(body: &[u8]) -> Option<Vec<(String, String)>> {
    let body = core::str::from_utf8(body).ok()?;
    let mut fields = Vec::new();
    for field in body.split('&').filter(|field| !field.is_empty()) {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        fields.push((decoded(name)?, decoded(value)?));
    }
    Some(fields)
}

/// A name or a value of a form, as it reads: a `+` is a space, and `%`
/// with two digits is the byte they name.
fn decoded(written: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(written.len());
    let mut rest = written.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digit = |byte: u8| char::from(byte).to_digit(16);
                let (high, low) = (digit(rest.next()?)?, digit(rest.next()?)?);
                u8::try_from(high * 16 + low).ok()?
            }
            other => other,
        });
    }
    String::from_utf8(bytes).ok()
}

/// The headers of a request that are text, for whoever checks that it
/// is a carrier's.
fn headers_of(headers: &HeaderMap) -> Vec<(&str, &str)> {
    headers
        .iter()
        .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
        .collect()
}

fn no_carrier() -> Problem {
    problem(
        StatusCode::NOT_FOUND,
        ErrorCode::UnknownMessage,
        "the daemon answers no calls of a carrier of that name",
    )
}

fn not_the_carriers(detail: impl Into<String>) -> Problem {
    Problem::of(ErrorCode::Forbidden, detail)
}

impl Shared {
    /// What answers the calls of the carrier a path names.
    fn answers(&self, named: &str) -> Result<(Carrier, &Telephony, &Answering), Problem> {
        let telephony = self.telephony.as_ref().ok_or_else(no_carrier)?;
        let carrier = Carrier::named(named).ok_or_else(no_carrier)?;
        let answering = telephony.answering(carrier).ok_or_else(no_carrier)?;
        Ok((carrier, telephony, answering))
    }

    /// The answer to `carrier`, which asks about the call `about`: a
    /// session is made for it, unless one was.
    fn answer(
        &self,
        carrier: Carrier,
        telephony: &Telephony,
        answering: &Answering,
        about: AskedAbout<'_>,
    ) -> Result<Answer, Problem> {
        let named = (carrier, about.call.to_owned());
        // Held until the call is remembered, so that a call that is
        // asked about twice at once is answered once.
        let mut calls = telephony.calls();
        if let Some(known) = calls.known.get(&named) {
            // The carrier asks again, and nothing has come with the
            // ticket it was given.
            if self.tickets.waits_for(known.session) {
                return Ok(known.answer.clone());
            }
            return Err(Problem::of(
                ErrorCode::OutOfPlace,
                "the call was answered: a request that was signed once is not taken twice",
            ));
        }
        let made = self.create_for_a_call(&answering.agent)?;
        let stream = telephony.stream_of(carrier);
        let answer = carrier
            .answer(
                &stream,
                about,
                &answering.secret,
                &[(TICKET, made.client_token.as_str())],
            )
            .map_err(|unanswerable| {
                eprintln!("waveportd: a call could not be answered: {unanswerable}");
                Problem::of(ErrorCode::Internal, "the call could not be answered")
            })?;
        // The name of a session is one this daemon made.
        let session = u128::from_str_radix(&made.session, 16).map(SessionId);
        let Ok(session) = session else {
            return Err(Problem::of(
                ErrorCode::Internal,
                "the call could not be answered",
            ));
        };
        let answered = Answered {
            session,
            answer: answer.clone(),
        };
        calls.remember(named, answered);
        Ok(answer)
    }

    /// The session of the call whose stream began with `started`, if the
    /// stream is let in: it says a ticket that is good, and is of the
    /// call the ticket was made for.
    fn admitted(&self, carrier: Carrier, started: &Started) -> Option<SessionId> {
        let (_, telephony, answering) = self.answers(carrier.name()).ok()?;
        let ticket = started.parameters.get(TICKET)?;
        // Used up here, whatever comes of it.
        let session = self.tickets.redeem_for_its_session(ticket)?;
        if let Some(account) = &answering.account
            && started.account.as_ref() != Some(account)
        {
            return None;
        }
        // A ticket lets in the stream of the call it was made for, and
        // of no other, whatever the other is.
        let calls = telephony.calls();
        let known = calls.known.get(&(carrier, started.call.clone()))?;
        (known.session == session).then_some(session)
    }
}

/// Answers a carrier that asks what to do with a call.
pub(crate) async fn voice(
    State(daemon): State<Arc<Shared>>,
    Path(named): Path<String>,
    request: Request,
) -> Result<Response, Refused> {
    let (carrier, telephony, answering) = daemon.answers(&named)?;
    let (asked, body, fields) = asked_with_fields(&daemon, carrier, request).await?;
    let url = telephony.asked_at("https", asked.uri.path(), asked.uri.query());
    let headers = headers_of(&asked.headers);
    // What is posted is signed as its fields, which those that sign a
    // body pass over; the fields of an address are signed with it.
    let posted = asked.method == Method::POST;
    let signed = Asked {
        url: &url,
        headers: &headers,
        form: if posted { &fields } else { &[] },
        body: &body,
        at: SystemTime::now(),
    };
    carrier
        .verify(&answering.secret, &signed)
        .map_err(|unverified| not_the_carriers(unverified.to_string()))?;
    let Some(about) = carrier.asks_about(&fields) else {
        return Err(Problem::of(ErrorCode::Malformed, "the request names no call").into());
    };
    if let Some(account) = &answering.account
        && about.account != Some(account.as_str())
    {
        return Err(not_the_carriers(
            "the call is of another account than the one whose calls are answered",
        )
        .into());
    }
    let answer = daemon.answer(carrier, telephony, answering, about)?;
    let mut response = (StatusCode::OK, answer.body).into_response();
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(answer.content_type));
    // It holds what lets a stream in.
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// What a form is.
const FORM: &str = "application/x-www-form-urlencoded";

/// What JSON is.
const JSON: &str = "application/json";

/// What a request says its body is, in lower case and without what
/// follows a `;`.
fn kind_of(headers: &HeaderMap) -> Option<String> {
    let kind = said(headers, CONTENT_TYPE)?;
    let kind = kind.split(';').next().unwrap_or(kind);
    Some(kind.trim().to_ascii_lowercase())
}

/// The fields of a JSON object: its members that are text. `None` for
/// a body that is no object.
fn json_fields(body: &[u8]) -> Option<Vec<(String, String)>> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let fields = value
        .as_object()?
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
        .collect();
    Some(fields)
}

/// A carrier's request, its body, and the fields it holds: those of its
/// address for a `GET`, and of its form or its JSON for a `POST`.
async fn asked_with_fields(
    daemon: &Shared,
    carrier: Carrier,
    request: Request,
) -> Result<
    (
        axum::http::request::Parts,
        axum::body::Bytes,
        Vec<(String, String)>,
    ),
    Refused,
> {
    let (asked, body) = request.into_parts();
    let kind = kind_of(&asked.headers);
    let posted = asked.method == Method::POST;
    let (expected, why) = match carrier.posts() {
        Posts::Form => (
            Some(FORM),
            "a carrier asks with a form, and says so: `Content-Type: \
             application/x-www-form-urlencoded`",
        ),
        Posts::Json => (
            Some(JSON),
            "this carrier asks with JSON, and says so: `Content-Type: application/json`",
        ),
        Posts::Nothing => (None, "this carrier asks with a `GET`"),
    };
    if posted && (expected.is_none() || kind.as_deref() != expected) {
        return Err(problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ErrorCode::Unsupported,
            why,
        )
        .into());
    }
    let Ok(body) = to_bytes(body, daemon.limits.body_bytes).await else {
        return Err(problem(
            StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::Malformed,
            "the body is larger than a body may be, or did not arrive",
        )
        .into());
    };
    let fields = match (posted, kind.as_deref()) {
        (false, _) => form(asked.uri.query().unwrap_or_default().as_bytes()),
        (true, Some(JSON)) => json_fields(&body),
        (true, _) => form(&body),
    };
    let Some(fields) = fields else {
        let detail = if posted {
            "the body is no form and no JSON object"
        } else {
            "the address holds no fields"
        };
        return Err(Problem::of(ErrorCode::Malformed, detail).into());
    };
    Ok((asked, body, fields))
}

/// A call to place, as `POST /v1/calls` asks for it.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlaceCall {
    /// The carrier, by its name.
    carrier: String,
    /// The number that is called.
    to: String,
    /// The number it is called from: one of the account's.
    from: String,
}

/// Places a call through a carrier's API, for whoever holds a control
/// key. The agent that answers the carrier's calls is on it once it is
/// answered.
pub(crate) async fn place(
    State(daemon): State<Arc<Shared>>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Result<Response, Refused> {
    http::control(&daemon, &headers)?;
    let asked: PlaceCall = http::read(&daemon, &headers, body).await?;
    let (carrier, telephony, answering) = daemon.answers(&asked.carrier)?;
    let Some(api) = &answering.places else {
        let detail = format!(
            "calls of {carrier} are answered and not placed: `telephony.{carrier}.places` says how"
        );
        return Err(Problem::of(ErrorCode::OutOfPlace, detail).into());
    };
    let answer = telephony.asked_at("https", &format!("/v1/telephony/{carrier}/voice"), None);
    // Exotel connects a call it places to a stream straight away: its
    // session, and the ticket that lets the stream in, are made first.
    let mut made = None;
    let mut stream = None;
    if carrier == Carrier::Exotel {
        let created = daemon.create_for_a_call(&answering.agent)?;
        let about = AskedAbout {
            call: "",
            account: None,
        };
        let answered = carrier
            .answer(
                &telephony.stream_of(carrier),
                about,
                &answering.secret,
                &[(TICKET, created.client_token.as_str())],
            )
            .map_err(|why| Problem::of(ErrorCode::Internal, why.to_string()))?;
        stream = serde_json::from_str::<serde_json::Value>(&answered.body)
            .ok()
            .and_then(|answer| answer.get("url")?.as_str().map(str::to_owned));
        made = Some(created);
    }
    let placing = Placing {
        to: &asked.to,
        from: &asked.from,
        answer: &answer,
        stream: stream.as_deref(),
        at: SystemTime::now(),
    };
    let placed = carrier
        .place(&telephony.http, api, &placing)
        .await
        .map_err(|error| {
            problem(
                StatusCode::BAD_GATEWAY,
                ErrorCode::Internal,
                &format!("{carrier} did not place the call: {error}"),
            )
        })?;
    if let Some(created) = &made {
        // The stream is let in for the call Exotel says it placed.
        let session = u128::from_str_radix(&created.session, 16).map(SessionId);
        let (Some(call), Ok(session)) = (&placed.call, session) else {
            let detail = format!("{carrier} placed the call and did not say which it is");
            return Err(problem(StatusCode::BAD_GATEWAY, ErrorCode::Internal, &detail).into());
        };
        let answer = Answer {
            content_type: "application/json",
            body: String::new(),
        };
        telephony
            .calls()
            .remember((carrier, call.clone()), Answered { session, answer });
    }
    let said = serde_json::json!({
        "carrier": carrier.name(),
        "call": placed.call,
        "request": placed.request,
        "session": made.map(|created| created.session),
    });
    Ok(http::json(StatusCode::CREATED, &said))
}

/// Answers a carrier that asks what follows a stream that is over:
/// that the call ends. It is signed as the carrier signs.
pub(crate) async fn done(
    State(daemon): State<Arc<Shared>>,
    Path(named): Path<String>,
    request: Request,
) -> Result<Response, Refused> {
    let (carrier, telephony, answering) = daemon.answers(&named)?;
    let Some(answer) = carrier.after_its_stream() else {
        return Err(no_carrier().into());
    };
    let (asked, body, _) = asked_with_fields(&daemon, carrier, request).await?;
    let url = telephony.asked_at("https", asked.uri.path(), asked.uri.query());
    let headers = headers_of(&asked.headers);
    let signed = Asked {
        url: &url,
        headers: &headers,
        form: &[],
        body: &body,
        at: SystemTime::now(),
    };
    carrier
        .verify(&answering.secret, &signed)
        .map_err(|unverified| not_the_carriers(unverified.to_string()))?;
    let mut response = (StatusCode::OK, answer.body).into_response();
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(answer.content_type));
    Ok(response)
}

/// Answers a carrier that asks for the stream of a call: the connection
/// becomes a WebSocket, and the call is heard from there on.
pub(crate) async fn stream(
    State(daemon): State<Arc<Shared>>,
    Path(named): Path<String>,
    mut request: Request,
) -> Result<Response, Refused> {
    let (carrier, telephony, answering) = daemon.answers(&named)?;
    if daemon.is_draining() {
        return Err(Shared::busy().into());
    }
    // What a stream says is in its address only for a carrier that
    // carries it there.
    if request.uri().query().is_some() && !carrier.says_in_its_address() {
        let detail = "the address of a stream says nothing: which call it is of is said as it \
                      begins";
        return Err(Problem::of(ErrorCode::Malformed, detail).into());
    }
    let url = telephony.stream_of(carrier);
    let headers = headers_of(request.headers());
    let signed = Asked {
        url: &url,
        headers: &headers,
        form: &[],
        body: &[],
        at: SystemTime::now(),
    };
    if let Err(unverified) = carrier.verify(&answering.secret, &signed) {
        if answering.signed_streams {
            return Err(not_the_carriers(unverified.to_string()).into());
        }
        telephony.say_unsigned(carrier, &unverified.to_string());
    }
    // The subprotocol a carrier asks for is agreed to, where it asks.
    let offered = request.headers().get_all(SEC_WEBSOCKET_PROTOCOL);
    let offered: Vec<&str> = offered
        .iter()
        .filter_map(|named| named.to_str().ok())
        .collect();
    let protocol = carrier
        .subprotocol()
        .filter(|protocol| ws::offers(offered.iter().copied(), protocol));
    let (upgraded, answer) = line::becomes_a_websocket(&mut request, protocol);
    if let Some(upgraded) = upgraded {
        tokio::spawn(serve(Arc::clone(&daemon), carrier, upgraded));
    }
    Ok(answer)
}

/// One stream, from the answer that made it a WebSocket to the session
/// that takes it.
async fn serve(daemon: Arc<Shared>, carrier: Carrier, upgraded: OnUpgrade) {
    // A carrier that left before it was answered was never there.
    let Ok(upgraded) = upgraded.await else {
        return;
    };
    let conn = WsConn::from_upgraded(TokioIo::new(upgraded)).await;
    let mut going = daemon.going();
    let began = tokio::select! {
        began = Call::of(carrier, conn, STARTS_WITHIN) => began,
        // Whoever has not said which call it brings is not waited for.
        () = raised(&mut going) => return,
    };
    // One that did not begin as a carrier's stream does is closed.
    let Ok(call) = began else {
        return;
    };
    match daemon.admitted(carrier, call.started()) {
        Some(session) => daemon.on_call(session, call).await,
        None => call.refuse().await,
    }
}

#[cfg(test)]
mod tests {

    use waveport_adapter_kit::secret::Secret;
    use waveport_ports::journal::SessionId;
    use waveport_transport_telephony_ws::{AskedAbout, Carrier};

    use super::{Answered, Calls, REMEMBERED, Telephony, decoded, form};
    use crate::config::Config;

    #[test]
    fn a_form_is_read_as_it_was_written() {
        let fields =
            form(b"CallSid=CA1&From=%2B15550100&Note=a+b%26c%3Dd&Empty=&Bare&%C3%A9=%c3%A9");
        let fields = fields.unwrap();
        let read: Vec<(&str, &str)> = fields
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                ("CallSid", "CA1"),
                ("From", "+15550100"),
                ("Note", "a b&c=d"),
                ("Empty", ""),
                ("Bare", ""),
                ("é", "é"),
            ]
        );
        assert_eq!(form(b""), Some(Vec::new()));
        // What is cut off, what names no byte, and what is no text.
        for none in ["a=%", "a=%4", "a=%zz", "a=%ff", "%e9=1"] {
            assert_eq!(form(none.as_bytes()), None, "{none}");
        }
        assert_eq!(form(&[b'a', b'=', 0xff]), None);
        assert_eq!(decoded("%2b+%2B").as_deref(), Some("+ +"));
    }

    fn answered(session: u128) -> Answered {
        let about = AskedAbout {
            call: "CA1",
            account: None,
        };
        let key = Secret::new("a-made-up-token");
        let answer = Carrier::Twilio.answer("wss://voice.example/stream", about, &key, &[]);
        Answered {
            session: SessionId(session),
            answer: answer.unwrap(),
        }
    }

    #[test]
    fn the_last_calls_are_remembered_and_the_oldest_is_forgotten_for_the_next() {
        let call = |n: usize| (Carrier::Twilio, format!("CA{n}"));
        let mut calls = Calls::default();
        for n in 0..REMEMBERED {
            calls.remember(call(n), answered(1));
        }
        assert_eq!(
            (calls.known.len(), calls.order.len()),
            (REMEMBERED, REMEMBERED)
        );
        assert!(calls.known.contains_key(&call(0)));
        // One more, and the oldest is forgotten for it: that one and no
        // other.
        calls.remember(call(REMEMBERED), answered(2));
        assert_eq!(
            (calls.known.len(), calls.order.len()),
            (REMEMBERED, REMEMBERED)
        );
        assert!(!calls.known.contains_key(&call(0)));
        assert!(calls.known.contains_key(&call(1)));
        assert_eq!(calls.known[&call(REMEMBERED)].session, SessionId(2));
        calls.remember(call(REMEMBERED + 1), answered(3));
        assert!(!calls.known.contains_key(&call(1)));
        assert!(calls.known.contains_key(&call(2)));
        assert_eq!(calls.order.front(), Some(&call(2)));
    }

    const CALLS: &str = "[telephony]\npublic = \"https://voice.example/\"\n\
                         [telephony.twilio]\nagent = \"desk\"\ntoken_env = \"A_TOKEN\"\n\
                         [agents.desk.speech.stt]\nprovider = \"openai\"\n\
                         [agents.desk.speech.tts]\nprovider = \"cartesia\"\n";

    #[test]
    fn a_daemon_that_answers_calls_holds_what_its_carrier_signs_with() {
        let config = Config::from_toml(CALLS).unwrap();
        let held = |token: &'static str| {
            Telephony::held_by(&config.telephony, |name| {
                (name == "A_TOKEN").then(|| token.to_owned())
            })
        };
        let telephony = held(" a-made-up-token\n").unwrap().unwrap();
        assert_eq!(telephony.host(), "voice.example");
        assert_eq!(telephony.carriers().collect::<Vec<_>>(), [Carrier::Twilio]);
        // The addresses are as the carrier writes them.
        assert_eq!(
            telephony.asked_at("https", "/v1/telephony/twilio/voice", Some("a=1")),
            "https://voice.example/v1/telephony/twilio/voice?a=1"
        );
        assert_eq!(
            telephony.stream_of(Carrier::Twilio),
            "wss://voice.example/v1/telephony/twilio/stream"
        );
        // A variable that holds nothing is no token, and what one holds
        // is not said.
        for none in ["", "  "] {
            let Err(failure) = held(none) else {
                panic!("a daemon was given no token and took it");
            };
            assert!(failure.0.contains("A_TOKEN"), "{failure}");
        }
        // A daemon that is told of no carrier answers no calls, though
        // it is told where carriers would reach it.
        let reached = "[telephony]\npublic = \"https://voice.example\"\n[agents.desk]\n";
        let reached = Config::from_toml(reached).unwrap();
        let none = Telephony::held_by(&reached.telephony, |_| Some("a-made-up-token".to_owned()));
        assert!(none.unwrap().is_none());
        let quiet = Config::from_toml("[agents.desk]\n").unwrap();
        assert!(
            Telephony::held_by(&quiet.telephony, |_| None)
                .unwrap()
                .is_none()
        );
    }
}
