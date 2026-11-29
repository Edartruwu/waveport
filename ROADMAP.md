# Waveport roadmap

Waveport is an open-source platform for real-time voice and multimodal AI agents, written in Rust. One runtime is both the agent framework and the system that operates it: it runs conversations, terminates media, dispatches work across a fleet, journals every session, and ships the models, console and connectors needed to run all of it on your own servers.

**Status (29 November 2026):** phase 0 (foundations) is complete: its gates pass in CI on Linux (x86-64 and arm64), macOS and Windows. Phase 1 (kernel and first voice loop) is complete too. Its first item, the density spike, is done, and what it decided is in [decision 0001](docs/decisions/0001-density-spike.md). The session kernel is written: it takes turns, speaks, keeps the conversation, runs tool calls, lets a second agent answer a call or take the floor, closes, and is rebuilt from its journal. All six of its scenarios pass, and its eleven invariants hold on 4,800 random sessions and about 300,000 states of small sessions in every test run, and on 1.6 million sessions and 13 million states every night. The audio path is written too: Opus and G.711, the change of rate, the inbound path and the outbound path, with no allocation per frame and its cost per frame held by a gate. The ports are written, with the session planner and what adapters share. The runtime is written: shards, the session actor that drives the kernel and the audio path through the ports, and the compute plane that shares the listening models. With a fake in every port it holds the six scenarios and the eleven invariants on 400 sessions made up from seeds in every test run and on 16,000 every night, with parts that fail, lines that lose packets or drop, and processes that die and go on from their journal. The first voice loop is closed: the two models that listen, the first provider of each kind, the sound devices of the machine and the `waveport` command make an agent to talk to, and a whole call is run from a script in every test run on all four platforms. There is now a choice of providers (OpenAI, Deepgram or AssemblyAI to hear, Cartesia or ElevenLabs to speak) and a second transport, over a WebSocket. Every provider adapter has been held against its provider: the ones for OpenAI as they were written, the other four on 16 November 2026, which found two things to change. The journal is on disk: a session keeps its records and its state in a file, and the `waveport` command, killed at six places in a call in every test run on all four platforms, goes on with the call in its next process, with a tool that acts having acted once. Traces and metrics are written: a session tells a collector what it does, one trace for each turn, and the `waveport` command writes a report of a call. The performance gates are written: every test run holds whole calls on the session actor to how long the parts of a turn may take and to what a session may hold, every night a thousand calls have to give back every byte, and `cargo xtask perf` records and checks, on one machine, how much of a thread a session takes. All of the code of phase 1 is written, and its four exit criteria have been shown: the last of them, a person who talks to an agent from a laptop, by 28 November 2026, at a microphone (`waveport dev`). Open from the measurements: the threads of the shards are not pinned by themselves, and can be since the daemon of phase 2 gives a process more than one shard, since what was measured is a gain on a laptop whose cores are not alike, and runners whose cores are alike did as well with nothing pinned ([decision 0003](docs/decisions/0003-shard-pinning.md)); and a session that listens holds what its buffers cost, 466 to 524 KB, which is what its target is restated at: when sessions can be parked, the 8 s it looks back on are borrowed for a turn and its 3 s of speech for an answer from a pool of the shard's, and it holds about 90 to 150 KB ([decision 0002](docs/decisions/0002-idle-session-memory.md), and section 12 of the [architecture](docs/architecture.md)). Phase 2 has started, with what its channels need of the core. Its stories are told to the kernel before the kernel knows them: ten scenarios, of which the three in writing, the two of a line that drops and the two of keys pass, and three wait for what they describe. A session is run through the driver of its shape, and the second shape is there: a session of text, which thinks with a language model, has its tools and neither hears nor speaks. The kernel is the one that takes calls, unchanged. What such a session writes is told as it is written to whoever follows it, what is on record of an answer that was typed over is what its reader was given, and `waveport chat` is one at a terminal, run in every test run on four platforms. Four of the six scenarios are told in writing, and with chats made up from seeds they are 200 sessions of text in every test run and 8,000 every night. It holds 22 KB after ten messages and 72 KB after a hundred, inside what is asked of a session without a voice, and every night a thousand chats have to give back every byte. Client protocol v1 is written down, with the bodies of the control API: what a client and a session say to each other on any connection, what a client is shown of a session's journal, and how a client that was away, or whose session's process died, is brought to where the session is. The daemon is there, `waveportd`: it runs the agents a file defines, makes sessions for whoever holds a control key, and serves a session of text over HTTP, as a stream of server-sent events that speaks the server's half of the protocol. A client comes back to a stream and is told what it missed, also in the daemon that is started after one was stopped or killed. Its shards can be kept on processors of their own, and every other thread of it off those: on Linux, and only where its file names the processors. That is the first third of the phase's first exit criterion, shown in tests: a text chat. The WebSocket transport speaks the protocol, with audio as plain samples or as Opus: a caller whose connection drops is given its line back, and a caller whose agent died is given its call back by the agent that is started after it (`waveport serve --resume`), on the connection it came back on. Every transport is held to one set of rules from here on, through a client of its own. The daemon takes clients on that transport: a far end on a WebSocket is on the line of its session, which hears and speaks if the client does and its agent can, and a whole call is run over it in Opus in every test run. A client whose connection drops is on the line again when it comes back, also with the daemon that is started after one was stopped or killed. The client for a page in a browser is there (`sdks/js`), with a page the daemon serves to try its agents on: it plays what the agent says and tells the session what was played by the sample, sends the microphone as Opus where the browser codes it, and comes back by itself when its line drops. That is the second third of the criterion, shown in tests: in every test run a headless Chrome is on that page of the real daemon, with a recording for a microphone, and has a spoken call from the greeting to the goodbye, as Opus and as plain samples, a session in writing, and one whose line drops. A person at the page with a microphone is still to come, and so are Firefox and Safari. The transport of a call that a carrier streams is there (`waveport-transport-telephony-ws`), with six carriers: Twilio, Telnyx, Plivo, Vonage, Exotel and jambonz. For each it has the caller's audio and keys, the agent's audio, what the carrier says the caller was played, a discard, the answer a call is connected to a stream with, and the check that a request is the carrier's. A call is G.711 at 8 kHz with Twilio, and 16-bit samples at 16 kHz with the other five, which is what the listening models take; Exotel takes them in pieces of 100 ms or more. It is written from each carrier's documentation, Twilio's as read on 17 November 2026 and the others' on 29 November, and held against a stand-in that does what the documentation says. It has not been held against a carrier, for which there is no account. The daemon answers the calls a carrier brings: asked about a call in a request that is signed as its carrier signs, it makes a session of the agent that answers calls and connects the call to a stream of its own, on which the session hears and speaks at the rate of the carrier's line. That is the last third of the criterion, shown in tests: in every test run one agent of one daemon answers in writing, on a client's line and on a call that the stand-in for Twilio brings, and the same agent answers a call of each of the other five. A call through a carrier is still to come. The transport of a WebRTC call is there (`waveport-transport-webrtc`), on `str0m` with ciphers of its own, so that nothing of a call is C: one socket for every call and a listener for far ends that can send no datagram, redundant audio where it is offered, an encoder that is told what its far end loses, the keys of a telephone both ways, the client protocol on a data channel, a client that offers again when its network changed, and a client of its own, which offers what Chrome and Firefox offered when they were measured. It keeps the rules of every transport over datagrams and over a connection. The daemon answers calls with it: an offer is posted and answered in the shape of WHIP, by whoever holds a token of a session whose agent hears and speaks, a far end that is somewhere else says so where it made its offer and its checks begin anew, one that hangs up there has left, and one whose call dropped comes back on another. A far end is told of the STUN and TURN servers the daemon's file names, with a name and a password of its own where a server shares a secret for that. `waveport client --webrtc` is such a far end, from the microphone or from a script, and in every test run the command and the transport's own client make whole spoken calls to a daemon, over datagrams and over a connection. A browser makes those calls too: the client for a page offers a spoken call over WebRTC, plays what the call carries, tells the session where in the call's audio it has played to, mutes what it holds of a response that is discarded, and makes the call over a WebSocket where none comes about. In every test run a headless Chrome on the daemon's page has a spoken call over WebRTC by datagrams, one that only a connection carries, one that drops and is come back to, and one that does not get through and goes over a WebSocket; a Firefox did the same when it was run by hand. A Chrome on a call found two faults in the transport that its own client had not: a call that only a connection carried died after five seconds, and a response stayed short of its end by what the browser's output holds. Safari is not measured, and every one of those calls is one machine talking to itself. The gateway for Pipecat's clients is there: the daemon answers what Pipecat's JavaScript client asks of a Pipecat server (`/start`, `/api/offer`), and on the call puts RTVI 2.3.0 into the client protocol and back, so that an application written for that client calls an agent here by being given the daemon's address. In every test run the stock client, as published, is on whole sessions with the daemon in a headless Chrome: a spoken call, a session that is started first, text, keys, a second call in the place of the first, and a bot that is told to leave; every night the same is run with the newest client there is. It found that a client which is not told that its bot left calls again, which the daemon now tells it, and that the client's transport, left to itself, fetches a program from its maker's servers before it makes an offer. An application that keeps Pipecat's client can give it a transport of ours in the place of its own (`sdks/pipecat-transport`): its calls are then made by the client for a page, so a call that drops is come back to, one that does not get through goes over a WebSocket, the session is told what was played, and a session can be left and returned to. RTVI is spoken to the application in the page, by the daemon's mapping in JavaScript, and the two mappings are held to one file of stories that the Rust one writes. In every test run the stock client is on seven sessions with the daemon on that transport, in a headless Chrome. Those runs found that the stand-in synthesiser gave a session nothing to greet with when the session before it was left early, and that a client which hangs up was answered that there is no such call, where it had said goodbye on the call first. Breaking the transport's rules one at a time found that both mappings, the daemon's and the page's, told what was heard too far along after a stretch of nothing but space. It also found that a client let go of while its user was being asked for the microphone kept the microphone, and that a call let go of while it was being made took the place of the next one. No application anybody wrote has been pointed at a daemon, and Pipecat's clients for phones are not tried.

Companion documents:

- [Architecture and technical spec](docs/architecture.md)
- [Ecosystem inventory and gap traceability](docs/ecosystem.md)

## Why waveport exists

Research into both projects in November 2026 found that Pipecat and LiveKit Agents now offer nearly the same features and tie on the only benchmarks that ran one agent on both. What each still lacks is structural, and the two lists barely overlap.

- **Pipecat** is Python-only and runs one OS process per session. Its queues are unbounded, and its dominant bug class in 2026 is ordering races between interruptions, turn detection, tool calls and context writes. It has no open-source dispatcher and no session resume, and its Flows do not work on speech-to-speech models.
- **LiveKit** has dispatch and SIP built in, but runs one heavy subprocess per room, binds a session to one participant, and supports WebRTC as its only media transport. Its best turn-detection and interruption models, noise cancellation, observability, simulations and channel connectors need LiveKit Cloud.

Waveport closes both lists with one design. Two Rust voice-agent projects already exist (flowcat and rustvani), and both follow Pipecat's frame-pipeline design. Waveport's differentiation is therefore not "Pipecat in Rust": it is a different session kernel, plus the fleet, durability and open-model layers neither incumbent offers in open source.

## Principles

Each principle answers a documented gap.

1. **Correct by construction.** A deterministic, I/O-free session kernel decides everything about turns, interruptions, tools and context. The incumbents' races become impossible states instead of bugs to patch.
2. **Sessions are tasks, not processes.** Thousands of sessions share a process, memory per session is bounded, and each model is loaded once.
3. **Durable by default.** Every session is journaled, so it can resume after a reconnect or a crash and migrate to another node during a drain.
4. **Open all the way down.** Turn detection, interruption classification and noise suppression run locally with open weights. The dashboard and the connectors are self-hosted.
5. **Any transport, any shape.** Voice, text-only, multi-party, cascaded, speech-to-speech and hybrid sessions are one model with no special cases.
6. **One core, every language.** Bindings wrap the same kernel, so no language trails another.
7. **A stable API.** Stability tiers, semver checks in CI and long deprecation windows from the first release.

## Scope decisions

| Decision | Choice | Reason |
|---|---|---|
| Repository | One Cargo workspace holding core, adapters, apps, SDKs, models and deployment files | The whole ecosystem is built and versioned together |
| Authoring surface | Rust API first; Python and TypeScript bindings and sandboxed WASM plugins later, all over the same core | Removes "Python-only" and "Node.js trails Python" by construction |
| Media | The runtime terminates media itself (WebRTC, SIP, WebSocket, MoQ) and can join LiveKit rooms; its own multi-node SFU comes last | The SFU is the largest single item and nothing else depends on it |
| Licence | Apache-2.0 for everything, including the console, connectors and model weights | The incumbents' gaps are mostly things they gate commercially |
| Schedule | Phases with exit criteria and relative sizes, no calendar dates | Dates depend on team size, which this document does not assume |

## Non-goals

- A hosted cloud service, a hosted inference gateway, or selling phone numbers. Waveport connects to any carrier and any model provider directly.
- Video over SIP.
- Client-side video effects such as background blur.
- Re-implementing every one of the 246 integrations Pipecat lists. Waveport ships native adapters for the main providers and a bridge that reuses existing Pipecat and LiveKit plugins out of process.

## How the roadmap is organised

- **Sizes** are relative: S, M, L, XL.
- **A phase is done** only when every exit criterion has been demonstrated, not when its code is merged.
- **Order.** Phases 0 to 3 are strictly sequential. Phases 4 to 7 are independent tracks once phase 3 is done and can run in parallel or be reordered. Phase 8 needs the agent API from phase 4. Phase 9 needs the WebRTC work from phase 2 and the fleet from phase 3. Phase 10 closes the 1.0 release.

```
0 Foundations
└─ 1 Kernel and first voice loop
   └─ 2 Real channels
      └─ 3 Fleet and durability
         ├─ 4 Agent layer ──────── 8 Polyglot and extensibility
         ├─ 5 Open intelligence
         ├─ 6 Native telephony
         ├─ 7 Console and evals
         └─ 9 Media plane
                                   10 Breadth and 1.0 (after all of the above)
```

## Phases

### Phase 0 — Foundations (S)

**Goal:** a repository where every quality gate exists before the first line of product code.

Build:

- Cargo workspace on edition 2024, toolchain pinned to Rust 1.100.0, minimum supported Rust version 1.98.
- Workspace lint tables, formatter and Clippy configuration, licence and advisory checks.
- `xtask arch-check`, which fails the build if a domain crate depends on an async runtime or an adapter, or if one adapter depends on another.
- CI on Linux (x86-64 and arm64), macOS and Windows: format, lint, test, docs, licence check, semver check, feature powerset.
- Skeletons of the simulation harness, the benchmark harness and the allocation-counting test helper.
- Release tooling, changelog convention and the three stability tiers (stable, preview, experimental).

Exit criteria:

- The empty workspace builds and tests on all three operating systems with every gate active.

Gaps closed: Windows as a second-class platform; API churn (the stability policy is in place from day one).

### Phase 1 — Kernel and first voice loop (L)

**Goal:** prove the kernel design on a real conversation, and retire the three largest risks before building anything on top.

Build, in this order:

1. **Density spike** (done; see [decision 0001](docs/decisions/0001-density-spike.md)). Synthetic sessions with real Opus, batched voice-activity detection and end-of-turn inference. It chose `ort` over `tract` and `mimalloc` over jemalloc, and replaced the estimate of 100 sessions per core with a measured planning figure of 60. The 1,000-session run it was meant to include needs a machine that can keep every core busy; it moves to the density gate at the end of this phase.
2. **Six kernel scenarios** as executable tests (done, and all six pass; in `crates/core/waveport-domain/tests/scenarios/`), written before any real adapter: the four Pipecat race classes, a hybrid front/back agent, and a three-party conversation with speaker attribution. A scenario that needs a kernel edit instead of a policy is a redesign signal.
3. `waveport-domain`: identities, events, commands, the session kernel and its policies (done: turn-taking, responses, the conversation, the lifecycle, tool calls with effect classes and gates, a second agent that answers a call or takes the floor, snapshots and recovery).
4. `waveport-media`: inbound and outbound audio paths, reorder buffer, pacer, playout ledger, G.711, frame pool (done, with Opus and a resampler among 8, 16, 24 and 48 kHz. Not yet: noise suppression, G.722, and the framing the voice-activity model wants, which comes with the compute plane).
5. `waveport-ports`: every port trait, the capability types and the session planner (done, with `waveport-adapter-kit`, which holds what adapters share: a stream helper, WebSocket and HTTP clients, server-sent events. Also done: `SessionControl`, the port an application drives running sessions through. Not yet: the speech-to-speech port, the bus, retrieval and dispatch, which later phases need).
6. `waveport-runtime`: shards, session actor, cascaded driver, compute plane with cross-session batching, supervision and shutdown (done, with the journal's barrier before a tool that has an effect, and a session that goes on from its journal after its process died. Snapshots came with the local journal: a session has its journal keep its state every 256 records or every minute. Not here: threads pinned to cores, which moved to the daemon of phase 2 ([decision 0003](docs/decisions/0003-shard-pinning.md)). The performance gates measured what pinning is worth: a twentieth to a fifth of what a session takes of its thread on a laptop whose cores are not alike, and runners whose cores are alike did as well with nothing pinned. How long a session runs at a time is measured and recorded by `cargo xtask perf` and not held by a gate, because left to the system on that laptop it says more about the machine than about the code. On the runners 3 runs in ten thousand were over the budget in eleven measurements of twelve, and 6 in the one on the slowest processor, and whether it is held there is decided with the ten nights of measurements that set the density gate again).
7. Local models: voice-activity detection and Smart Turn v3.2 end-of-turn detection, one instance shared by all sessions (done: Silero VAD v6.2.3 and Smart Turn v3.2 on ONNX Runtime, in `waveport-models-onnx`).
8. Provider adapters: speech-to-text for OpenAI, Deepgram and AssemblyAI; one LLM adapter for OpenAI-compatible APIs; text-to-speech for Cartesia and ElevenLabs (done: all six, and each held against its provider. Cartesia, Deepgram, AssemblyAI and ElevenLabs were written from the providers' documentation and first tried against them on 16 November 2026, which changed how ElevenLabs' character times and AssemblyAI's word times are read; a workflow runs every adapter's tests against its provider each night, for the providers whose keys the repository holds).
9. Local-audio and WebSocket transports (done: local audio, on the sound devices of the machine or with a caller who follows a script, and a transport whose far end connects over a WebSocket, with its client. Its first protocol, `waveport.ws.v0`, was for this machine and trusted networks; since phase 2 it speaks client protocol v1).
10. Tools with effect classes and gates (done: the kernel decides, the runtime runs them, and a registry holds them. The `waveport` command has the first two: one that tells the time, and one that ends the call once the agent has been heard saying goodbye).
11. A local journal with snapshots and crash resume (done: `waveport-store-journal`, one `redb` file with one commit for everything that is stored together, fencing, a session's state beside its records, and a resume token that is stored as its hash. It is tried on a disk that loses its power at a write a seed picks, 60 times in every test run and 20,000 times every night. `waveport calls` lists the calls that broke off and are kept. A call over the WebSocket transport is gone on with too, since the transport speaks the client protocol of phase 2: `waveport serve --resume`. Not yet: the move to `redb` 4.6.0, which mends a repair that can open a damaged file as an empty one and is taken once it is a week old).
12. Traces and metrics (done: `waveport-telemetry-otel` sends OpenTelemetry traces and metrics over HTTP, one trace for each turn, with no word of a call in them; `waveport --otlp` switches it on, and `--report` writes what a call came to as JSON. Tried against a stand-in for a collector, not yet against one that somebody runs. With it came the performance gates: `perf/targets.toml` holds the latency and memory figures that every test run checks on whole calls, a soak of a thousand calls and the share of a thread a session takes are run every night, and `cargo xtask perf record` and `perf check` keep the record of one machine in `perf/baselines`).

The `waveport` command puts these together (done: `waveport dev` at the microphone, `waveport run --script` for a call that follows a script, which every test run makes on four platforms against servers that stand in for the providers).

Exit criteria:

- A person can talk to an agent from a laptop.
- All ten kernel invariants hold across thousands of simulated interleavings with fault injection.
- A `kill -9` in the middle of a call is followed by a resumed session.
- Latency, memory and density baselines are recorded and enforced as CI gates.

Where the criteria stand on 28 November 2026: all four are shown, and phase 1 is done. The second and third are shown in every test run, and more widely every night. The fourth is shown, with what it found: every figure that phase 1 can measure is inside its target, the memory of a session that listens among them now that its target is restated at what its buffers cost ([decision 0002](docs/decisions/0002-idle-session-memory.md)); and the density gate of every night holds a ratio on a shared runner, while the numbers themselves are held on one machine, by hand. The first is shown by a script in every test run, and was shown by a person who talked to the agent at a microphone (`waveport dev`) by 28 November 2026.

Gaps closed: ordering races and shutdown hangs; no backpressure; one process per session and its memory growth; no shared model sessions.

### Phase 2 — Real channels (L)

**Goal:** the same agent reachable from a browser, a phone and a text client.

Build:

- WebRTC direct endpoint on `str0m` with HTTP signalling and an adaptive jitter buffer ([decision 0005](docs/decisions/0005-webrtc-endpoint.md): `str0m` with a crypto provider of our own, so that no C enters the tree; redundant audio where a browser offers it and Opus's own in both directions; ICE over TCP for networks that block UDP; and the jitter buffer is the reorder buffer of phase 1, given the redundancy. The transport is written, with a client of its own, and held to the rules of every transport over real sockets; where it went another way than the decision is at the end of that record. The daemon answers calls with it (`POST /v1/webrtc`, in the shape of WHIP, with `PATCH` for checks that begin anew and `DELETE` for a far end that hangs up), and tells a far end of the STUN and TURN servers its file names. A browser calls it: the JavaScript client makes its spoken calls over it, in Chrome in every test run and in Firefox by hand. Not yet: a wait for audio that is sent again, Safari, and a network between the two ends).
- Carrier media-stream transports: Twilio, Telnyx, Plivo, Vonage, Exotel, jambonz (done: the transport, one crate with a module for each carrier under one loop, and all six in it. A call of Twilio's is G.711 µ-law at 8 kHz both ways, and one of the others' 16-bit samples at 16 kHz, which the answer asks for; a stream of Telnyx's may say that what the caller says is G.711, Vonage and jambonz carry audio in messages of bytes, and Exotel takes it in pieces of 100 ms or more, which coarsens what is told of what was played. A mark where a response begins and one after every frame of it are what the carrier says back as it plays, so a session knows what the caller heard to within a frame; after a discard, at which the carrier says back every mark it throws away, none of those is believed. A request is checked as its carrier signs it: Twilio's against the account's token, Telnyx's against the account's Ed25519 key and the time it was signed, Plivo's against the token and a number used once, as its libraries sign, Vonage's as a JWT signed with its signature secret, jambonz's against its webhook secret, and Exotel's, which signs nothing, by the name and password it was given. Plivo takes the keys a session presses as a message; the others are sent them as tones. All of it is from the carriers' documentation, Twilio's as read on 17 November 2026 and the others' on 29 November, tested against a stand-in for a carrier that is part of the crate, and **not yet held against a carrier**. The daemon answers a call: `POST /v1/telephony/<carrier>/voice` takes the carrier's request, checks that it is signed for the account and the address the daemon is reached at, makes a session of the agent that answers calls, and returns the document that connects the call to `GET /v1/telephony/<carrier>/stream` with a ticket that is good once; the stream is let in by that ticket for the call it was made for, and the session runs on it. A call is answered once, since nothing in Twilio's signature says when it was made, and the session of a call waits for the call. Calls are placed too: `POST /v1/calls` asks a carrier's API to call a number, as each API's reference shows, and the agent that answers the carrier's calls is on it once it is answered; Exotel's is connected to its stream straight away. Keys are not pressed through the carriers' APIs, for the reasons the crate says, and are tones but on Plivo. Not yet: a call through a carrier, which needs an account and is left to the community, as CONTRIBUTING says).
- Client protocol v1 with an RTVI-compatible gateway, a JavaScript SDK and a playground ([decision 0006](docs/decisions/0006-rtvi-gateway.md): an application on Pipecat's JavaScript client connects by changing an address, and is held to that by the stock client in every test run. Done: the protocol itself and the bodies of the control API, in `waveport-protocol`, with fixtures that the clients in other languages are held to, the server's half of it over server-sent events, which the daemon speaks, and all of it over a WebSocket with audio, in the transport `waveport serve` and `waveport client` call each other over and the daemon takes its clients on, where a client that comes back is attached to the session it left; the SDK for JavaScript (`sdks/js`), which is ES modules with nothing to install and nothing to build, held to the same fixtures; and the playground, a page the daemon serves on this machine unless it is told otherwise. The SDK makes a spoken call over WebRTC and falls back to a WebSocket where none gets through. And the gateway: RTVI 2.3.0 as types in `waveport-protocol`, the mapping and Pipecat's routes in the daemon, and the stock client of Pipecat's on a page (`sdks/pipecat-stock`) that both are held against. And `sdks/pipecat-transport`, the transport for Pipecat's client over the daemon's own signalling, which gives such an application a call that resumes, another way when no call gets through, what was played, and a session it can leave and return to: it is held under the stock client in Node and in a headless Chrome, and its mapping to the daemon's by one file of stories).
- Text-only sessions over HTTP with server-sent events and over WebSocket (done: the session itself, which has a language model and its tools and nothing that hears or speaks, on the same kernel with nothing changed in it, and `waveport chat`, which is one at a terminal; over HTTP, where the daemon serves one as a stream of server-sent events and takes what is typed as requests; and over WebSocket, where a client that names no audio in its hello writes to the session on its line and is told of it there).
- Two speech-to-speech adapters with opposite capability profiles (OpenAI Realtime and Gemini Live) and the realtime driver ([decision 0007](docs/decisions/0007-speech-to-speech-port.md): a port of intents, measured against OpenAI and read against Gemini, for which there was no key. With it comes the part of phase 4's re-session that a call needs to outlive a provider's connection: Gemini ends one after about ten minutes).
- The first tier of provider adapters (listed in the ecosystem document).
- `waveportd`, the server daemon, with HTTP and gRPC APIs, and with the number of shards and the processors their threads are pinned to as settings ([decision 0003](docs/decisions/0003-shard-pinning.md)). Done: the daemon and its HTTP API, for sessions that are written to and followed, and for sessions on a line, whose far end is on a WebSocket (`GET /v1/client`) and speaks or writes. Its agents, where it listens, who may ask and where sessions are kept are a file. A control key lets an application ask everything, a client token lets one far end connect to one session once, and a resume token lets that far end come back. A daemon that is told to stop lets the answers under way end and tells whoever follows that it goes, on a stream and on a line, and the next one goes on with its sessions, which it lists as the ones that broke off: one that was on a line when its far end comes back on one. The number of shards is a setting, and so are the processors their threads are kept on, on Linux: every other thread of the daemon is kept off those, and nothing is kept anywhere unless the file says where. Not yet: the gRPC API.
- DTMF (done in the core: the kernel takes the keys a caller presses as turns of their own, and a session presses keys as its line takes them, by a message to the transport or as tones the audio path makes. The WebSocket transport takes the keys a client presses, and so does the carrier transport, on which a key the session presses leaves as a tone with Twilio, which takes none from a server. The WebRTC transport takes keys as events in the stream of the audio, and presses them so where its far end takes them. Not yet: the other carriers' streams, which take a key by a message of their own), provider failover, and a nightly conformance kit that tests each adapter's declared capabilities against the live API.

Added on 16 November 2026, when the plan for the phase was held against what the leading frameworks ship. Each can be struck without the others:

- Text sessions in the two protocols chat front ends speak: OpenAI's chat completions as a stream, and AG-UI 1.0.
- Speech recognisers that report turns (Deepgram Flux, and AssemblyAI's model for agents), with a provider's word on a turn taken as an estimate by the kernel's own decision.
- Replies begun before the turn is certain, and held until it is ([decision 0004](docs/decisions/0004-session-shapes.md)). Off unless an agent asks for it, and not on a speech-to-speech model, whose responses cannot be held.

What the kernel learns in this phase, and how sessions of other shapes are run, is in [decision 0004](docs/decisions/0004-session-shapes.md). Of the four things it learns, the first two are done. A line that drops is waited for, for 30 s unless a session is given another time, what was being said is cut off where it was heard, nothing is said into the gap, and whoever comes back is given the reply they did not get. A line that stays gone ends the session as abandoned. The WebSocket transport brings a line back: a client that comes back with its resume token is attached to the transport its session has. And the keys of a telephone are turns: keys that follow one another are one run, which ends on the hash, on a number of keys, or when none has followed for three seconds, as a session is set; it enters the conversation as keys and is answered once. A key stops the agent at once, and words and keys keep the order they came in. The journal has a new kind of record for it, its first, and a journal from before still opens.

The assembly of a session is out of the `waveport` command and in a library of its own, `waveport-assembly`. An agent is one definition, which the command makes from its command line and the daemon reads from a file, and the same agent hears and speaks over a line with audio and reads and writes over one without.

Exit criteria:

- One agent definition answers a browser call, a phone call through a carrier and a text-only chat.
- The conformance kit runs nightly against every shipped provider.
- Spoken-prefix accuracy is measured against client-side recordings on WebRTC and on one carrier.

Where the criteria stand on 20 November 2026: of the first, a text chat is shown, by the tests that run the daemon, and a browser call by a headless Chrome on the daemon's page in every test run, over WebRTC and over a WebSocket; a browser call by a person and a phone call through a carrier are not. Of the phone call there is everything but the carrier: the transport and the daemon's answer to a call, shown in every test run by one agent of one daemon that answers in writing, on a client's line and on a call that a stand-in for a carrier brings. Of the call over WebRTC there is the transport, held to the rules of every transport by a client of its own, and the daemon's answer to a call: in every test run a daemon is called over WebRTC by that client, by the `waveport` command and by a headless Chrome on the daemon's page, over datagrams and over a connection, and the call is spoken and answered. The other two are not shown yet. Three things they need are not in the repository's hands. Two criteria ask for a call through a real carrier, and the project has no account with one: the carrier transports are written from the carriers' documentation and held against simulators, and say so. **That call is left to the community** (decided on 29 November 2026): [CONTRIBUTING](CONTRIBUTING.md) says what a first call through Twilio, Telnyx or Plivo needs, what it is to find out and how to report it, and the two criteria stay open until somebody has made one. The nightly kit asks for keys for Anthropic and for Gemini among the repository's secrets, and the half of decision 0007 that is about Gemini waits for the same key.

Gaps closed: no non-WebRTC media transport; room-less text agents; self-hosted carrier connector.

### Phase 3 — Fleet and durability (L)

**Goal:** run many nodes without building your own dispatcher, and never lose a session to a deploy.

Build:

- Dispatcher: node registry, load reports, job offers, placement, dispatch rules.
- Leases with fencing, a shared journal, and live migration at the next turn boundary.
- Unlimited drain time.
- Access tokens with grants and revocation; quotas.
- Helm chart, Kubernetes operator and autoscaling signals based on session count.
- Webhooks and multi-region routing.

Exit criteria:

- Killing a node in the middle of a call is followed by the session continuing on another node.
- A rolling deploy drops no sessions.
- A session lasting several hours survives a drain.

Gaps closed: no open-source dispatcher; no Kubernetes path; no session resume; drain caps; token revocation.

### Phase 4 — Agent layer (L)

**Goal:** everything needed to write a production agent without leaving the framework.

Build:

- Flow engine that works on cascaded and speech-to-speech models.
- Prebuilt tasks: collect an email address, a postal address, DTMF digits, consent.
- Handoff in-process and across nodes; multi-agent bus; hybrid fast-front and slow-back agents.
- MCP client for tools and resources.
- Structured output; context summarisation with pinned and excluded messages.
- Knowledge retrieval and long-term memory.
- Text-to-speech cache; declarative agent files.
- Seamless re-session for speech-to-speech providers with a session time limit (the part a call needs to outlive a provider's connection is in phase 2, with the realtime driver; what is left here is a change of provider or of settings in the middle of a call).

Exit criteria:

- One flow definition runs unchanged on a cascaded pipeline and on two speech-to-speech models.
- An agent hands a live call to an agent on another node.

Gaps closed: Flows on speech-to-speech; cross-process handoff; built-in retrieval and memory; text-to-speech caching.

### Phase 5 — Open intelligence (XL)

**Goal:** the conversational models the incumbents keep hosted, released with open weights and running offline.

Build:

- An interruption classifier that separates a real barge-in from a backchannel such as "mm-hmm".
- Neural noise suppression.
- End-of-turn detection for 8 kHz telephony audio and for more languages.
- Multi-party floor control with speaker attribution and addressee detection.
- Training code, test sets and a public benchmark for turn-taking.

Exit criteria:

- The open-weights interruption model beats a voice-activity-only baseline on a published test set.
- A three-person conversation is attributed correctly end to end.
- Every model runs with no network access.

Gaps closed: Cloud-only adaptive interruption; no open noise cancellation; multi-party conversation; turn-model language coverage and licence.

This phase is research. It needs labelled audio and training compute, and its exit criteria can slip without blocking other phases, because the ports it fills exist from phase 1.

### Phase 6 — Native telephony (XL)

**Goal:** a SIP endpoint that carriers and PBXs accept without a bridge product in between.

Build:

- SIP server and client roles on `rsipstack`, with call control, RTP sessions and RFC 4733 DTMF written in-repo.
- REGISTER, cold transfer (REFER), warm transfer, hold, early media, SIPREC.
- Answering-machine and voicemail detection; IVR navigation.
- Outbound dialler.
- Asterisk AudioSocket transport; WhatsApp calling connector.

Exit criteria:

- An interop matrix passes against major carriers and open-source PBXs (Asterisk, FreeSWITCH, Kamailio).
- A SIP load test meets the density target.

Gaps closed: native SIP; SIP REGISTER and SIPREC; transport-agnostic call transfer; self-hosted WhatsApp connector.

### Phase 7 — Console and evals (L)

**Goal:** see and test everything on your own servers.

Build:

- Console web application: sessions, transcripts, traces, recordings, latency waterfall, fleet view.
- Replay debugger driven by the session journal.
- Simulated callers, LLM judges and a load generator.
- PII redaction; recordings to object storage; analytics export.

Exit criteria:

- Every session is inspectable self-hosted, with whatever retention the operator chooses.
- An evaluation suite runs simulated calls in CI.

Gaps closed: no self-hosted dashboard; Cloud-only insights and simulations.

### Phase 8 — Polyglot and extensibility (L)

**Goal:** write agents in Python or TypeScript with exactly the features of the Rust API.

Build:

- Python and Node.js bindings.
- Sandboxed WASM plugins on the component model.
- An out-of-process adapter protocol with a Python bridge that hosts existing Pipecat and LiveKit plugins.
- Visual flow builder.
- Migration guides from Pipecat and from LiveKit Agents.

Exit criteria:

- One agent written in Rust, Python and TypeScript passes the same conformance suite.

Gaps closed: non-Python runtime; Node.js parity; a flow builder fit for production.

The adapter protocol and Python bridge can be pulled forward into phase 2 if provider breadth becomes the bottleneck.

### Phase 9 — Media plane (XL)

**Goal:** rooms that span nodes, without a commercial mesh.

Build:

- Rooms and a multi-node SFU, audio first and then video forwarding.
- Recording and streaming out, including plain HTTP upload to on-premise storage.
- Ingest from RTMP, WHIP and RTSP.
- Avatars and vision input.
- Persistent rooms and per-room webhooks.

Exit criteria:

- One self-hosted room spans two or more nodes.
- Recording and ingest work end to end.

Gaps closed: single-node rooms; persistent rooms; outstanding recording and ingest requests.

### Phase 10 — Breadth and 1.0 (L)

**Goal:** a release people can pin for years.

Build:

- Swift, Kotlin, React Native, Flutter and embedded C client SDKs, generated from one Rust client core.
- API client libraries generated from the protocol definitions, including .NET, Go and Java.
- SSO, role-based access control, audit log.
- Air-gapped installation.
- API freeze and a long-term-support policy.

Exit criteria:

- Version 1.0 is released with a written stability guarantee.

Gaps closed: mobile SDK parity; enterprise controls; missing server SDK languages.

## Risk register

| Risk | Why it matters | Mitigation |
|---|---|---|
| The kernel becomes a monolith users cannot extend | There is no "drop in a processor" escape hatch | Six scenarios in phase 1; extension through pure policies |
| Density rests on estimates; a shared process has a wide blast radius | One native-code fault could end hundreds of calls | Phase 1 spike; crash resume from the first milestone; per-session panic isolation; 2,000-session cap per process |
| Providers behave differently from their declared capabilities | Realtime APIs change often and ignore updates silently | Two opposite speech-to-speech adapters in phase 2; nightly conformance kit |
| Dependency churn (`str0m`, `rsipstack`, `ort`) | Each has one maintainer or company and breaks API often | Exact version pins; each sits behind a port with a named fallback |
| The roadmap is large | Phases 5, 6 and 9 are each XL | Phases 4 to 7 are independent, so effort can go where demand is; phase 9 can be deferred indefinitely because waveport interoperates with LiveKit rooms |
| Gap lists age fast | Both incumbents closed most older gaps during 2026 | Re-check the gap tables in the ecosystem document at the start of every phase |

## Changing this roadmap

Phase order and scope change only together with the affected exit criteria. A change that drops a gap from the traceability tables in the [ecosystem document](docs/ecosystem.md) must move it to the non-goals list with a reason.
