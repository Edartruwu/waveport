# A transport for Pipecat's client, over the daemon's own signalling

An application written for Pipecat's JavaScript client already talks to a `waveportd` with the transport it has: the daemon answers what `SmallWebRTCTransport` asks and speaks RTVI on its call ([decision 0006](../../docs/decisions/0006-rtvi-gateway.md), and `sdks/pipecat-stock`, which holds that in a browser). Nothing here is needed for that.

This package is for an application that wants what that way does not have. It is a `Transport` for `@pipecat-ai/client-js` whose calls are made by the client of this repository (`@waveport/client`, `sdks/js`), on the daemon's own protocol:

- **A call that comes back.** A line that drops leaves the session waiting. The client comes back to it by itself, on a new call, and is told what it missed and nothing twice. The application stays connected and ready throughout: all it is told of is the track of the new call.
- **Another way where no call gets through.** Where neither datagrams nor a connection reach the daemon, the call is made over a WebSocket, with the same token.
- **What was played is said as it is played.** The session is told where the browser is in what it plays, so what an agent takes for heard when it is interrupted is what was heard, and not a guess from the clock.
- **A session that is left and returned to.** A client that was made to keep its session disconnects without ending it, and another comes back to it later, from another page if need be.

**Status: experimental.** It is not published to a registry (`"private": true`), and takes `@waveport/client` from where that is in this repository.

## An application

```js
import { PipecatClient } from "@pipecat-ai/client-js";
import { WaveportTransport } from "@waveport/pipecat-transport";

const client = new PipecatClient({
  transport: new WaveportTransport(),
  enableMic: true,
  callbacks: {
    // What the agent says is the application's to play, as with
    // Pipecat's own transports.
    onTrackStarted(track, participant) {
      if (!participant?.local) {
        document.querySelector("audio").srcObject = new MediaStream([track]);
      }
    },
  },
});

// The page's server makes the session and answers `{ url, token }`.
await client.startBotAndConnect({ endpoint: "/session" });
```

Everything else is Pipecat's client as an application knows it: `sendText`, `sendDTMF`, `disconnectBot`, `enableMic`, `updateMic`, the callbacks. What the client is told is RTVI 2.3.0 as decision 0006 lists it, message for message what the daemon's gateway tells the stock transport.

### What a client connects with

`connect(params)` takes them, or the address `startBotAndConnect` posts to answers them.

| | |
|---|---|
| `token`, or `client_token` | The client token of the session. The daemon's `POST /v1/sessions` answers `client_token`, so its answer can be passed on as it is |
| `url` | Where the daemon is. Left out, it is what the transport was made with, or else where the session was started |
| `resume` | Where a client was that comes back to a session it left (`transport.resume`), in place of a token |

A session is made by the page's server, which holds the daemon's control key: a page never does. On one machine, where a daemon without a key answers whoever is on it, a page can post to the daemon itself: `startBotAndConnect({ endpoint: "http://127.0.0.1:8080/v1/sessions", requestData: { agent: "desk" } })`.

### What the transport is made with

| | |
|---|---|
| `url` | Where the daemon is, where what a client connects with does not say |
| `over` | `"webrtc"` or `"websocket"`. Left out, a call is made over WebRTC where one gets through, and over a WebSocket otherwise |
| `keepsSession` | The session goes on when the client disconnects, and `transport.resume` is what another client connects with to come back to it. Left out, a client that disconnects ends its session |
| `constraints` | What is asked of the microphone, beyond one channel with the echo, the noise and the level seen to |
| `worklet` | Where `worklet.js` of `@waveport/client` is served (below) |
| `client` | What the client of the session is made with: how long it tries to come back (`patienceMs`), how long a call may take before the other way is tried (`callWithinMs`) |

The transport has what the client of the session has, for an application that wants it: `transport.client` (that client: its events, `reconnect()`), `transport.over` (what the call is made over), `transport.resume`, and `transport.interrupt()`, which stops the agent where it is in what it says. An application that leaves its line by that client (`transport.client.detach()`) is disconnected as if it had called `disconnect()`, and its session goes on.

### A call over a WebSocket needs one file served

A call over WebRTC is played by the browser. A call over a WebSocket is played and heard on the audio thread, by `worklet.js` of `@waveport/client`, which a browser fetches by its address and no bundler carries along. An application that may fall back serves that file (`node_modules/@waveport/client/src/worklet.js`, exported as `@waveport/client/worklet.js`) and says where: `new WaveportTransport({ worklet: "/audio/worklet.js" })`. Left out, it is asked for beside the script the client is in, and a call that falls back fails where it is not there.

## What is this transport's, and not Pipecat's

- **RTVI is spoken in the page.** The daemon speaks its own protocol to this transport, and `src/gateway.js` is the daemon's mapping (`apps/waveportd/src/rtvi.rs`) in JavaScript: `bot-ready` names this package as the library that answered. The two are held to one file of stories (below), so an application is told the same whichever transport it has.
- **A lost call is not the end.** The stock transport tells its client that the call failed, and the client makes another, up to three times. Here the client of the session comes back, for as long as `client.patienceMs` says, and the application is told nothing of it but the tracks. When it cannot come back, the session is gone, or another client has taken its place, the application is told an error that is fatal, and Pipecat's client disconnects. Only a session that says it is over is told as a bot that left.
- **A client that leaves ends its session**, as `disconnect()` does with any transport, unless the transport was made with `keepsSession`.
- **Sound only.** `enableCam(true)` and `enableScreenShare(true)` are answered as unsupported (`onUnsupportedFeature`), and `mediaSupport` says so beforehand.
- **A microphone that cannot be had is told and not thrown** (`onDeviceError`, with the kind Pipecat's client names: permissions, not found, in use, constraints). The call is made all the same, and listens: `enableMic(true)` asks again. `isMicEnabled` says whether the microphone is heard, so it is false for a client that is to be heard and was given none. A microphone the call does not take is let go of, and the call goes on with what it had.
- **The microphone is let go of with the call.** A client that disconnects gives its microphone back, so the browser shows none in use, and one that connects again asks for it again. The browser is asked once, however many parts of the application ask while its user answers, and a client that is let go of meanwhile makes no call. A microphone that is chosen while the call is being made is given to the call once it is made. One that is not to be heard is not heard on the call, whatever it is changed for, and the application is told of its track once as it is heard and once as it stops.
- **The loudspeaker is the application's.** The application plays the track on an element of its own, so `updateSpeaker` only records the choice and tells it (`onSpeakerUpdated`): `setSinkId` on that element is what changes it.
- **What the gateway refuses is refused here by the same words**: what decision 0006 lists as answered with `error-response` is answered so by `src/gateway.js`, in the page, without the daemon being asked.

## Working on it

```sh
cd sdks/pipecat-transport
npm ci
npm run check
npm test
cargo xtask fetch-assets
cargo build --locked -p waveportd --example stand_in
node test/browser/run.js --daemon ../../target/debug/examples/stand_in
```

`cargo xtask ci --only js` runs all of it, after the tests of the client it is built on, as CI does. `--notes` prints what the page wrote to its console, and `--only <words>` runs the steps whose names have the words in them.

| Tests | What they hold |
|---|---|
| `test/gateway.test.js` | The mapping, against `apps/waveportd/tests/fixtures/gateway/stories.jsonl`: every step of every story there, as objects and as text. The Rust mapping writes that file and is held to it (`cargo nextest run -p waveportd -E 'test(the_stories_of_a_call)'`, and `WAVEPORT_BLESS=1` to write it again), so neither mapping moves without the other |
| `test/transport.test.js` | The transport under Pipecat's client as it is published, with the client of the session on a line that is the test and a browser's devices stood in for: what is connected with, what the application is told and in what order, a line that drops, a session that is gone, devices and their failures, leaving and returning |
| `test/browser/run.js` | A headless Chrome with Pipecat's client on this transport, on a page served from another address than the daemon's, against the stand-in daemon. No sound is made, no microphone is opened and no name leads beyond the machine |

The steps in the browser:

| Step | What the client does | What is held |
|---|---|---|
| A call that is spoken | `startBotAndConnect` at the daemon's `POST /v1/sessions`, with a microphone | The call is over WebRTC. The client is ready in RTVI 2.3.0, is greeted and hears it, is told the question as it is recognised and the answer to the last word heard, and that its bot left. The page said where it had played to as it played, one microphone was asked for, and nothing went over a WebSocket |
| A call that drops | `connect({ url, token })`, then the call is dropped as the client sees it | The client of the session comes back on another call to the same session. The application is told the track that is over and the one that is new, nothing the agent said before, and is not connected or ready a second time. What it then writes is answered, and told back by the id of what it sent |
| A call that does not get through | `startBotAndConnect` with every way to the daemon's call taken out of the answer | The call is made over a WebSocket with the token the daemon gave, the application has the agent's voice as a track all the same, the daemon is told that nobody comes for the call it had set up, and the one microphone went from one way to the other |
| Keys that are pressed | `connect({ url, client_token })`, then `sendDTMF("12#")` | The session takes a turn of keys, and nothing is told of them as of something said |
| A bot that is told to leave, and a client that leaves | `disconnectBot()`, then on another call `disconnect()` | The first is told that its bot left and the second is not, both sessions are over, no call is made again, and the goodbye that is said twice is answered both times |
| A client that listens first | `enableMic: false`, then `enableMic(true)` once greeted | No microphone is asked for until then, the question is heard on the call there was, and nothing is agreed anew |
| A client that leaves its session, and one that returns | `keepsSession`, `disconnect()`, then another client with `connect({ url, resume })` | The session goes on with nobody on it, the second client is on it and is told nothing again, and is answered there |

**What is not held in a browser:** an interruption, which the daemon's own tests hold with a client that writes while it is answered; a network that fails for longer than a moment, which `test/transport.test.js` holds with a line that is the test; Firefox and Safari, on which this transport has not been run. Firefox makes no call to `127.0.0.1`, so a run there is by hand, as for the client it is built on (`sdks/js/README.md`).

## What it is installed with

It runs on `@waveport/client`, from its folder here and no registry, and beside `@pipecat-ai/client-js`, which whoever uses it has: from the version it is checked with on. It is installed with that version of the client, the compiler and the types of Node to check it with, and the bundler its browser test makes a page with. Each is pinned to one version, locked with what it hashes to, installed with no script of its own run, and none younger than a week (`.npmrc`). What they bring with them is listed by name in `xtask/src/js.rs`, and a test there fails when the list and the lock file differ.

Every night the `scheduled` workflow checks, tests and runs this transport with the newest client of Pipecat's that is a week old: what a transport has to be is the client's to say, and that run says when it has said otherwise.
