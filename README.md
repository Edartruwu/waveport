# Waveport

Waveport is an open-source platform for real-time voice and multimodal AI agents, written in Rust. One runtime is meant to be both the agent framework and the system that operates it: it runs conversations, terminates media, dispatches work across a fleet and journals every session.

## Status

**Foundations, the first measurements, the session kernel, the audio path, the ports, the runtime, an agent to talk to, with a choice of providers, a journal that outlasts its process, and a session that says what it did and is held to what it may cost.** The repository holds the workspace, the quality gates, the test and benchmark harnesses, and the first product code. The session kernel decides who has the floor, what the agent says and how much of it was heard, which tool calls run and what became of each, and what a session is after its process died. The audio path turns the packets of a transport into audio in order and the audio of speech synthesis into frames handed over at the pace they are heard, and knows how much of a response has been heard. Both are libraries with no I/O. The ports are the traits that a provider, a transport, a store or a tool implements, each with a statement of what it can do, and a planner that decides from those statements how a session is run and names what it will do less well. The runtime runs sessions: each is one task on a thread it never leaves, which drives the kernel and the audio path through the ports, keeps a journal and goes on from it after its process has died, while the models that listen are shared by all sessions. Behind the ports there is every part a voice agent needs, and for some a choice: the two models that listen for speech and for the end of a turn, speech recognition by OpenAI, Deepgram or AssemblyAI, any language model behind an OpenAI-compatible API, speech synthesis by Cartesia or ElevenLabs, and for a transport the microphone and loudspeaker of the machine or a WebSocket. The `waveport` command puts them together into an agent you can talk to, at the machine it runs on or from another terminal. It keeps its calls in a journal in a file: a call whose process was killed is gone on with by the next one, with `--resume last`.

Phase 1 of the [roadmap](ROADMAP.md) is done. Its first step, a throwaway [density spike](docs/decisions/0001-density-spike.md), chose the inference backend and the allocator and measured what one voice session costs. The kernel is the second: it passes the six scenarios written before it, and its invariants are checked on random sessions and on every path through small ones. The audio path is the third: Opus and G.711, the change of rate, a reorder buffer, pacing and the playout ledger, with no allocation per frame. The ports are the fourth, with the plumbing adapters share: a stream helper, WebSocket and HTTP clients and a parser for server-sent events. The runtime is the fifth: shards, the session actor and the compute plane, tried every night on ten thousand sessions made up from seeds, with parts that fail, lines that lose packets and processes that die. The first voice loop is the sixth: the listening models, the first three providers, the local-audio transport and the `waveport` command, with a whole call run from a script on every platform against servers that stand in for the providers. The seventh adds three providers (Deepgram and AssemblyAI to hear, ElevenLabs to speak), a transport whose far end connects over a WebSocket, with its client, and a workflow that runs the tests against the providers themselves every night. All six adapters have been tried against their providers, the four that were written from documentation on 16 November 2026, which changed two of them (the [architecture](docs/architecture.md), section 8.5). The eighth is the journal on disk: one file, one sync for everything that is stored together, a session's state kept beside its records, and a resume token that is the right to go on with a call. It is tried on a disk that loses its power in the middle of a commit, and the command itself is killed at six places in a call and has to go on with it. The ninth is what a session tells and what it is held to: traces and metrics for a collector, a report of each call, and gates on how long the parts of a turn take, what a session holds in memory and how much of a thread it takes. With that the code of phase 1 is written. **Its exit criteria have been shown**, the last of them by a person who talked to the agent at a microphone. One target of the design is not met: a session that listens holds 528 to 586 KB, above the 300 KB asked of the usual one (the [architecture](docs/architecture.md), section 12, says why and what the choice is). Phase 2, which makes the agent reachable from a browser, a phone and a text client, has started: an agent can be written to as well as spoken to, and the `waveportd` daemon runs the agents of a file and serves their sessions over HTTP and on a WebSocket, with a client for a page in a browser and a page to try the agents on ([below](#running-the-daemon)). For the phone there is the transport of a call that a carrier streams, with Twilio as its first carrier, and the daemon answers the calls Twilio brings ([below](#running-the-daemon)): both are written from Twilio's documentation and held against a stand-in, not yet against Twilio.

## Documents

| Document | Contents |
|---|---|
| [ROADMAP.md](ROADMAP.md) | What will be built, in which phases, and why |
| [docs/architecture.md](docs/architecture.md) | The design: layers, session kernel, ports, performance targets, tech stack |
| [docs/ecosystem.md](docs/ecosystem.md) | Everything the repository will contain, traced to the gap it closes |
| [docs/stability.md](docs/stability.md) | What each crate promises about its API |
| [docs/decisions/](docs/decisions/) | Decisions that rest on a measurement, with the numbers |
| [CONTRIBUTING.md](CONTRIBUTING.md) | The gates and the rules they enforce |

## Layout

Waveport follows a ports-and-adapters design with a domain-driven core. Dependencies point inward only, and a build gate enforces it.

| Path | Contents |
|---|---|
| `crates/core/waveport-domain` | Domain model and the session kernel. `no_std`: no sockets, clocks or threads |
| `crates/core/waveport-media` | The per-frame audio path: reordering, decoding, resampling, pacing |
| `crates/core/waveport-ports` | The traits adapters implement, what each can say it does, and the session planner |
| `crates/core/waveport-adapter-kit` | What adapters share: a stream helper, WebSocket and HTTP clients, connections kept for the next response, server-sent events, retry classes, and what transports that carry audio over messages have in common |
| `crates/core/waveport-runtime` | Application layer: runs sessions. Shards, the session actor, and the compute plane that shares the listening models among sessions |
| `crates/core/waveport-control` | Application layer: runs the fleet |
| `crates/core/waveport-protocol` | Wire formats: client protocol, control API, journal records. Depends on no other crate |
| `crates/adapters/models/onnx` | The models that listen, run by ONNX Runtime: Silero VAD and Smart Turn |
| `crates/adapters/stt/openai` | Speech recognition by OpenAI's realtime transcription |
| `crates/adapters/stt/deepgram` | Speech recognition by Deepgram's live transcription |
| `crates/adapters/stt/assemblyai` | Speech recognition by AssemblyAI's streaming transcription |
| `crates/adapters/llm/openai-compat` | Language models behind an OpenAI-compatible chat completions API |
| `crates/adapters/tts/cartesia` | Speech synthesis by Cartesia, with the time of every word |
| `crates/adapters/tts/elevenlabs` | Speech synthesis by ElevenLabs, with the time of every character |
| `crates/adapters/transport/local-audio` | The microphone and loudspeaker of this machine, or a caller who follows a script |
| `crates/adapters/transport/websocket` | A far end that connects over a WebSocket, and the client for it. For this machine and networks that are trusted |
| `crates/adapters/transport/telephony-ws` | A telephone call that a carrier streams over a WebSocket, from Twilio, Telnyx, Plivo, Vonage, Exotel or jambonz, and a stand-in for a carrier for tests. Not yet held against a carrier |
| `crates/adapters/transport/webrtc` | A browser on a WebRTC call, and a client for it without a browser. Not yet held against a browser |
| `crates/adapters/store/memory` | A journal that lasts as long as its process |
| `crates/adapters/store/journal` | A journal in a file on this machine, from which a session goes on after its process died |
| `apps/waveport-assembly` | What an agent is made of, as one definition, and a session put together from it. Whatever runs agents does it here |
| `apps/waveport-cli` | The `waveport` command: an agent defined on a command line, at this machine's sound devices, over a WebSocket or in writing, and a caller of one, over a WebSocket or on a WebRTC call to a daemon |
| `apps/waveportd` | The `waveportd` daemon: agents defined in a file, and sessions of them for whoever asks over HTTP, comes on a WebSocket, calls over WebRTC, or calls through a carrier |
| `crates/testing/waveport-sim` | Deterministic simulation: seeded runs with a virtual clock |
| `crates/testing/waveport-kernel-sim` | The session kernel under test: scenarios explored along every path, random sessions, every path through small sessions, and recorded sessions replayed, with the invariants checked at every step |
| `crates/testing/waveport-alloc-counter` | Counting allocator, to prove a code path does not allocate |
| `crates/testing/waveport-testkit` | Fakes of every port, and the checks every implementation of a port has to pass |
| `benches/` | Wall-clock and instruction-count benchmarks |
| `sdks/js` | The client for a page in a browser, and the page a daemon serves to try its agents on |
| `sdks/pipecat-stock` | Not a client of ours: the stock client of Pipecat's on a page, which the daemon is held against in a browser |
| `sdks/pipecat-transport` | A transport for Pipecat's client that calls with the client of ours: for an application that keeps Pipecat's client and wants a call that comes back, another way where none gets through, and what was played said as it is played |
| `xtask/` | The repository's gates, run as `cargo xtask <command>` |
| `assets/` | The lock file that pins model files; `cargo xtask fetch-assets` downloads them |
| `perf/` | What the performance gates hold the code to (`targets.toml`), the record of a machine (`baselines/`), and what the density spike measured (`spike/`) |

`waveport-control` is a documented skeleton today. Further adapters and applications, and the other SDKs, are added in the phases that need them.

## Building and checking

You need [rustup](https://rustup.rs/); the toolchain is pinned and installs itself. You also need CMake and a C compiler, and on Linux the ALSA headers (`sudo apt-get install libasound2-dev` on Debian and Ubuntu).

```sh
cargo build --workspace
cargo xtask ci --fast    # format, policy, Clippy and tests
cargo xtask ci           # every gate
```

[CONTRIBUTING.md](CONTRIBUTING.md) lists the gates, the extra tools the slower ones need, and the rules for layers, lints, `unsafe` code, dependencies and pull-request titles.

## Talking to an agent

Told nothing else, the agent hears through OpenAI, thinks with an OpenAI model and speaks through Cartesia, so it needs a key for each, in the environment. Wear headphones: nothing takes the agent's voice out of what the microphone hears, and an agent that hears itself stops speaking.

```sh
cargo xtask fetch-assets         # the listening models and the library that runs them, once
export OPENAI_API_KEY=…
export CARTESIA_API_KEY=…
cargo run --release -p waveport-cli -- dev --greeting "Hello! What can I do for you?"
```

The command prints what it heard, what the agent said and how long the first sound of each answer took. Ask it what time it is, or tell it goodbye: those are its two tools. Ctrl-C ends the call.

| Command | What it does |
|---|---|
| `waveport dev` | An agent on this machine's microphone and loudspeaker. `--half-duplex` is for loudspeakers without headphones: the microphone is silenced while the agent speaks, so the agent cannot be interrupted |
| `waveport run --script <file>` | The same agent with a caller who follows a script of recordings and silences. `--record <file>` keeps what the caller was played |
| `waveport serve` | The same agent for callers who are somewhere else: it takes calls over a WebSocket, at `127.0.0.1:9283` unless `--listen` says otherwise, as many at a time as come. Nothing asks a caller who they are, so it takes calls from other machines only with `--exposed`. A caller whose connection drops is waited for, and with `--resume` a caller comes back to a call that broke off with the agent's process |
| `waveport client` | Calls an agent that `waveport serve` runs, from this machine's microphone and loudspeaker or from a script. When its connection drops it comes back to the call by itself. With `--webrtc --agent <NAME>` it calls an agent of a daemon over WebRTC instead |
| `waveport chat` | The same agent in writing, at the terminal: it needs the language model alone. What it writes is shown as it is written, and a line typed while it writes stops it there. Lines from a file or another command are said one at a time, each when the one before is answered |
| `waveport calls` | Lists the calls that broke off and are kept, for `--resume` |
| `waveport devices` | Lists the sound devices, for `--microphone` and `--loudspeaker` |

`--stt openai|deepgram|assemblyai` and `--tts cartesia|elevenlabs` say who hears and who speaks. Each provider brings its own model, voice and the name of the variable that holds its key (`DEEPGRAM_API_KEY`, `ASSEMBLYAI_API_KEY`, `ELEVENLABS_API_KEY`):

```sh
export DEEPGRAM_API_KEY=…
export ELEVENLABS_API_KEY=…
cargo run --release -p waveport-cli -- dev --stt deepgram --tts elevenlabs
```

`--llm-url` points the agent at any server that speaks the chat completions protocol, a model on this machine among them. `waveport dev --help` lists the rest. A key is never an argument: `--stt-key-env`, `--llm-key-env` and `--tts-key-env` name the variables that hold them.

`--otlp <address>` tells an OpenTelemetry collector what the calls do, as traces and metrics over HTTP: one trace for each turn, with the model's responses and the tool calls inside it, and how long each part took. `--report <file>`, for `dev` and `run`, writes the same as JSON when the call is over. Neither holds a word of the call. What a collector asks for in headers is read from `OTEL_EXPORTER_OTLP_HEADERS`. This has been tried against a stand-in for a collector and not yet against one that somebody runs.

The command keeps its calls in `.waveport/journal.redb`, in the folder it is run in, with what was said in them; the file is its owner's alone. A call that broke off, because the command was killed or the machine went down, is gone on with from there:

```sh
cargo run --release -p waveport-cli -- dev --resume last
```

The agent then knows what was said before, is told that something was lost, and gives the answer it still owed. To see it, kill the command in the middle of an answer (`kill -9`, not Ctrl-C, which ends the call) and run the line above. A call that ended is taken out of the file; one that broke off stays there until it has been gone on with to its end, and deleting the file lets go of them all. `--journal <file>` keeps the calls somewhere else and `--no-journal` keeps none. A call over a WebSocket cannot be gone on with yet.

## Running the daemon

`waveportd` runs the agents a file defines and is asked for sessions over HTTP. A session is written to and followed, as below, or its far end is on a WebSocket and speaks or writes there.

```toml
# waveportd.toml
listen = "127.0.0.1:7070"

[journal]
file = "sessions.redb"          # without one, sessions are kept in memory

[agents.front-desk]
instructions = "You answer for a bakery, briefly."
greeting = "Good morning. What can I do for you?"
```

```sh
export OPENAI_API_KEY=…
cargo run --release -p waveportd -- --config waveportd.toml
```

An application makes a session and is given a token for the session's far end. The far end connects with it, is told what the session does as server-sent events, and types:

```sh
curl -s -X POST localhost:7070/v1/sessions \
  -H 'Content-Type: application/json' -d '{"agent":"front-desk"}'
# {"session":"…","client_token":"wpc1_…","connect_within_ms":60000}

curl -N "localhost:7070/v1/sessions/$SESSION/events?features=said" \
  -H "Authorization: Bearer $CLIENT_TOKEN"
# event: welcome
# data: {"type":"welcome","v":1,"session":"…","life":1,"resumed":false,"resume_token":"wpr1_…",…}

curl -s -X POST "localhost:7070/v1/sessions/$SESSION/input" \
  -H "Authorization: Bearer $RESUME_TOKEN" \
  -H 'Content-Type: application/json' -d '{"type":"text","text":"Are you open on Sundays?"}'
```

The stream is the server's half of client protocol v1 (the [architecture](docs/architecture.md), sections 8.6 and 8.7). A stream that was cut is come back to with the resume token and the `id` of the last event (`Last-Event-ID`), and the client is sent what it missed. That holds across daemons too: stop this one (Ctrl-C lets an answer end first; `kill -9` does not), start it again, and connect as before. The session goes on, in its next life, and the client is told what it has come to.

A far end can be on a line instead: a WebSocket at `/v1/client` that speaks the whole of the protocol. Its first message is a hello with the client token, and with the audio it sends and takes, as plain samples or as Opus. With no audio in its hello it writes. A session that is started this way hears and speaks if its agent can, which its definition says:

```toml
assets = "target/assets"         # the models that listen: cargo xtask fetch-assets

[agents.front-desk.speech]       # OpenAI hears and Cartesia speaks, unless it says otherwise
language = "en"
```

A client whose connection drops comes back with the resume token and is on the line again, and the session, which waited, goes on. The token is never in the address: a request for a line with anything after a `?` is refused.

**From a browser.** A daemon that listens on this machine alone serves a page to try its agents on, at `/playground/`: it makes a session of an agent and talks or writes to it. One that listens anywhere else serves it only if its file says `playground = true`. To see it without a key of any provider:

```sh
cargo xtask fetch-assets
cargo run -p waveportd --example stand_in -- --listen 127.0.0.1:8080
# then open http://127.0.0.1:8080/playground/
```

That daemon's agent has stand-ins for its providers: it greets, hears one question whatever is said, answers with a tone for a voice, and ends the call. The page is made with the client for JavaScript ([`sdks/js`](sdks/js/README.md)), which the daemon serves beside it and which an application's own page uses in the same way:

```js
import { call } from "./sdk/index.js";

// From a click: a browser plays no sound for a page its user has not touched.
const { client, voice } = await call("https://voice.example", { token, voice: true });
client.on("view", (view) => render(view.state.items));
```

It plays what the agent says and tells the session what was played, by the sample, sends the microphone as Opus where the browser codes it and as plain samples elsewhere, and comes back by itself when its line drops. It is tested in a headless Chrome in every test run. Firefox and Safari have not been tried yet.

A daemon that listens on this machine alone asks for no key, and still refuses a page from elsewhere. One that listens anywhere else needs a control key, which the file names and never holds:

```toml
listen = "0.0.0.0:7070"
hosts = ["voice.example"]                  # the names it is reached by
allowed_origins = ["https://app.example"]  # the pages that may ask from a browser

[control]
key_env = ["WAVEPORTD_KEY"]                # the environment variable that holds the key
```

Sessions run on threads of their own, the shards. On Linux each can be given a processor of its own, and every other thread of the daemon is then kept off those:

```toml
shards = 2
processors = [2, 3]    # one for each shard, by the system's number for it
```

Nothing is kept anywhere unless the file says where: only whoever runs the machine knows which processors are whose ([decision 0003](docs/decisions/0003-shard-pinning.md)).

**On the telephone.** A daemon answers the calls Twilio, Telnyx, Plivo, Vonage, Exotel or jambonz bring to a number, with an agent that hears and speaks:

```toml
[telephony]
public = "https://voice.example"     # where carriers reach the daemon

[telephony.twilio]
agent = "front-desk"
token_env = "TWILIO_AUTH_TOKEN"      # the environment variable that holds the account's auth token
# account = "AC…"                    # answer the calls of this account only

[telephony.telnyx]                    # a TeXML application, set to ask with a POST
agent = "front-desk"
public_key = "…"                     # the account's public key, in base64, as its portal shows it

[telephony.plivo]                     # an application set to ask with a POST
agent = "front-desk"
token_env = "PLIVO_AUTH_TOKEN"

[telephony.vonage]                    # an application that signs its webhooks
agent = "front-desk"
secret_env = "VONAGE_SIGNATURE_SECRET"

[telephony.exotel]                    # a Voicebot applet at https://name:password@…/v1/telephony/exotel/voice
agent = "front-desk"
username = "a-name-of-yours"
password_env = "EXOTEL_STREAM_PASSWORD"

[telephony.jambonz]                   # an application whose call webhook is the daemon's
agent = "front-desk"
secret_env = "JAMBONZ_WEBHOOK_SECRET"

[telephony.twilio.places]             # calls placed with POST /v1/calls, through Twilio's API
account = "AC…"                      # asked with the auth token above
```

`POST /v1/calls` with `{"carrier": "twilio", "to": "+…", "from": "+…"}` places a call through the carrier's API, and the agent is on it once it is answered. The other carriers take a `places` table too: Telnyx, Vonage, Exotel and jambonz with the variable their API key is in (`key_env`), and Telnyx, Vonage and jambonz with the application a call is of.

The number is told, at Twilio, to ask `https://voice.example/v1/telephony/twilio/voice` when a call comes in, and likewise at the others with their names. The daemon checks that the request is signed as its carrier signs, makes a session of the agent, and answers with the document that connects the call to a stream of its own (`wss://voice.example/v1/telephony/twilio/stream`, and so on), which whatever ends TLS in front of the daemon has to pass on as a WebSocket. The session is one like any other from there: an application follows it and writes to it with a control key. This is written from the carriers' documentation and tested against a stand-in for each. **No call has been made through any of them yet**: that is left to whoever has an account, and [CONTRIBUTING](CONTRIBUTING.md) says what such a call is to find out and how to report it. Section 8.7 of the [architecture](docs/architecture.md) says what is not known until one is.

**On a WebRTC call.** A daemon answers calls over WebRTC, for the sessions of its agents that hear and speak:

```toml
[webrtc]
udp = "0.0.0.0:7071"          # where the datagrams of every call are taken
tcp = "0.0.0.0:7071"          # and connections, from networks that let no datagram out
reached_at = "203.0.113.5"    # the address far ends are told to send to

[[webrtc.ice_servers]]        # told to far ends with the answer; the daemon uses none itself
urls = ["turn:turn.example.net?transport=udp"]
secret_env = "TURN_SECRET"    # the secret the TURN server shares: each far end is made a name and a password of its own
```

A far end posts its offer to `/v1/webrtc` with the client token of its session, as WHIP has it, and is answered with the answer and where its call is. It then says hello on the data channel of the call, as it would on a WebSocket, and comes back with another call when its call drops. `waveport client --webrtc --agent front-desk` is such a far end, from this machine's microphone or from a script. The daemon answers the checks of a far end and makes none, so `udp` has to be reached from wherever its callers are. The client for a page (`sdks/js`) makes its spoken calls this way, and over a WebSocket where no call gets through: a headless Chrome on the daemon's page does in every test run, and a Firefox did when it was run by hand. **Firefox makes no call to `127.0.0.1`**: to be called by one from the same machine, a daemon takes its calls at the address the machine has on its network. Safari has not been tried.

**From an application written for Pipecat's client.** A daemon that answers calls over WebRTC also answers what Pipecat's JavaScript client asks of a Pipecat server, and speaks that client's protocol (RTVI 2.3.0) on the call. An application built on `@pipecat-ai/client-js` with its `SmallWebRTC` transport calls an agent by being given the daemon's address:

```js
const client = new PipecatClient({ transport: new SmallWebRTCTransport(), enableMic: true });
await client.connect({ webrtcRequestParams: { endpoint: "http://127.0.0.1:7070/api/offer?agent=front-desk" } });
// or, for an application that has its bot started first:
await client.startBotAndConnect({ endpoint: "http://127.0.0.1:7070/start?agent=front-desk" });
```

The page such an application is served from is named in the daemon's file (`allowed_origins`), or it may ask nothing. A daemon with a control key makes a session for whoever says the key, which is for a server and not for a page: the application's server asks for the session (`POST /v1/sessions`) and gives its page the client token, which the page says as `headers` (`Authorization: Bearer`) with what it asks. The client is told who speaks, what is recognised, what the agent says as it goes out and as it is heard, tool calls by their name, and when its bot has left; `sendText`, `sendDTMF` and `disconnectBot` do what they say, and a client whose network failed is back on its session with its next call. Everything else of RTVI is refused by the id of the message, and [decision 0006](docs/decisions/0006-rtvi-gateway.md) says which. Such a client does not say what it played, so what its listener heard is estimated, as on a telephone, and it has no call that resumes and no other way when none gets through: those are what the client of ours is for, and an application that keeps Pipecat's client has them by giving it another transport, [`sdks/pipecat-transport`](sdks/pipecat-transport/README.md), which makes its calls with the client of ours and speaks RTVI to the application in the page. The stock client is on whole sessions with the daemon in a headless Chrome in every test run, at the versions [`sdks/pipecat-stock`](sdks/pipecat-stock/README.md) names, and every night at the newest, with the transport it comes with and with that one. **No application that anybody wrote has been pointed at a daemon, and Pipecat's clients for phones have not been tried.**

It serves HTTP without TLS, and is to stand behind something that ends TLS. `waveportd --config <file> --check` reads a file and says what is wrong with it.

## Licence

Licensed under the [Apache License, Version 2.0](LICENSE). Copyright 2026 The Waveport Authors.
