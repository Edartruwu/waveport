# Waveport client for JavaScript

A client of a Waveport session for a page in a browser. It speaks [client protocol v1](../../docs/architecture.md#86-the-client-protocol) to `waveportd` or to anything else that serves the protocol, on a call over WebRTC where one gets through and over a WebSocket where none does, and it has a voice: what the agent says is played, what the microphone hears is sent, and the session is told what was played, by the sample.

It is ES modules that a browser runs as they are written. Nothing is bundled and nothing is installed for it to run, so a daemon serves it as part of itself, beside the [playground](#the-playground). Its types are in its comments and are checked by the TypeScript compiler.

**Status: experimental.** It is not published to a registry yet (`"private": true`): serve the files of `src/` together, or import them from a checkout. A spoken call is made over WebRTC, and over a WebSocket where that does not get through; a call in writing is on a WebSocket.

## A call

```js
import { call } from "./src/index.js";

button.addEventListener("click", async () => {
  // The page's own server makes the session and gives the page its token.
  const token = () => fetch("/session", { method: "POST" }).then((made) => made.text());
  const { client, voice } = await call("https://agents.example", { token, voice: true });

  client.on("view", (view) => render(view.state.items));
  client.on("closed", ({ reason }) => console.log("over:", reason));
});
```

`call` is called from a click or a key when it is to speak, because a browser plays no sound for a page its user has not touched. Left without `voice`, the call is one in writing: `client.text("What time is it?")`.

A spoken call does things in an order that matters, and `call` keeps to it:

1. It asks for the microphone, and has what plays ready (`CallVoice.open`, or `Voice.format` and `Voice.open` for a WebSocket).
2. Only then does it ask for the token, when `token` is a function. A client token is good for a minute, and a person can take longer than that to allow a microphone.
3. It connects (`Client.connect`), and puts the voice on the line the moment it is welcomed (`voice.attach`). An agent that greets speaks as soon as its far end is on the line. A voice that was not there for it would not play the greeting and would not say that it had, and the session would have it on record as never heard.

Whoever uses `Client` and a voice by themselves keeps to the same order.

### Over WebRTC, and over a WebSocket where that does not get through

A spoken call is offered to the server as a call over WebRTC first, where the browser makes such calls and the server is named by where it is (`https://agents.example`, and not the address of its line for clients). The server answers the offer or turns it away, and a call that was answered has five seconds to be there (`callWithinMs`).

When no call comes about, the same call is made over a WebSocket: the server takes no calls, or neither datagrams nor a connection get through to it from where the page is. The microphone that was asked for goes to the voice of the WebSocket, and the token is the one the call was offered with: an offer does not use a token up, and nothing was said on a call that was not made. `client.over` says which it came to, `"webrtc"` or `"websocket"`.

`over: "webrtc"` or `over: "websocket"` in the options of `call` says which it is to be, and nothing else is tried. A call that was asked for over WebRTC and cannot be made throws `Unreached`, with what the server answered (`status`, `code`) if it answered. Left to itself, `call` goes over a WebSocket whatever kept the call from being made: a server that turned the offer away for who made it turns the hello away too, and that is what `call` then throws.

A client that is on a call comes back on a call when its call drops, and one on a WebSocket on a WebSocket: a session stays on the kind of line it was started on. **A client whose call drops does not go over to a WebSocket**: if no call can be made again in the time its session waits for it, the client is closed as gone.

**Firefox makes no call to `127.0.0.1`.** It pairs none of its own addresses with one that only the machine itself reaches, so a page in Firefox that calls a daemon on the same machine waits out the five seconds and is on a WebSocket. A daemon that is told an address of the machine on its network (`[webrtc] udp = "192.0.2.7:7071"`, or `reached_at`) is called by Firefox from the same machine too. Chrome calls either.

### Where the token comes from

A session is made by whoever holds a control key of the daemon: the application's server, with `POST /v1/sessions`. The answer holds a client token (`wpc1_…`), which names its session, connects to it once, and is good for a minute. That is what a page is given. A control key is never given to a page.

A token is said in the first message on the connection, and never in an address: `lineOf` refuses an address with a `?` or a name and password in it.

## The client

```js
import { Client } from "./src/client.js";

const client = await Client.connect("https://agents.example", { token, features: ["said", "hearing"] });
```

| | |
|---|---|
| `client.text(written)`, `client.dtmf(keys)` | Says something to the agent. Kept while the line is away, 32 at most, and sent when it is back |
| `client.interrupt()` | Stops the agent. The session goes on |
| `client.bye()` | Ends the session |
| `client.detach()` | Lets go of the line and does not come back. The session waits, and `client.resume`, read before, is what another `Client.connect(address, { resume })` comes back to it with, from this page or the next |
| `client.reconnect()` | Lets go of the connection and comes back on another, for a page that knows its network changed before the connection does |
| `client.hears(track)` | What a call carries of this end from here on: the track of another microphone, or nothing. A voice calls it (`voice.hears`), and a page that has no voice may |
| `client.view` | What the session has come to, as far as the client was told: `view.state.items` is the conversation, `view.state.speech` what the agent is saying and how much of it was heard |
| `client.status` | `open`, `away` while the client comes back, `closed` |
| `client.on(type, listener)` | Listens, and returns what stops listening |

| Event | Told |
|---|---|
| `fact`, `view` | A fact the client did not have, and the view once it holds it |
| `told` | News that is not kept: what the agent says as it writes it (`said`), what is being heard (`hearing`), who speaks, what the agent does |
| `mark`, `audio`, `clear` | The audio of the agent, in runs. `Voice` listens to these |
| `away`, `back` | The line dropped and the client is coming back, and it is on the line again |
| `closed` | The client's part is over: `ended`, `left` when the page let go of the line, `gone` when the client could not come back in time or had nothing to come back with, `refused`, `replaced` when another client took its place |
| `error` | The server could not take something. The connection goes on |
| `message` | Everything the server says that is not audio |

**A line that drops.** The client comes back by itself, with the resume token of its welcome: at once, then after a quarter of a second, a half, one and two, each a fifth more or less so that the clients of one server do not all return together, for as long as the welcome says the session waits (`grace_ms`). It says the number of the last fact it was sent, and is sent the ones after it, or what the session has come to if it was away for more than the session holds. A server that is stopping says `going_away`, and the client comes back to the one that is started after it. A server that is `busy` is tried again. Anything else that is refused is final.

**What is refused before it is sent.** A token of the wrong kind, text longer than a message holds, keys that are no keys: the writers of `protocol.js` throw a `RangeError` for what a server would refuse.

`protocol.js` can be used by itself, by a client that is not this one: `read` and `write`, the writers, and `View`, which applies messages as the Rust `View` does. Both are held to the same fixtures (`crates/core/waveport-protocol/tests/fixtures/client-v1/`).

## The voice of a call over WebRTC

```js
import { CallVoice } from "./src/webrtc.js";

const voice = await CallVoice.open();          // asks for the microphone
const client = await Client.connect(address, { token, over: "webrtc", microphone: voice.track });
voice.attach(client);                          // at once
voice.muted = true;                            // silence is sent in place of the microphone
voice.stop();                                  // the client goes on
```

The browser carries the audio of a call both ways and plays what arrives, so there is nothing to code, to decode or to count here. `CallVoice` is what a browser does not do by itself:

- **Saying what was played.** A browser knows nothing of responses. It can say which part of the call's audio it gave to be played last (`getSynchronizationSources`), and the voice says that to the session fifty times a second while it changes, as a place in the stream (`played_rtp`), with how long the output takes to sound it where the browser says so. The server knows which response is where in the stream. A browser that cannot say which part says how much has come out of its buffer, ten times a second, and one that can say neither says nothing: its session then works out what was played from the pace of what it sent.
- **The end of a response.** One browser stops 40 to 60 ms short of what it was sent last in what it says, though it played all of it. A response that was sent whole (`mark` with `end`) is taken as played to its end when the browser has stood within a tenth of a second of its end for 120 ms.
- **Discarding.** Nothing empties the buffer a browser holds of a call. When the session says that the rest of a response is not to be heard (`clear`), the voice mutes what the browser plays until the browser is at a response that is to be heard, or has played nothing new for a quarter of a second, and says nothing of what was muted as played. A browser that cannot say where it is is muted for four tenths of a second.
- **A call that drops.** What the browser held of it is not played. The voice plays the call the client comes back on.

`voice.silenced` says whether what the browser plays is being kept from being heard, and `voice.settings` what the microphone was given, as for `Voice`.

### Another microphone, or none

```js
const voice = await CallVoice.open({ microphone: null });   // the browser is asked for nothing
// ... the call is made, and hears and sends nothing of this end ...
const chosen = await navigator.mediaDevices.getUserMedia({ audio: { deviceId: { exact: id } } });
await voice.hears(chosen);                                  // the call sends it from here on
await voice.hears(null);                                    // and nothing again
```

`voice.hears(stream)` gives a voice another microphone in the place of the one it has, as a page does whose user chose another, and `voice.hears(null)` takes it away. Both kinds of voice have it, and `call` passes `microphone: null` to whichever the call comes to.

- The call sends the new one at once, with nothing agreed anew, and **the calls the client comes back on are made with it**.
- A voice that is muted stays muted.
- The one before is let go of if it was the voice's: one the voice asked the browser for, or one it was given as its own (`owned`, which `hears` takes as its second argument and takes for `true`). One the page gave and kept is the page's to stop.
- A call that does not take the track changes nothing, and `hears` says why.

### A page that plays the call itself

A voice plays what the agent says. A page that wants to play it itself, to show the sound as it plays or to choose what it is played on, is given the audio instead:

| Voice | Asked with | The page is given |
|---|---|---|
| `CallVoice` | `element`: an element of the page's, or anything that has `srcObject`, `muted`, `autoplay` and `play()` | A stream with the track of the call as `srcObject`, again for each call the client comes back on, and `muted` while a response that was discarded is still coming out of the browser |
| `Voice` | `output: "stream"` | `voice.output`, a stream that nothing else plays |

What stands in for an element has to keep the call from being heard while it is `muted`: by not playing it, or by switching the track off (`track.enabled`). A voice of a WebSocket discards by itself, and what it says was played is what it gave to the stream: **whatever plays the stream takes a while of its own over it, and what the session takes for heard is early by that much.**

## The voice of a WebSocket

```js
import { Voice } from "./src/audio.js";

const format = await Voice.format();           // { codec: "opus", rate: 48000 }, or pcm16
const voice = await Voice.open(format);        // asks for the microphone
const client = await Client.connect(address, { token, audio: format });
voice.attach(client);                          // at once
voice.muted = true;                            // silence is sent in place of the microphone
voice.stop();                                  // the client goes on
```

- **How audio is written.** As Opus at 48 kHz where the browser codes and decodes Opus itself (WebCodecs), and as plain samples of 16 bits otherwise. A browser's Opus decoder gives 48 kHz whatever it is asked, so Opus is at that rate or not used.
- **What was played.** Audio is played on the audio thread (`worklet.js`), which counts each sample as heard once the output has had the time to sound it: the longest of what the browser says that time is. It says what was played of a run a few times a second, ten at 48 kHz, and when the run has been played to its end, and the client tells the session. That is how the session knows what its far end heard when it is interrupted. When the session discards a run (`clear`), nothing more of it is played, and what had been given to the output by then is said at once.
- **The microphone** is sent 20 ms at a time, silence too: the session hears at the pace it is sent.
- **Echo.** The microphone is asked for with the echo of what is played taken out of it (`echoCancellation: true`), which leaves how much is taken out to the browser. `voice.settings` says what the browser gave. `constraints` in the options of `Voice.open` asks for something else, and `microphone` gives a stream in place of the browser's, or none (`null`). [`voice.hears`](#another-microphone-or-none) gives it another while it is on the line.
- **A voice with no microphone sends nothing**, where one that is muted sends silence: its session hears nobody.

`worklet.js` is loaded by its address, beside `audio.js`. A bundler does not carry it along: an application that is bundled serves the file (the package exports it as `@waveport/client/worklet.js`) and says where it is, with `Voice.open(format, { worklet })` or as `voice: { worklet }` in the options of `call`.

### Browsers

| Browser | Tested here | A call over WebRTC | Opus through WebCodecs, on a WebSocket |
|---|---|---|---|
| Chrome 157 on Linux, headless | In every test run, the ten steps below | Over datagrams and over a connection alone. It says where it is in the stream to the packet, and how long its output takes | Yes |
| Firefox 158 on Linux, headless | By hand on 20 November 2026 (`--firefox`), the same ten steps, all passing | Over datagrams and over a connection alone, to an address that is not `127.0.0.1`. It says where it is in the stream and stops short of the end, which the voice allows for; it does not say how long its output takes, which is then taken as nothing | Yes |
| Safari | **Not tested: there is none on Linux** | Not known. It is the browser the count of what came out of the buffer is for, by its documentation | In its documentation from version 26. Plain samples before |

The ten steps: a spoken call over a WebSocket as Opus and as plain samples, a session in writing, one whose line drops, a spoken call over WebRTC by datagrams, one that only a connection carries, one that drops and is come back to, one that does not get through and is made over a WebSocket, and a call over each that begins with no microphone and is given one once the agent has greeted. Every step is one machine talking to itself: no network was lost, slow or in the way. **No step changes one microphone for another**: a machine that runs these has one stand-in for a microphone, so that is held with a browser stood in for (`test/callvoice.test.js`, `test/voice.test.js`), and so is a page that plays the call itself.

The row that is not tested is a reading of the browser's documentation on 17 November 2026. A browser that cannot do what its row says falls back by itself: to a WebSocket where it makes no call, and to plain samples where it codes no Opus, which every browser with an audio worklet plays.

## The playground

`waveportd` serves a page at `/playground/` that makes a session of one of its agents and talks or writes to it, with this client. It is served by a daemon that listens on this machine alone, unless its configuration says otherwise (`playground = true` or `false`).

```sh
cargo xtask fetch-assets
cargo run -p waveportd --example stand_in -- --listen 127.0.0.1:8080
# then open http://127.0.0.1:8080/playground/
```

That is a daemon whose agent has stand-ins for its providers, and needs no key: every session greets, hears "What time is it right now?" whatever is said, answers with a tone for a voice, and ends. A daemon with real providers serves the same page for its own agents.

Where the daemon has a control key, the page asks for it and sends it to the daemon it came from and nowhere else. It is a page for whoever runs the daemon. An application's own page is given a client token by its server, as above.

`?mic=raw` in the page's address asks for the microphone as it is, without the browser's echo cancellation, noise suppression and gain: for someone with headphones on. `?over=webrtc` and `?over=websocket` say what a spoken call is made over, where the page would otherwise try the first and go over the second, and `?within=1500` how many milliseconds a call over WebRTC is given to be there. `?listen=first` begins a spoken call with no microphone: the agent is heard, "Mute" is pressed, and pressing it is what asks for the microphone and gives it to the call. The page says under "Line" what its call came to.

The page and the client are read into the daemon when it is built. A change to either is seen after the daemon is built again.

## Working on it

Node 24 or later, which brings an npm that keeps a version out until it is a week old (`.npmrc`). Nothing is installed to run the client. What is installed is to check it: the TypeScript compiler and the types of Node, each at one version, locked.

```sh
npm ci
npm run check      # the types the comments give
npm test           # the tests that need no browser
cargo build -p waveportd --example stand_in
node test/browser/run.js --daemon ../../target/debug/examples/stand_in
node test/browser/run.js --daemon ../../target/debug/examples/stand_in --firefox /usr/bin/firefox
```

`cargo xtask ci --only js` runs all of it but the last line, as CI does. The last is for whoever has a Firefox: it is started with a profile of its own under `target/tmp`, hears a recording and plays to nothing, and takes nothing from a Firefox that is open on the same machine.

| Tests | What they hold |
|---|---|
| `test/protocol.test.js` | Every message of the Rust fixtures is read and written as it stands, what is unknown is tolerated as the protocol says, and a view is what the facts add up to |
| `test/client.test.js` | The connection, with a server that is the test: the hello, what is told, coming back and when not to |
| `test/worklet.test.js` | What is played and what is said to have been played, sample by sample |
| `test/voice.test.js` | The voice, with a browser's sound stood in for: that it is ready before the client connects and on the line as it is welcomed, what it tells the audio thread, what it sends |
| `test/webrtc.test.js` | A call, with a browser's calls and a daemon stood in for: where offers are taken, the offer and what is made of its answer, the servers a far end is told of, a call that does not come about and what is let go of then, coming back on another call, and hanging up |
| `test/playing.test.js` | Where a call is in what it plays, from what a browser says: what is said to the session, the end of a response, and what is muted and not said when a response is discarded |
| `test/callvoice.test.js` | The voice of a call, with a browser's sound stood in for: what it plays, what it asks the browser and how often, what it says of it, and a call that drops |
| `test/browser/run.js` | A headless Chrome on the playground of the stand-in daemon, driven over the pipe Chrome offers, with nothing installed to drive it. It is given a recording for a microphone and plays to nothing: no sound is made and no microphone is opened. For a call over WebRTC it takes the ways the call is not to go out of the answer before the browser reads it: every way but a connection, or every way, and it keeps what the page asks the daemon about its calls. `--firefox` runs the same in a Firefox, over WebDriver BiDi |

A rule of the repository holds every `package.json` under `sdks/` to this: Apache-2.0, nothing to run with, the two tools to check with at exact versions, a lock file whose every entry has its hash, and an `.npmrc` that installs nothing younger than seven days and runs nothing as it installs (`xtask/src/js.rs`).
