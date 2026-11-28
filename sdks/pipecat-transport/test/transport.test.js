// @ts-check
// The transport with Pipecat's client on it, as an application has the
// two: what the client is told as it connects, speaks, writes and
// leaves, and what the session is told of it.
//
// The client of Pipecat's is the one that is published. The client of
// the session is the one of `@waveport/client`, on a line whose far end
// is the test (`sdks/js/test/support/line.js`). What makes the call and
// its voice stands in for a browser's: no call is made, and nothing is
// played or heard.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, mock, test } from "node:test";

import { PipecatClient, RTVIMessage, UnsupportedFeatureError } from "@pipecat-ai/client-js";
import { Client, Refused } from "@waveport/client";

import { last, settle, Socket, WebSocket, WELCOME } from "../../js/test/support/line.js";
import { VERSION, WaveportTransport } from "../src/index.js";

/** A track of audio, as far as anybody here asks one. */
class Track {
  kind = "audio";
  enabled = true;
  readyState = "live";

  /** @param {string} device */
  constructor(device) {
    this.device = device;
    this.label = `Microphone ${device}`;
  }

  stop() {
    this.readyState = "ended";
  }

  getSettings() {
    return { deviceId: this.device, groupId: "one" };
  }
}

/** A stream of such tracks. */
class Stream {
  /** @param {Track[]} [tracks] */
  constructor(tracks = []) {
    this.tracks = tracks;
  }

  getAudioTracks() {
    return this.tracks;
  }

  getTracks() {
    return this.tracks;
  }
}

Object.defineProperty(globalThis, "MediaStream", { value: Stream, configurable: true });
// Pipecat's client asks the window of its page what it runs in.
Object.defineProperty(globalThis, "window", { value: globalThis, configurable: true });

/** @param {string} deviceId @param {string} kind @param {string} label */
const device = (deviceId, kind, label) => ({ deviceId, kind, label, groupId: "one", toJSON: () => ({}) });

/** What the browser says there is. */
const DEVICES = [
  device("a", "audioinput", "Microphone a"),
  device("b", "audioinput", "Microphone b"),
  device("s", "audiooutput", "Speakers"),
  device("c", "videoinput", "Camera"),
];

/** The browser, as far as it gives microphones. */
const browser = {
  /** What it was asked for. @type {any[]} */
  asked: [],
  /** Why it gives none, if it gives none. @type {Error | undefined} */
  refuses: undefined,
  /** Every stream it gave. @type {Stream[]} */
  gave: [],
  /** What it waits for before it answers, as for its user. @type {Promise<unknown> | undefined} */
  waits: undefined,
  /** What it says there is. @type {any[]} */
  devices: [],
  /** Why it does not say what there is, if it does not. @type {Error | undefined} */
  lists: undefined,
  /**
   * The microphones it has not got, by what it says when one is asked
   * for by name: browsers say it in one of two ways.
   *
   * @type {Map<string, "OverconstrainedError" | "NotFoundError">}
   */
  lacks: new Map(),
};

Object.defineProperty(globalThis.navigator, "mediaDevices", {
  configurable: true,
  value: {
    /** @param {any} constraints */
    getUserMedia: async (constraints) => {
      browser.asked.push(constraints);
      await browser.waits;
      if (browser.refuses !== undefined) {
        throw browser.refuses;
      }
      const named = constraints.audio.deviceId?.exact;
      const lacking = browser.lacks.get(named);
      if (lacking !== undefined) {
        const missing = new Error("no such microphone");
        missing.name = lacking;
        throw missing;
      }
      const stream = new Stream([new Track(named ?? "a")]);
      browser.gave.push(stream);
      return stream;
    },
    enumerateDevices: async () => {
      if (browser.lists !== undefined) {
        throw browser.lists;
      }
      return browser.devices;
    },
  },
});

/** A voice that is in the test's hands. */
class Voice {
  /** Whether silence is sent in place of what the microphone hears. */
  #muted = false;
  /** What it hears with. @type {Stream | undefined} */
  #microphone;
  stopped = false;
  /** Whether the call takes no other microphone. */
  refuses = false;
  /** What it was given to hear with. @type {[unknown, boolean][]} */
  heard = [];

  /**
   * @param {any} asked What the voice was asked for.
   * @param {"webrtc" | "websocket"} over
   */
  constructor(asked, over) {
    this.asked = asked;
    this.#microphone = asked.microphone ?? undefined;
    if (over === "websocket") {
      // One stream for all of the call.
      this.output = new Stream([new Track("agent")]);
    } else {
      // A call gives what plays it the track of the call.
      asked.element.srcObject = new Stream([new Track("agent")]);
    }
  }

  /**
   * @param {unknown} stream
   * @param {boolean} [owned]
   */
  async hears(stream, owned = true) {
    if (this.refuses) {
      throw new Error("the call takes no other track");
    }
    // As the voice of a call does: what is muted stays muted, whatever
    // is heard, and what is not is heard, however it was given.
    const track = /** @type {Stream | null} */ (stream)?.tracks[0];
    if (track !== undefined) {
      track.enabled = !this.#muted;
    }
    this.#microphone = /** @type {Stream | null} */ (stream) ?? undefined;
    this.heard.push([stream, owned]);
  }

  get muted() {
    return this.#muted;
  }

  set muted(muted) {
    this.#muted = muted;
    const track = this.#microphone?.tracks[0];
    if (track !== undefined) {
      track.enabled = !muted;
    }
  }

  stop() {
    this.stopped = true;
    if (this.output === undefined) {
      this.asked.element.srcObject = null;
    }
  }
}

/** A welcome to a session that tells all a client of Pipecat's is told of. */
const WELCOMED = { ...WELCOME, features: ["said", "hearing", "tools"] };

/** What an application can be told of, and is kept here. */
const CALLBACKS = [
  "onConnected",
  "onDisconnected",
  "onError",
  "onMessageError",
  "onTransportStateChanged",
  "onBotStarted",
  "onBotConnected",
  "onBotReady",
  "onBotDisconnected",
  "onUserStartedSpeaking",
  "onUserStoppedSpeaking",
  "onUserTranscript",
  "onUserInput",
  "onBotStartedSpeaking",
  "onBotStoppedSpeaking",
  "onBotInterrupted",
  "onBotLlmStarted",
  "onBotLlmStopped",
  "onBotLlmText",
  "onBotTtsStarted",
  "onBotTtsStopped",
  "onBotTtsText",
  "onBotOutput",
  "onLLMFunctionCallStarted",
  "onLLMFunctionCallInProgress",
  "onLLMFunctionCallStopped",
  "onDeviceError",
  "onUnsupportedFeature",
  "onMicUpdated",
  "onSpeakerUpdated",
  "onAvailableMicsUpdated",
  "onAvailableSpeakersUpdated",
  "onTrackStarted",
  "onTrackStopped",
];

/**
 * @typedef {object} How
 * @property {"webrtc" | "websocket"} [over] What the call comes to.
 * @property {Error} [fails] Why no call is made.
 * @property {import("../src/index.js").Options} [transport]
 * @property {Partial<import("@pipecat-ai/client-js").PipecatClientOptions>} [client]
 */

/**
 * An application: Pipecat's client on the transport, and what stands
 * in for what makes its calls.
 *
 * @param {How} [how]
 */
function application(how = {}) {
  /** What `call` was asked. @type {{ address: string, options: any }[]} */
  const asked = [];
  /** Every voice that was made. @type {Voice[]} */
  const voices = [];
  /** Everything the client told its application. @type {[string, ...any[]][]} */
  const told = [];
  /** @type {Record<string, (...args: any[]) => void>} */
  const callbacks = {};
  for (const name of CALLBACKS) {
    callbacks[name] = (...args) => told.push([name, ...args]);
  }
  /** @type {any} */
  const calls = async (/** @type {string | URL} */ address, /** @type {any} */ options) => {
    asked.push({ address: String(address), options });
    if (how.fails !== undefined) {
      throw how.fails;
    }
    const { voice: spoken, token, over: _over, ...rest } = options;
    const client = await Client.connect(address, { ...rest, token, WebSocket, random: () => 0.5 });
    const voice = new Voice(spoken, how.over ?? "webrtc");
    voices.push(voice);
    return { client, voice };
  };
  const transport = new WaveportTransport({ call: calls, ...how.transport });
  const client = new PipecatClient({ transport, enableMic: true, enableCam: false, callbacks, ...how.client });
  /** What the client told its application under `name`: what each was told first. */
  const under = (/** @type {string} */ name) => told.filter(([told]) => told === name).map(([, first]) => first);
  return { client, transport, asked, voices, told, under };
}

/** Waits for the client of the session to have made a connection. @param {number} before */
async function dialled(before) {
  for (let tries = 0; tries < 50 && Socket.made.length === before; tries += 1) {
    await settle();
  }
  assert.equal(Socket.made.length, before + 1, "no connection was made");
  return last();
}

/** Where the daemon is, and a token for a session there. */
const PARAMS = { url: "http://127.0.0.1:7070", token: "wpc1_madeup" };

/**
 * An application whose client is connected, and ready.
 *
 * @param {How} [how]
 * @param {unknown} [params]
 */
async function connected(how = {}, params = PARAMS) {
  const app = application(how);
  const before = Socket.made.length;
  const connecting = app.client.connect(params);
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  const ready = await connecting;
  return { ...app, socket, ready, voice: /** @type {Voice} */ (app.voices.at(-1)) };
}

/**
 * Makes the browser's user take as long as they take to allow a
 * microphone. What is returned allows it.
 */
function slowly() {
  let allows = () => {};
  browser.waits = new Promise((resolve) => {
    allows = () => resolve(undefined);
  });
  return allows;
}

/** The names of what an application was told, without what says how its transport is. */
const names = (/** @type {[string, ...any[]][]} */ told) =>
  told.map(([name]) => name).filter((name) => name !== "onTransportStateChanged");

beforeEach(() => {
  Socket.made = [];
  browser.asked = [];
  browser.gave = [];
  browser.refuses = undefined;
  browser.waits = undefined;
  browser.devices = DEVICES;
  browser.lists = undefined;
  browser.lacks = new Map();
  mock.timers.enable({ apis: ["setTimeout", "Date"] });
});

afterEach(() => {
  mock.timers.reset();
});

test("a client connects with a token, is ready in RTVI and is told of its tracks", async () => {
  const { client, transport, asked, told, under, socket, ready, voice } = await connected();

  // The call was asked for where the daemon is, with the token, for
  // everything a client of Pipecat's is told of.
  assert.equal(asked.length, 1);
  assert.equal(asked[0]?.address, "http://127.0.0.1:7070/");
  const { options } = /** @type {{ options: any }} */ (asked[0]);
  assert.equal(options.token, "wpc1_madeup");
  assert.equal(options.resume, undefined);
  assert.equal("over" in options, false);
  assert.deepEqual(options.features, ["said", "hearing", "tools"]);
  // The microphone is the one the browser gave, and stays the
  // transport's to let go of. What the agent says is the
  // application's to play, whichever way the call is made.
  assert.equal(browser.asked.length, 1);
  assert.equal(options.voice.microphone, browser.gave[0]);
  assert.equal(options.voice.owned, false);
  assert.equal(options.voice.output, "stream");
  assert.equal(typeof options.voice.element.play, "function");
  assert.equal("constraints" in options.voice, false);
  assert.equal("worklet" in options.voice, false);
  // What the session was said hello with.
  assert.deepEqual(socket.said[0].features, ["said", "hearing", "tools"]);
  assert.equal(socket.said[0].token, "wpc1_madeup");

  // It was answered in the version of RTVI that is written, by this
  // package.
  assert.equal(ready.version, "2.3.0");
  assert.deepEqual(ready.about, { library: "@waveport/pipecat-transport", library_version: VERSION });
  assert.equal(client.connected, true);
  assert.deepEqual(under("onTransportStateChanged"), [
    "initializing",
    "initialized",
    "connecting",
    "connected",
    "ready",
  ]);
  assert.deepEqual(names(told), [
    "onMicUpdated",
    "onAvailableMicsUpdated",
    "onAvailableSpeakersUpdated",
    "onConnected",
    "onBotConnected",
    "onTrackStarted",
    "onTrackStarted",
    "onBotReady",
  ]);
  assert.equal(under("onMicUpdated")[0], DEVICES[0]);
  assert.deepEqual(under("onAvailableMicsUpdated")[0], [DEVICES[0], DEVICES[1]]);
  assert.deepEqual(under("onAvailableSpeakersUpdated")[0], [DEVICES[2]]);
  // The agent is a participant by the name of its session.
  const bot = { id: WELCOME.session, name: "bot", local: false };
  assert.deepEqual(under("onBotConnected")[0], bot);
  const started = told.filter(([name]) => name === "onTrackStarted");
  assert.equal(started[0]?.[1], browser.gave[0]?.tracks[0]);
  assert.equal(started[0]?.[2].local, true);
  assert.equal(started[1]?.[1], voice.asked.element.srcObject.tracks[0]);
  assert.deepEqual(started[1]?.[2], bot);
  assert.deepEqual(client.tracks(), {
    local: { audio: browser.gave[0]?.tracks[0] },
    bot: { audio: voice.asked.element.srcObject.tracks[0] },
  });

  // An application has its transport behind a proxy: what the
  // transport says of itself is read through one.
  assert.equal(client.transport.state, "ready");
  assert.equal(client.transport.isMicEnabled, true);
  assert.equal(client.transport.isCamEnabled, false);
  assert.equal(client.transport.isSharingScreen, false);
  assert.equal(client.selectedMic, DEVICES[0]);
  assert.deepEqual(client.selectedCam, {});
  assert.deepEqual(client.selectedSpeaker, {});
  const reached = /** @type {WaveportTransport} */ (client.transport);
  assert.equal(reached.over, "websocket");
  assert.equal(reached.client?.session, WELCOME.session);
  assert.deepEqual(reached.resume, { token: "wpr1_madeup", life: 1, seen: 0 });
  assert.deepEqual(reached.mediaSupport, {
    mic: true,
    cam: false,
    screenShare: false,
    botAudio: true,
    botVideo: false,
  });
  assert.equal(transport.state, "ready");
});

test("what a session tells is told in RTVI, and what is written is a turn by the id of its message", async () => {
  const { client, under, socket, told } = await connected();
  told.length = 0;

  socket.says({ type: "told", kind: "agent", agent: 0, generation: 1, activity: "thinking" });
  socket.says({ type: "told", kind: "said", generation: 1, text: "Good morning." });
  socket.says({ type: "mark", run: 0, generation: 1 });
  socket.says({ type: "told", kind: "agent", agent: 0, generation: 1, activity: "speaking" });
  socket.says({ type: "mark", run: 0, generation: 1, end: true });
  socket.says({
    type: "fact",
    seq: 1,
    kind: "utterance_committed",
    generation: 1,
    agent: 0,
    text: "Good morning.",
    truncated: false,
  });
  socket.says({ type: "told", kind: "agent", agent: 0, activity: "listening" });
  assert.deepEqual(names(told), [
    "onBotLlmStarted",
    "onBotLlmText",
    "onBotOutput",
    "onBotTtsStarted",
    "onBotStartedSpeaking",
    "onBotLlmStopped",
    "onBotTtsStopped",
    "onBotTtsText",
    "onBotOutput",
    "onBotStoppedSpeaking",
  ]);
  assert.deepEqual(
    under("onBotOutput").map((output) => [output.text, output.spoken_status]),
    [
      ["Good morning.", "new"],
      ["Good morning.", "completed"],
    ],
  );

  // What is written goes to the session at once, and the turn it
  // becomes is told by the id of the message.
  const before = socket.said.length;
  const id = await client.sendText("What time is it?");
  assert.deepEqual(socket.said.slice(before), [{ type: "text", text: "What time is it?" }]);
  socket.says({
    type: "fact",
    seq: 2,
    kind: "turn_committed",
    turn: 1,
    who: 1,
    text: "What time is it?",
    addressed: true,
  });
  const input = under("onUserInput").at(-1);
  assert.equal(input.msg_id, id);
  assert.equal(input.input_type, "chat");
  assert.equal(input.final, true);

  // Keys are keys.
  client.sendDTMF("40#");
  assert.deepEqual(socket.said.at(-1), { type: "dtmf", keys: "40#" });

  // What a session tells that says nothing in RTVI is told to nobody.
  told.length = 0;
  socket.says({ type: "clear", run: 0 });
  socket.says({ type: "fact", seq: 3, kind: "participant_joined", who: 2 });
  assert.deepEqual(told, []);
});

test("what is not taken is refused by the id of its message, after it was sent", async () => {
  const { client, under, socket, told } = await connected();
  told.length = 0;
  const before = socket.said.length;

  const id = await client.sendText("   ");
  // The answer comes after what asked for it has returned.
  await settle();
  const [refused] = under("onMessageError");
  assert.equal(refused.id, id);
  assert.equal(refused.data.error, "the text is empty or too long");
  await client.sendText("later", { run_immediately: false });
  client.sendClientMessage("anything", { at: "all" });
  await settle();
  assert.deepEqual(
    under("onMessageError").map((message) => message.data.error.split(":")[0]),
    [
      "the text is empty or too long",
      "text that is not answered at once is not taken",
      "`client-message` is not served",
    ],
  );
  // Nothing of it went to the session.
  assert.equal(socket.said.length, before);
});

test("what the session does not take from its client is refused the same way, and no turn is waited for", async () => {
  const { client, under, socket, told } = await connected();
  // The session waits for a client that is away, and takes only so
  // much for it meanwhile.
  socket.drops();
  for (let texts = 0; texts < 64; texts += 1) {
    await client.sendText("Hello");
  }
  told.length = 0;
  const id = await client.sendText("Hello");
  await settle();
  const [refused] = under("onMessageError");
  assert.equal(refused.id, id);
  assert.equal(refused.data.error, "too much waits for the line to be back");
  assert.deepEqual(under("onError"), []);
});

test("a session that ends tells the client that its bot left, and the client lets go of everything", async () => {
  const { client, told, under, socket, voice } = await connected();
  const [microphone] = /** @type {Track[]} */ (browser.gave[0]?.tracks);
  const [agent] = voice.asked.element.srcObject.tracks;
  told.length = 0;
  const before = socket.said.length;

  socket.says({ type: "fact", seq: 1, kind: "lifecycle_changed", to: "closing", reason: "requested" });
  socket.says({ type: "bye", reason: "ended" });
  await settle();

  assert.deepEqual(names(told), ["onBotDisconnected", "onTrackStopped", "onTrackStopped", "onDisconnected"]);
  assert.deepEqual(under("onBotDisconnected")[0], { id: WELCOME.session, name: "bot", local: false });
  const stopped = told.filter(([name]) => name === "onTrackStopped");
  assert.equal(stopped[0]?.[1], agent);
  assert.equal(stopped[0]?.[2].local, false);
  assert.equal(stopped[1]?.[1], microphone);
  assert.equal(stopped[1]?.[2].local, true);
  assert.deepEqual(under("onTransportStateChanged"), ["disconnecting", "disconnected"]);
  assert.deepEqual(under("onError"), []);
  assert.equal(client.connected, false);
  // The voice was stopped and the microphone let go of, and nothing
  // was said to a session that is over.
  assert.equal(voice.stopped, true);
  assert.equal(microphone?.readyState, "ended");
  assert.equal(socket.said.length, before);
  assert.deepEqual(client.tracks(), { local: {} });
});

test("a client that disconnects ends its session, and one that tells its bot to leave does too", async () => {
  const first = await connected();
  first.told.length = 0;
  await first.client.disconnect();
  assert.deepEqual(first.socket.said.at(-1), { type: "bye" });
  assert.equal(first.socket.closed, true);
  assert.equal(first.voice.stopped, true);
  // It left, and was not left: nobody tells it that its bot is gone.
  assert.deepEqual(names(first.told), ["onTrackStopped", "onTrackStopped", "onDisconnected"]);
  assert.equal(first.client.state, "disconnected");
  assert.equal(/** @type {WaveportTransport} */ (first.client.transport).resume, undefined);

  const second = await connected();
  second.told.length = 0;
  second.client.disconnectBot();
  await settle();
  assert.deepEqual(second.socket.said.at(-1), { type: "bye" });
  assert.deepEqual(names(second.told), ["onBotDisconnected", "onTrackStopped", "onTrackStopped", "onDisconnected"]);
  assert.equal(second.client.state, "disconnected");

  // A client that keeps its own counsel when its bot leaves stays as
  // it was, and what it says then is refused.
  const third = await connected({ client: { disconnectOnBotDisconnect: false } });
  third.socket.says({ type: "bye", reason: "ended" });
  third.told.length = 0;
  const id = await third.client.sendText("Hello?");
  await settle();
  const [refused] = third.under("onMessageError");
  assert.equal(refused.id, id);
  assert.equal(refused.data.error, "the client has no part in the session any more");
  assert.equal(third.client.state, "ready");
});

test("a client that is made to keep its session leaves it, and comes back with where it was", async () => {
  const first = await connected({ transport: { keepsSession: true } });
  first.socket.says({ type: "fact", seq: 1, kind: "participant_joined", who: 1 });
  const before = first.socket.said.length;
  await first.client.disconnect();
  // Nothing was said: the session goes on.
  assert.equal(first.socket.said.length, before);
  assert.equal(first.socket.closed, true);
  const resume = /** @type {WaveportTransport} */ (first.client.transport).resume;
  assert.deepEqual(resume, { token: "wpr1_madeup", life: 1, seen: 1 });

  const second = await connected({}, { url: "http://127.0.0.1:7070", resume, token: "wpc1_another" });
  // Where it was is what it says hello with, and no token.
  assert.deepEqual(second.asked[0]?.options.resume, resume);
  assert.equal("token" in second.asked[0]?.options, false);
  assert.deepEqual(second.socket.said[0].resume, resume);
  assert.equal(second.socket.said[0].token, undefined);
  assert.equal(second.client.state, "ready");
});

test("a line that drops is come back to, and the client of Pipecat's is told nothing of it but the new track", async () => {
  const { client, told, under, socket, voice } = await connected();
  const first = voice.asked.element.srcObject.tracks[0];
  told.length = 0;

  socket.drops();
  // The call is gone, and what played it has nothing to play.
  voice.asked.element.srcObject = null;
  assert.deepEqual(names(told), ["onTrackStopped"]);
  assert.equal(client.state, "ready");
  assert.deepEqual(client.tracks().bot, undefined);

  // What is written meanwhile waits for the line.
  await client.sendText("Still there?");
  const before = Socket.made.length;
  mock.timers.tick(1_000);
  const again = await dialled(before);
  again.opens();
  assert.deepEqual(again.said[0].resume, { token: "wpr1_madeup", life: 1, seen: 0 });
  again.says({ ...WELCOMED, resumed: true, resume_token: undefined });
  await settle();
  assert.deepEqual(again.said.slice(1), [{ type: "text", text: "Still there?" }]);
  const next = new Stream([new Track("agent")]);
  voice.asked.element.srcObject = next;
  assert.deepEqual(names(told), ["onTrackStopped", "onTrackStarted"]);
  assert.equal(told[0]?.[1], first);
  assert.equal(told[1]?.[1], next.tracks[0]);
  assert.equal(told[1]?.[2].local, false);
  assert.equal(client.tracks().bot?.audio, next.tracks[0]);
  assert.equal(client.state, "ready");
  assert.deepEqual(under("onBotReady"), []);

  // What the session tells on the new line is told as before.
  again.says({ type: "told", kind: "user_speaking", who: 1, turn: 1, speaking: true });
  assert.equal(names(told).at(-1), "onUserStartedSpeaking");
  // A server that stops says so, and is waited for like a line that
  // dropped.
  told.length = 0;
  again.says({ type: "bye", reason: "going_away" });
  await settle();
  assert.deepEqual(told, []);
  assert.equal(client.state, "ready");
});

test("a line that is not had back is an error that ends the call, and so is a session that takes its client back no more", async () => {
  const lost = await connected();
  lost.told.length = 0;
  lost.socket.drops();
  // Every try fails until the session waits no longer.
  for (let waited = 0; waited < 40_000; waited += 500) {
    mock.timers.tick(500);
    await settle();
    for (const socket of Socket.made) {
      if (!socket.closed) {
        socket.drops();
      }
    }
  }
  const [error] = lost.under("onError");
  assert.equal(error.type, "error");
  assert.equal(error.data.fatal, true);
  assert.match(error.data.error, /^the line to the session was lost/);
  assert.deepEqual(lost.under("onTransportStateChanged"), ["error", "disconnecting", "disconnected"]);
  // Nobody said that the session is over: the client is told of the
  // error, and not that its bot left.
  assert.deepEqual(names(lost.told), ["onError", "onTrackStopped", "onTrackStopped", "onDisconnected"]);

  const refused = await connected();
  refused.told.length = 0;
  refused.socket.drops();
  const before = Socket.made.length;
  mock.timers.tick(1_000);
  const again = await dialled(before);
  again.opens();
  again.says({ type: "error", code: "no_session", message: "there is no such session" });
  again.says({ type: "bye", reason: "refused" });
  await settle();
  const [told] = refused.under("onError");
  assert.equal(told.data.fatal, true);
  assert.equal(told.data.error, "the session did not take its client back: there is no such session");
  assert.equal(refused.client.state, "disconnected");
});

test("a call that is not made fails the connect with why, and leaves nothing behind", async () => {
  const why = new Refused("token", "this is no client token");
  const { client, told, under } = application({ fails: why });
  await assert.rejects(client.connect(PARAMS), (error) => error === why);
  assert.deepEqual(under("onTransportStateChanged"), [
    "initializing",
    "initialized",
    "connecting",
    "error",
    "disconnecting",
    "disconnected",
  ]);
  // Nobody was connected, so nobody is told of a disconnection.
  assert.equal(names(told).includes("onDisconnected"), false);
  assert.equal(names(told).includes("onConnected"), false);
  // The microphone that was opened for the call is let go of.
  assert.equal(browser.gave[0]?.tracks[0]?.readyState, "ended");
});

test("what a client connects with says which session, and where the daemon is", async () => {
  for (const [params, why] of /** @type {[unknown, RegExp][]} */ ([
    [{ url: "http://127.0.0.1:7070" }, /neither `token` nor `resume` says which session/],
    [undefined, /neither `token` nor `resume` says which session/],
    [{ url: "http://127.0.0.1:7070", token: 7 }, /`token` is not text/],
    [{ url: "http://127.0.0.1:7070", resume: "wpr1_madeup" }, /`resume` is not what `transport.resume` gives/],
    [{ token: "wpc1_madeup" }, /nothing says where the daemon is/],
    [{ url: "ftp://127.0.0.1", token: "wpc1_madeup" }, /`url` is no address of a daemon/],
    [{ url: 7, token: "wpc1_madeup" }, /nothing says where the daemon is/],
    [null, /neither `token` nor `resume` says which session/],
    [[], /neither `token` nor `resume` says which session/],
    [{ url: "http://127.0.0.1:7070", resume: null }, /`resume` is not what `transport.resume` gives/],
    [{ url: "http://127.0.0.1:7070", resume: [] }, /`resume` is not what `transport.resume` gives/],
  ])) {
    const { client, asked } = application();
    await assert.rejects(client.connect(params), why);
    assert.deepEqual(asked, [], "a call was made");
  }

  // The daemon's own answer to whoever makes a session names its
  // token `client_token`, and where the transport was made for is
  // where the daemon is when nothing else says.
  const made = await connected({ transport: { url: "https://agents.example/" } }, { client_token: "wpc1_madeup" });
  assert.equal(made.asked[0]?.address, "https://agents.example/");
  assert.equal(made.asked[0]?.options.token, "wpc1_madeup");
  // What the client connects with says it first.
  const said = await connected({ transport: { url: "https://agents.example/" } }, PARAMS);
  assert.equal(said.asked[0]?.address, "http://127.0.0.1:7070/");
  // A token that is named as one is the token, whatever else is named.
  const both = await connected({}, { ...PARAMS, client_token: "wpc1_another" });
  assert.equal(both.asked[0]?.options.token, "wpc1_madeup");
  // An address is text or what an address is made into, and the
  // address of the daemon's line for clients is one.
  const made_into = await connected({}, { url: new URL("http://127.0.0.1:7070"), token: "wpc1_madeup" });
  assert.equal(made_into.asked[0]?.address, "http://127.0.0.1:7070/");
  const line = await connected({}, { url: "ws://127.0.0.1:7070/v1/client", token: "wpc1_madeup" });
  assert.equal(line.asked[0]?.address, "ws://127.0.0.1:7070/v1/client");
});

test("a client that starts its session at the daemon is connected to the daemon it started it at", async () => {
  /** @type {{ at: string, how: any }[]} */
  const fetched = [];
  const fetches = mock.method(globalThis, "fetch", async (/** @type {any} */ at, /** @type {any} */ how) => {
    fetched.push({ at: String(at instanceof Request ? at.url : at), how });
    const made = { session: WELCOME.session, client_token: "wpc1_madeup", connect_within_ms: 60_000 };
    return new Response(JSON.stringify(made), { status: 200, headers: { "content-type": "application/json" } });
  });
  try {
    // As an application has it that says nothing of a camera: its
    // devices are looked at once as it starts and once as it connects.
    const app = application({ client: { enableCam: undefined } });
    const before = Socket.made.length;
    const connecting = app.client.startBotAndConnect({
      endpoint: "http://127.0.0.1:7070/v1/sessions",
      requestData: { agent: "front-desk" },
    });
    const socket = await dialled(before);
    socket.opens();
    socket.says(WELCOMED);
    await connecting;
    assert.equal(fetched.length, 1);
    assert.equal(fetched[0]?.at, "http://127.0.0.1:7070/v1/sessions");
    assert.equal(app.asked[0]?.address, "http://127.0.0.1:7070/");
    assert.equal(app.asked[0]?.options.token, "wpc1_madeup");
    assert.deepEqual(app.under("onTransportStateChanged"), [
      "initializing",
      "initialized",
      "authenticating",
      "authenticated",
      "connecting",
      "connected",
      "ready",
    ]);
    // The browser was asked for one microphone, however often the
    // devices were looked at.
    assert.equal(browser.asked.length, 1);
  } finally {
    fetches.mock.restore();
  }
});

test("a client that wants no microphone asks for none, and for one when it is first to hear", async () => {
  const { client, told, under, asked, voice } = await connected({ client: { enableMic: false } });
  assert.deepEqual(browser.asked, []);
  assert.equal(asked[0]?.options.voice.microphone, null);
  assert.equal(client.isMicEnabled, false);
  assert.deepEqual(client.tracks().local, {});
  assert.deepEqual(under("onMicUpdated"), []);
  told.length = 0;

  client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 1);
  // The call is given it, and it stays the transport's to let go of.
  assert.deepEqual(voice.heard, [[browser.gave[0], false]]);
  assert.equal(voice.muted, false);
  assert.equal(client.isMicEnabled, true);
  assert.deepEqual(names(told), ["onMicUpdated", "onTrackStarted"]);
  assert.equal(told[1]?.[1], browser.gave[0]?.tracks[0]);
  assert.equal(told[1]?.[2].local, true);

  // Muted, it is kept and not heard, and the browser is not asked
  // again when it is to be heard again.
  told.length = 0;
  client.enableMic(false);
  await settle();
  assert.equal(voice.muted, true);
  assert.equal(browser.gave[0]?.tracks[0]?.enabled, false);
  assert.deepEqual(names(told), ["onTrackStopped"]);
  client.enableMic(true);
  await settle();
  assert.equal(voice.muted, false);
  assert.equal(browser.gave[0]?.tracks[0]?.enabled, true);
  assert.equal(browser.asked.length, 1);
  assert.equal(voice.heard.length, 1);
});

test("another microphone takes the place of the one there is, on the call, and one that is not taken changes nothing", async () => {
  const { client, told, under, voice } = await connected({
    transport: { constraints: { echoCancellation: false } },
  });
  // What the transport was made to ask of a microphone, it asks.
  assert.equal(browser.asked[0].audio.echoCancellation, false);
  assert.equal(browser.asked[0].audio.channelCount, 1);
  assert.equal("deviceId" in browser.asked[0].audio, false);
  const [first] = /** @type {Track[]} */ (browser.gave[0]?.tracks);
  told.length = 0;

  client.updateMic("b");
  await settle();
  assert.deepEqual(browser.asked[1].audio.deviceId, { exact: "b" });
  assert.equal(browser.asked[1].audio.echoCancellation, false);
  const [second] = /** @type {Track[]} */ (browser.gave[1]?.tracks);
  assert.deepEqual(voice.heard, [[browser.gave[1], false]]);
  assert.equal(first?.readyState, "ended");
  assert.equal(second?.readyState, "live");
  assert.deepEqual(names(told), ["onTrackStopped", "onMicUpdated", "onTrackStarted"]);
  assert.equal(told[0]?.[1], first);
  assert.equal(under("onMicUpdated")[0], DEVICES[1]);
  assert.equal(told[2]?.[1], second);
  assert.equal(client.selectedMic, DEVICES[1]);
  assert.equal(client.tracks().local.audio, second);

  // A call that does not take a track keeps the one it has, and the
  // one that was asked for is let go of.
  told.length = 0;
  voice.refuses = true;
  client.updateMic("a");
  await settle();
  const [third] = /** @type {Track[]} */ (browser.gave[2]?.tracks);
  assert.equal(third?.readyState, "ended");
  assert.equal(second?.readyState, "live");
  assert.deepEqual(names(told), ["onDeviceError"]);
  assert.equal(under("onDeviceError")[0].message, "the call takes no other track");
  // The browser gave it: what did not take it is the call, and why is
  // none of the ways a browser says no.
  assert.deepEqual(under("onDeviceError")[0].devices, ["mic"]);
  assert.equal(under("onDeviceError")[0].type, "unknown");
  assert.equal(client.selectedMic, DEVICES[1]);
  assert.equal(client.tracks().local.audio, second);

  // A microphone that is muted stays muted when another takes its
  // place. The application was told that its track stopped as it was
  // muted, and is not told so again of a track that was not heard.
  voice.refuses = false;
  told.length = 0;
  client.enableMic(false);
  await settle();
  assert.deepEqual(names(told), ["onTrackStopped"]);
  assert.equal(told[0]?.[1], second);
  told.length = 0;
  client.updateMic("a");
  await settle();
  const [fourth] = /** @type {Track[]} */ (browser.gave[3]?.tracks);
  assert.equal(fourth?.enabled, false);
  assert.deepEqual(names(told), ["onMicUpdated"]);
  // The one that took its place is the one that starts when it is
  // heard again.
  told.length = 0;
  client.enableMic(true);
  await settle();
  assert.deepEqual(names(told), ["onTrackStarted"]);
  assert.equal(told[0]?.[1], fourth);

  // A microphone the browser does not list is the one that hears all
  // the same, by what its track says of it.
  told.length = 0;
  client.updateMic("z");
  await settle();
  const [unlisted] = under("onMicUpdated");
  assert.deepEqual(
    { deviceId: unlisted.deviceId, kind: unlisted.kind, label: unlisted.label },
    { deviceId: "z", kind: "audioinput", label: "Microphone z" },
  );
  assert.deepEqual(unlisted.toJSON(), { deviceId: "z", groupId: "one", kind: "audioinput", label: "Microphone z" });
});

test("a browser that gives no microphone is told of, and the call listens", async () => {
  const denied = new Error("the user said no");
  denied.name = "NotAllowedError";
  browser.refuses = denied;
  const { client, under, asked } = await connected();
  const [error] = under("onDeviceError");
  assert.deepEqual(error.devices, ["mic"]);
  assert.equal(error.type, "permissions");
  assert.equal(error.message, "the user said no");
  assert.equal(asked[0]?.options.voice.microphone, null);
  assert.equal(client.state, "ready");
  assert.deepEqual(client.tracks().local, {});

  // Each way a browser says no is told as the kind it is.
  for (const [name, kind] of [
    ["SecurityError", "permissions"],
    ["NotFoundError", "not-found"],
    ["OverconstrainedError", "constraints"],
    ["NotReadableError", "in-use"],
    ["AbortError", "in-use"],
    ["TypeError", "unknown"],
  ]) {
    const refusal = new Error("no");
    refusal.name = /** @type {string} */ (name);
    browser.refuses = refusal;
    client.updateMic("b");
    await settle();
    assert.equal(under("onDeviceError").at(-1).type, kind, name);
  }
  // What is thrown that is no error is told all the same.
  browser.refuses = /** @type {any} */ ("no");
  client.updateMic("b");
  await settle();
  assert.equal(under("onDeviceError").at(-1).message, "no microphone was given");

  // A page that has no devices at all says so.
  const devices = Object.getOwnPropertyDescriptor(globalThis.navigator, "mediaDevices");
  Object.defineProperty(globalThis.navigator, "mediaDevices", { configurable: true, value: undefined });
  try {
    client.updateMic("b");
    await settle();
    assert.equal(under("onDeviceError").at(-1).type, "undefined-mediadevices");
    assert.deepEqual(await client.getAllMics(), []);
  } finally {
    Object.defineProperty(globalThis.navigator, "mediaDevices", /** @type {PropertyDescriptor} */ (devices));
  }
});

test("what there is to hear with and to play on is what the browser says, and where to play is the application's", async () => {
  const { client, told, under } = await connected();
  assert.deepEqual(await client.getAllMics(), [DEVICES[0], DEVICES[1]]);
  assert.deepEqual(await client.getAllSpeakers(), [DEVICES[2]]);
  assert.deepEqual(await client.getAllCams(), []);
  told.length = 0;
  client.updateSpeaker("s");
  await settle();
  assert.equal(under("onSpeakerUpdated")[0], DEVICES[2]);
  assert.equal(client.selectedSpeaker, DEVICES[2]);
  // One that is not there is not chosen.
  client.updateSpeaker("nowhere");
  client.updateSpeaker("a");
  await settle();
  assert.equal(under("onSpeakerUpdated").length, 1);
  assert.equal(client.selectedSpeaker, DEVICES[2]);

  // A call has nothing to see, and to be told to show nothing is
  // nothing it cannot do.
  told.length = 0;
  client.updateCam("c");
  client.enableCam(false);
  client.enableScreenShare(false);
  assert.deepEqual(told, []);
  client.enableCam(true);
  client.enableScreenShare(true);
  assert.deepEqual(names(told), ["onUnsupportedFeature", "onUnsupportedFeature"]);
  assert.ok(under("onUnsupportedFeature").every((error) => error instanceof UnsupportedFeatureError));
  assert.deepEqual(
    under("onUnsupportedFeature").map((error) => error.feature),
    ["enableCam", "enableScreenShare"],
  );
  assert.equal(client.isCamEnabled, false);
  assert.equal(client.isSharingScreen, false);
});

test("what plays a call keeps it unheard when the voice says so, on the call there is and on the next", async () => {
  const { client, voice } = await connected();
  const plays = voice.asked.element;
  const [first] = plays.srcObject.tracks;
  assert.equal(plays.autoplay, true);
  assert.equal(plays.muted, false);
  assert.equal(first.enabled, true);
  // Nothing is played here: the application plays.
  assert.equal(await plays.play(), undefined);

  plays.muted = true;
  assert.equal(first.enabled, false);
  assert.equal(client.tracks().bot?.audio, first);
  // The track of the next call is unheard from the first, while that
  // is what the voice says.
  const next = new Stream([new Track("agent")]);
  plays.srcObject = next;
  assert.equal(next.tracks[0]?.enabled, false);
  plays.muted = false;
  assert.equal(next.tracks[0]?.enabled, true);
  assert.equal(plays.muted, false);
  // What is no stream is nothing to play, and the same track again is
  // told of once.
  plays.srcObject = /** @type {any} */ ({});
  assert.equal(plays.srcObject, null);
  assert.equal(client.tracks().bot, undefined);
  plays.muted = true;
  assert.equal(plays.muted, true);
});

test("a call over a WebSocket gives one stream to play for all of it", async () => {
  const { client, told, voice } = await connected({ over: "websocket", transport: { over: "websocket" } });
  const [agent] = /** @type {Stream} */ (voice.output).tracks;
  assert.equal(client.tracks().bot?.audio, agent);
  const started = told.filter(([name]) => name === "onTrackStarted");
  assert.equal(started[1]?.[1], agent);
  assert.equal(started[1]?.[2].local, false);
  // It is the call's: nothing of it is had after the call.
  await client.disconnect();
  assert.deepEqual(client.tracks(), { local: {} });
  // What the transport was made to call over is what the call is
  // asked over, and where it was told the audio thread's file is, is
  // where the voice is told it is.
  const made = await connected({
    transport: { over: "webrtc", worklet: "/audio/worklet.js", client: { patienceMs: 5_000 } },
  });
  assert.equal(made.asked[0]?.options.over, "webrtc");
  assert.equal(made.asked[0]?.options.patienceMs, 5_000);
  assert.equal(made.asked[0]?.options.voice.worklet, "/audio/worklet.js");
});

test("a client that is let go of while it connects ends the session it was welcomed to", async () => {
  const app = application();
  const before = Socket.made.length;
  const connecting = app.client.connect(PARAMS);
  const socket = await dialled(before);
  socket.opens();
  // It disconnects before it is welcomed.
  const left = app.client.disconnect();
  socket.says(WELCOMED);
  await left;
  await settle();
  assert.deepEqual(socket.said.at(-1), { type: "bye" });
  assert.equal(app.voices[0]?.stopped, true);
  assert.equal(app.client.state, "disconnected");
  assert.equal(names(app.told).includes("onConnected"), false);
  assert.equal(names(app.told).includes("onBotReady"), false);
  void connecting.catch(() => {});
});

test("the agent is stopped where it is by the word of the session's own, and nothing is said where there is no call", async () => {
  const { client, socket } = await connected();
  const reached = /** @type {WaveportTransport} */ (client.transport);
  reached.interrupt();
  assert.deepEqual(socket.said.at(-1), { type: "interrupt" });

  const idle = application();
  const transport = /** @type {WaveportTransport} */ (idle.client.transport);
  transport.interrupt();
  transport.sendMessage(new RTVIMessage("send-text", { content: "Hello" }));
  await settle();
  assert.deepEqual(idle.told, []);
  assert.equal(transport.client, undefined);
  assert.equal(transport.over, undefined);
  assert.equal(transport.resume, undefined);
  assert.deepEqual(idle.client.tracks(), { local: {} });
});

test("the two ends of a call are told apart by who they are, and an agent whose track is over is who it was", async () => {
  const { told, socket } = await connected();
  const mine = { id: "local", name: "local", local: true };
  const bot = { id: WELCOME.session, name: "bot", local: false };
  const started = told.filter(([name]) => name === "onTrackStarted");
  assert.deepEqual(started[0]?.[2], mine);
  assert.deepEqual(started[1]?.[2], bot);
  told.length = 0;
  socket.says({ type: "bye", reason: "ended" });
  await settle();
  // The session is over by then, and the track was its agent's.
  const stopped = told.filter(([name]) => name === "onTrackStopped");
  assert.deepEqual(stopped[0]?.[2], bot);
  assert.deepEqual(stopped[1]?.[2], mine);
});

test("where a session was started is where the daemon is, unless the transport was made for another", async () => {
  const fetches = mock.method(globalThis, "fetch", async () => {
    const made = { session: WELCOME.session, client_token: "wpc1_madeup", connect_within_ms: 60_000 };
    return new Response(JSON.stringify(made), { status: 200, headers: { "content-type": "application/json" } });
  });
  try {
    const at = "http://127.0.0.1:7070/v1/sessions";
    for (const [endpoint, transport, address] of /** @type {[any, any, string][]} */ ([
      // However the address it was started at is given.
      [new URL(at), {}, "http://127.0.0.1:7070/"],
      [new Request(at, { method: "POST" }), {}, "http://127.0.0.1:7070/"],
      // The server of an application starts sessions, and is no daemon:
      // the transport was made for where the daemon is.
      [at, { url: "http://127.0.0.1:9090" }, "http://127.0.0.1:9090/"],
    ])) {
      const app = application({ transport });
      const before = Socket.made.length;
      const connecting = app.client.startBotAndConnect({ endpoint });
      const socket = await dialled(before);
      socket.opens();
      socket.says(WELCOMED);
      await connecting;
      assert.equal(app.asked[0]?.address, address);
      await app.client.disconnect();
    }
  } finally {
    fetches.mock.restore();
  }
});

test("devices are looked at as often as asked, and the browser is asked for a microphone once, or never", async () => {
  const wants = application();
  await wants.client.initDevices();
  await wants.client.initDevices();
  assert.equal(browser.asked.length, 1);
  // Each look is said, though the transport had looked before.
  assert.deepEqual(wants.under("onTransportStateChanged"), [
    "initializing",
    "initialized",
    "initializing",
    "initialized",
  ]);
  assert.equal(wants.under("onAvailableMicsUpdated").length, 2);
  // Before there is a call, nothing is told of tracks, whatever is
  // done with the microphone.
  wants.client.updateMic("b");
  await settle();
  wants.client.enableMic(false);
  await settle();
  wants.client.enableMic(true);
  await settle();
  assert.deepEqual(names(wants.told).filter((name) => name.startsWith("onTrack")), []);
  assert.equal(wants.client.selectedMic, DEVICES[1]);

  browser.asked = [];
  const wantsNone = application({ client: { enableMic: false } });
  await wantsNone.client.initDevices();
  assert.deepEqual(browser.asked, []);
  assert.equal(wantsNone.under("onAvailableMicsUpdated").length, 1);
  assert.equal(wantsNone.client.isMicEnabled, false);
  // To be told not to hear is no reason to ask for a microphone.
  wantsNone.client.enableMic(false);
  await settle();
  assert.deepEqual(browser.asked, []);

  // A transport that is not told whether a microphone is wanted takes
  // it that one is, as the client of Pipecat's does.
  const bare = new WaveportTransport();
  bare.initialize(/** @type {any} */ ({ callbacks: {} }), () => {});
  assert.equal(bare.state, "disconnected");
  await bare.initDevices();
  assert.equal(browser.asked.length, 1);
  assert.equal(bare.isMicEnabled, true);
});

test("a client that connects again asks for its microphone again, and makes no call if it is let go of meanwhile", async () => {
  const { client, asked } = await connected();
  await client.disconnect();
  assert.equal(browser.gave[0]?.tracks[0]?.readyState, "ended");

  const before = Socket.made.length;
  const connecting = client.connect(PARAMS);
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  // The one it had has ended, and is no microphone that hears.
  assert.equal(browser.asked.length, 2);
  assert.equal(asked[1]?.options.voice.microphone, browser.gave[1]);
  assert.equal(browser.gave[1]?.tracks[0]?.readyState, "live");
  assert.equal(client.isMicEnabled, true);
  await client.disconnect();

  // A browser's user takes as long as they take to allow a
  // microphone, and the client is let go of meanwhile.
  const allows = slowly();
  const made = Socket.made.length;
  const again = client.connect(PARAMS);
  void again.catch(() => {});
  await settle();
  assert.equal(browser.asked.length, 3);
  const left = client.disconnect();
  allows();
  await left;
  await settle();
  await settle();
  // No call is made for it, and the microphone that came too late is
  // let go of.
  assert.equal(asked.length, 2);
  assert.equal(Socket.made.length, made);
  assert.equal(browser.gave[2]?.tracks[0]?.readyState, "ended");
  assert.equal(client.state, "disconnected");
  assert.deepEqual(client.tracks(), { local: {} });
});

test("what the transport was made to ask of a microphone, it asks itself, and a microphone that is named is the one", async () => {
  const constraints = { echoCancellation: false, deviceId: "a" };
  const { client, asked } = await connected({ transport: { constraints } });
  assert.deepEqual(browser.asked[0].audio.deviceId, "a");
  // The voice of the call is given its microphone, or told that it
  // has none: it asks for none, and is told nothing of how to.
  assert.equal("constraints" in asked[0]?.options.voice, false);
  client.updateMic("b");
  await settle();
  assert.deepEqual(browser.asked[1].audio.deviceId, { exact: "b" });
  assert.equal(browser.asked[1].audio.echoCancellation, false);
});

test("where a client was is good for as long as its session is", async () => {
  const { client } = await connected({ transport: { keepsSession: true } });
  const reached = /** @type {WaveportTransport} */ (client.transport);
  await client.disconnect();
  const resume = reached.resume;
  assert.deepEqual(resume, { token: "wpr1_madeup", life: 1, seen: 0 });

  // It comes back, and then its session ends: there is nothing to
  // come back to, and nothing says there were.
  const before = Socket.made.length;
  const connecting = client.connect({ url: PARAMS.url, resume });
  const socket = await dialled(before);
  socket.opens();
  socket.says({ ...WELCOMED, resumed: true, resume_token: undefined });
  await connecting;
  assert.deepEqual(reached.resume, resume);
  socket.says({ type: "bye", reason: "ended" });
  await settle();
  assert.equal(client.state, "disconnected");
  assert.equal(reached.resume, undefined);
});

test("an error the session tells a client it welcomed ends nothing", async () => {
  const { client, under, socket } = await connected();
  socket.says({ type: "error", code: "busy", message: "the session has too much waiting for it already" });
  await settle();
  const [error] = under("onError");
  assert.equal(error.data.fatal, false);
  assert.equal(error.data.error, "the session has too much waiting for it already");
  assert.equal(client.state, "ready");
});

test("a microphone that is not to be heard is no track that started", async () => {
  const app = application();
  await app.client.initDevices();
  app.client.enableMic(false);
  await settle();
  const before = Socket.made.length;
  const connecting = app.client.connect(PARAMS);
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  // The call has it, unheard, and the application is told of the
  // agent's track alone.
  assert.equal(app.asked[0]?.options.voice.microphone, browser.gave[0]);
  assert.equal(browser.gave[0]?.tracks[0]?.enabled, false);
  const started = app.told.filter(([name]) => name === "onTrackStarted");
  assert.deepEqual(
    started.map(([, , who]) => who.local),
    [false],
  );
  assert.equal(app.client.isMicEnabled, false);
  // The voice is told so as it is made: one that is not told mutes
  // nothing, and hears what it is given next.
  const voice = /** @type {Voice} */ (app.voices[0]);
  assert.equal(voice.muted, true);
  app.told.length = 0;
  app.client.updateMic("b");
  await settle();
  const [other] = /** @type {Track[]} */ (browser.gave[1]?.tracks);
  assert.deepEqual(voice.heard, [[browser.gave[1], false]]);
  assert.equal(other?.enabled, false);
  assert.deepEqual(names(app.told).filter((name) => name.startsWith("onTrack")), []);
  // It is heard when it is told to be.
  app.client.enableMic(true);
  await settle();
  assert.equal(voice.muted, false);
  assert.equal(other?.enabled, true);
  assert.deepEqual(names(app.told).filter((name) => name.startsWith("onTrack")), ["onTrackStarted"]);
  assert.equal(app.told.find(([name]) => name === "onTrackStarted")?.[1], other);
});

test("a text the session did not take is no turn that is waited for", async () => {
  const { client, under, socket, told } = await connected();
  socket.drops();
  for (let texts = 0; texts < 64; texts += 1) {
    await client.sendText("Hello");
  }
  told.length = 0;
  const id = await client.sendText("Not taken");
  await settle();
  assert.equal(under("onMessageError")[0].id, id);

  const before = Socket.made.length;
  mock.timers.tick(1_000);
  const again = await dialled(before);
  again.opens();
  again.says({ ...WELCOMED, resumed: true, resume_token: undefined });
  await settle();
  told.length = 0;
  // The same words are spoken then. They are what was recognised, and
  // no answer to what was written and never sent.
  again.says({ type: "fact", seq: 1, kind: "turn_committed", turn: 1, who: 1, text: "Not taken", addressed: true });
  const [input] = under("onUserInput");
  assert.equal(input.text, "Not taken");
  assert.equal(input.input_type, "transcription");
  assert.equal("msg_id" in input, false);
});

test("what answers a message comes after the message was sent, and only what is RTVI is given as a message", async () => {
  const { client, under, transport } = await connected();
  /** Everything the client of Pipecat's was given as a message. @type {any[]} */
  const given = [];
  const takes = transport._onMessage;
  transport._onMessage = (message) => {
    given.push(message);
    takes(message);
  };
  client.sendClientMessage("anything", { at: "all" });
  // Whoever sent it has not been answered before the sending returns.
  assert.deepEqual(given, []);
  assert.deepEqual(under("onMessageError"), []);
  await settle();
  assert.equal(given.length, 1);
  assert.equal(under("onMessageError").length, 1);

  // A bot that is told to leave is answered in the words of Pipecat's
  // own transport, which are no message of RTVI: here the session's
  // client says when it is over.
  client.disconnectBot();
  await settle();
  assert.equal(client.state, "disconnected");
  const labels = /** @type {any[]} */ (given).map((message) => message.label);
  assert.deepEqual(labels, ["rtvi-ai"]);
});

test("a client that has nothing to let go of says nothing as it disconnects, and one that has disconnected keeps nothing of its call", async () => {
  const idle = application();
  await idle.client.disconnect();
  assert.deepEqual(idle.told, []);

  const { client, told, under, voice } = await connected();
  await client.disconnect();
  told.length = 0;
  await client.disconnect();
  assert.deepEqual(told, []);
  assert.deepEqual(client.tracks(), { local: {} });

  // What is done with the microphone between two calls is for the
  // next: the voice of the call that is over is given nothing and
  // told nothing, and the application is told of no track.
  const heard = voice.heard.length;
  client.updateMic("b");
  await settle();
  client.enableMic(false);
  await settle();
  assert.equal(voice.muted, false);
  client.enableMic(true);
  await settle();
  assert.equal(voice.heard.length, heard);
  assert.deepEqual(under("onDeviceError"), []);
  assert.deepEqual(names(told).filter((name) => name.startsWith("onTrack")), []);
  assert.deepEqual(names(told), ["onMicUpdated"]);
});

test("a client of the session that is let go of past the transport leaves the application disconnected, and no bot left", async () => {
  const { client, told, socket, voice } = await connected();
  const reached = /** @type {WaveportTransport} */ (client.transport);
  const before = socket.said.length;
  told.length = 0;
  // An application that reaches for the client of the session can
  // leave its line by it. The session goes on.
  reached.client?.detach();
  await settle();
  assert.deepEqual(names(told), ["onTrackStopped", "onTrackStopped", "onDisconnected"]);
  assert.equal(client.state, "disconnected");
  assert.equal(voice.stopped, true);
  assert.equal(socket.said.length, before);
  assert.equal(reached.client, undefined);
});

test("a track that is given again as the one to play is told of once", async () => {
  const { client, told, voice } = await connected();
  const plays = voice.asked.element;
  const [track] = plays.srcObject.tracks;
  told.length = 0;
  plays.srcObject = new Stream([track]);
  assert.deepEqual(told, []);
  assert.equal(client.tracks().bot?.audio, track);
});

test("what a browser says there is, is taken as it is said: the microphone that hears is a microphone, and a browser that says nothing has nothing", async () => {
  // A browser names its default devices alike, whatever they are.
  browser.devices = [device("a", "audiooutput", "Speakers a"), ...DEVICES];
  const { client, under } = await connected();
  assert.equal(under("onMicUpdated")[0], DEVICES[0]);
  assert.equal(client.selectedMic, DEVICES[0]);

  browser.lists = new Error("not now");
  assert.deepEqual(await client.getAllMics(), []);
  assert.deepEqual(await client.getAllSpeakers(), []);
  // The microphone it is given then is the one that hears, by what
  // its track says of it.
  client.updateMic("b");
  await settle();
  assert.equal(client.selectedMic.deviceId, "b");
  assert.equal(client.selectedMic.label, "Microphone b");
  assert.deepEqual(under("onDeviceError"), []);
});

test("a microphone the call does not take when it is first to hear is let go of, and the call listens as it did", async () => {
  const { client, told, under, voice } = await connected({ client: { enableMic: false } });
  told.length = 0;
  voice.refuses = true;
  client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 1);
  assert.equal(under("onDeviceError").length, 1);
  assert.equal(under("onDeviceError")[0].type, "unknown");
  assert.deepEqual(names(told).filter((name) => name.startsWith("onTrack")), []);
  assert.equal(browser.gave[0]?.tracks[0]?.readyState, "ended");
  assert.deepEqual(client.tracks().local, {});
  assert.equal(client.isMicEnabled, false);

  // It is asked again when it is told to hear again, and taken then.
  voice.refuses = false;
  client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 2);
  assert.deepEqual(voice.heard, [[browser.gave[1], false]]);
  assert.equal(client.isMicEnabled, true);
  assert.deepEqual(names(told).filter((name) => name.startsWith("onTrack")), ["onTrackStarted"]);
});

test("a client whose browser gave no microphone is not heard, and is when it asks again and is given one", async () => {
  const denied = new Error("the user said no");
  denied.name = "NotAllowedError";
  browser.refuses = denied;
  const { client, voice } = await connected();
  assert.equal(client.isMicEnabled, false);
  browser.refuses = undefined;
  client.enableMic(true);
  await settle();
  assert.equal(client.isMicEnabled, true);
  assert.deepEqual(voice.heard, [[browser.gave[0], false]]);
});

test("a client that connects while its devices are looked at is asked for its microphone once, and is connecting all the while", async () => {
  const allows = slowly();
  const app = application();
  // An application that does not wait for its devices: Pipecat's
  // client connects at once, since they are being looked at.
  const looking = app.client.initDevices();
  await settle();
  const before = Socket.made.length;
  const connecting = app.client.connect(PARAMS);
  await settle();
  assert.equal(browser.asked.length, 1);
  allows();
  await looking;
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  assert.equal(browser.asked.length, 1);
  assert.equal(app.asked[0]?.options.voice.microphone, browser.gave[0]);
  // What the looking would have said when it was done is not said of
  // a transport that was connecting by then.
  assert.deepEqual(app.under("onTransportStateChanged"), ["initializing", "connecting", "connected", "ready"]);
  assert.equal(app.client.isMicEnabled, true);
});

test("another microphone that is chosen while the call is made is the one the call hears", async () => {
  const app = application();
  const before = Socket.made.length;
  const connecting = app.client.connect(PARAMS);
  const socket = await dialled(before);
  // The call is being made: the session has not welcomed its client.
  app.client.updateMic("b");
  await settle();
  assert.equal(browser.asked.length, 2);
  assert.equal(app.voices.length, 0);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  await settle();
  const voice = /** @type {Voice} */ (app.voices[0]);
  const [first] = /** @type {Track[]} */ (browser.gave[0]?.tracks);
  const [second] = /** @type {Track[]} */ (browser.gave[1]?.tracks);
  // It was made with the one there was, and given the other once it
  // was there to be given it.
  assert.equal(voice.asked.microphone, browser.gave[0]);
  assert.deepEqual(voice.heard, [[browser.gave[1], false]]);
  assert.equal(first?.readyState, "ended");
  assert.equal(second?.readyState, "live");
  assert.equal(app.client.tracks().local.audio, second);
  const mine = (/** @type {string} */ name) =>
    app.told.filter(([told, , who]) => told === name && who?.local === true).map(([, track]) => track);
  assert.deepEqual(mine("onTrackStarted"), [first, second]);
  assert.deepEqual(mine("onTrackStopped"), [first]);
  assert.equal(app.client.selectedMic, DEVICES[1]);
});

test("a session that another client has taken, or that its client has no part in for a reason it does not know, is no bot that left", async () => {
  for (const [reason, said] of [
    ["replaced", "another client came to the session in the place of this one"],
    ["unknown", "the client has no part in its session any more"],
  ]) {
    const { client, told, under, socket } = await connected();
    told.length = 0;
    socket.says({ type: "bye", reason });
    await settle();
    const [error] = under("onError");
    assert.equal(error?.data.fatal, true, reason);
    assert.equal(error?.data.error, said, reason);
    assert.deepEqual(names(told), ["onError", "onTrackStopped", "onTrackStopped", "onDisconnected"], reason);
    assert.deepEqual(under("onTransportStateChanged"), ["error", "disconnecting", "disconnected"], reason);
    assert.equal(client.state, "disconnected", reason);
  }
});

test("a microphone that is told not to be heard while its user is asked for it is not heard when it is given", async () => {
  const { client, told, voice } = await connected({ client: { enableMic: false } });
  const allows = slowly();
  told.length = 0;
  client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 1);
  client.enableMic(false);
  await settle();
  allows();
  await settle();
  await settle();
  const [track] = /** @type {Track[]} */ (browser.gave[0]?.tracks);
  // The call has it, and does not hear it.
  assert.deepEqual(voice.heard, [[browser.gave[0], false]]);
  assert.equal(voice.muted, true);
  assert.equal(track?.enabled, false);
  assert.equal(track?.readyState, "live");
  assert.equal(client.isMicEnabled, false);
  assert.deepEqual(names(told).filter((name) => name.startsWith("onTrack")), []);
  // It is heard when it is told to be, and is not asked for again.
  client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 1);
  assert.equal(track?.enabled, true);
  assert.equal(voice.muted, false);
  assert.deepEqual(names(told).filter((name) => name.startsWith("onTrack")), ["onTrackStarted"]);
});

test("a client that is let go of while its user is asked for the microphone it is to be heard with keeps none", async () => {
  const { client, told, voice } = await connected({ client: { enableMic: false } });
  const allows = slowly();
  client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 1);
  await client.disconnect();
  told.length = 0;
  allows();
  await settle();
  await settle();
  // What the browser gave too late is let go of as it comes, and
  // given to no call, and the application is told nothing of it.
  assert.equal(browser.gave[0]?.tracks[0]?.readyState, "ended");
  assert.deepEqual(voice.heard, []);
  assert.deepEqual(client.tracks(), { local: {} });
  assert.deepEqual(told, []);

  // A client that connects again asks the browser for one of its own,
  // and has it.
  browser.waits = undefined;
  const before = Socket.made.length;
  const connecting = client.connect(PARAMS);
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  assert.equal(browser.asked.length, 2);
  assert.equal(browser.gave[1]?.tracks[0]?.readyState, "live");
  assert.equal(client.isMicEnabled, true);
});

test("the microphone that was chosen is the one a client that connects again hears with, for as long as the browser has it", async () => {
  const { client, asked } = await connected();
  client.updateMic("b");
  await settle();
  await client.disconnect();

  const again = async () => {
    const before = Socket.made.length;
    const connecting = client.connect(PARAMS);
    const socket = await dialled(before);
    socket.opens();
    socket.says(WELCOMED);
    await connecting;
  };
  await again();
  assert.deepEqual(browser.asked[2].audio.deviceId, { exact: "b" });
  assert.equal(asked[1]?.options.voice.microphone, browser.gave[2]);
  assert.equal(client.selectedMic, DEVICES[1]);
  await client.disconnect();

  // It is not there any more: the browser gives its own, and that is
  // no failure to tell of. When it is there again, it is the one.
  browser.lacks.set("b", "OverconstrainedError");
  const app = /** @type {any} */ (client)._options.callbacks;
  /** @type {any[]} */
  const errors = [];
  const tells = app.onDeviceError;
  app.onDeviceError = (/** @type {any} */ error) => {
    errors.push(error);
    tells?.(error);
  };
  await again();
  assert.deepEqual(browser.asked[3].audio.deviceId, { exact: "b" });
  assert.equal("deviceId" in browser.asked[4].audio, false);
  assert.equal(asked[2]?.options.voice.microphone, browser.gave[3]);
  assert.equal(client.selectedMic, DEVICES[0]);
  assert.equal(errors.length, 0);
  await client.disconnect();
  // A browser that says it found none says the same.
  browser.lacks.set("b", "NotFoundError");
  await again();
  assert.deepEqual(browser.asked[5].audio.deviceId, { exact: "b" });
  assert.equal("deviceId" in browser.asked[6].audio, false);
  assert.equal(client.selectedMic, DEVICES[0]);
  assert.equal(errors.length, 0);
  await client.disconnect();
  browser.lacks.delete("b");
  await again();
  assert.deepEqual(browser.asked[7].audio.deviceId, { exact: "b" });
  assert.equal(client.selectedMic, DEVICES[1]);
  // One that is chosen and is not there is told of, and is no reason
  // to hear with another: the one there is goes on.
  browser.lacks.set("z", "OverconstrainedError");
  const was = client.tracks().local.audio;
  client.updateMic("z");
  await settle();
  assert.equal(browser.asked.length, 9);
  assert.equal(errors.length, 1);
  assert.equal(errors[0]?.type, "constraints");
  assert.equal(client.tracks().local.audio, was);
  assert.equal(client.selectedMic, DEVICES[1]);
  errors.length = 0;
  await client.disconnect();

  // A browser whose user says no is asked once, and the application
  // is told why.
  const denied = new Error("the user said no");
  denied.name = "NotAllowedError";
  browser.refuses = denied;
  const asks = browser.asked.length;
  await again();
  assert.equal(browser.asked.length, asks + 1);
  assert.equal(errors.length, 1);
  assert.equal(errors[0]?.type, "permissions");
  assert.equal(client.isMicEnabled, false);
});

test("a microphone the call did not take is not the one that was chosen", async () => {
  const { client, voice } = await connected();
  voice.refuses = true;
  client.updateMic("b");
  await settle();
  await client.disconnect();
  const before = Socket.made.length;
  const connecting = client.connect(PARAMS);
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  assert.equal("deviceId" in browser.asked[2].audio, false);
});

test("a microphone that is chosen while a call is made that is let go of goes to no call, nor to the one made next", async () => {
  const app = application();
  const first = Socket.made.length;
  void app.client.connect(PARAMS).catch(() => {});
  const abandoned = await dialled(first);
  // The client is let go of while its call is made, and connects
  // again at once, as an application that hangs up and calls again.
  await app.client.disconnect();
  const allows = slowly();
  const second = Socket.made.length;
  const connecting = app.client.connect(PARAMS);
  await settle();
  // The call that was let go of is made after all, and said goodbye
  // to, while the browser's user is asked for the next one's
  // microphone.
  abandoned.opens();
  abandoned.says(WELCOMED);
  await settle();
  allows();
  const socket = await dialled(second);
  // The other microphone is chosen while the next call is made: it
  // is given to that call once it is made.
  app.client.updateMic("b");
  await settle();
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  await settle();
  const voice = /** @type {Voice} */ (app.voices.at(-1));
  const chosen = browser.gave.at(-1);
  assert.deepEqual(chosen?.tracks[0]?.device, "b");
  assert.deepEqual(voice.heard, [[chosen, false]]);
  assert.equal(chosen?.tracks[0]?.readyState, "live");
  assert.equal(app.client.tracks().local.audio, chosen?.tracks[0]);
  assert.deepEqual(abandoned.said.at(-1), { type: "bye" });
});

test("a microphone the browser ended is asked for again when it is to be heard", async () => {
  const { client, voice } = await connected();
  const [first] = /** @type {Track[]} */ (browser.gave[0]?.tracks);
  // Its device was taken out, or the page's leave to use it was taken
  // back: the browser ends its track.
  first?.stop();
  client.enableMic(false);
  await settle();
  assert.equal(client.isMicEnabled, false);
  client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 2);
  assert.deepEqual(voice.heard, [[browser.gave[1], false]]);
  assert.equal(client.isMicEnabled, true);
});

test("a microphone that is heard already, and is told to be heard, is told of no more", async () => {
  const { client, told } = await connected();
  told.length = 0;
  client.enableMic(true);
  await settle();
  assert.deepEqual(told, []);
  assert.equal(browser.asked.length, 1);
});

test("before there is a call, the track of the microphone is enabled as far as it is to be heard", async () => {
  const app = application();
  const allows = slowly();
  // Its user is asked, and the application says meanwhile that it is
  // not to be heard.
  const looking = app.client.initDevices();
  await settle();
  app.client.enableMic(false);
  await settle();
  allows();
  await looking;
  const local = () => app.client.tracks().local.audio;
  assert.equal(local()?.enabled, false);
  // Another, chosen while it is not to be heard, is not either.
  app.client.updateMic("b");
  await settle();
  assert.equal(local(), browser.gave[1]?.tracks[0]);
  assert.equal(local()?.enabled, false);
  app.client.enableMic(true);
  await settle();
  assert.equal(local()?.enabled, true);
  app.client.enableMic(false);
  await settle();
  assert.equal(local()?.enabled, false);
  // Nothing is told of tracks before there is a call.
  assert.deepEqual(names(app.told).filter((name) => name.startsWith("onTrack")), []);
});

test("a microphone that is chosen while a call is made that is not made is let go of", async () => {
  const why = new Refused("token", "this is no client token");
  let fails = () => {};
  /** @type {Promise<void>} */
  const failing = new Promise((resolve) => {
    fails = () => resolve(undefined);
  });
  const app = application({
    transport: {
      call: async () => {
        await failing;
        throw why;
      },
    },
  });
  const connecting = app.client.connect(PARAMS);
  void connecting.catch(() => {});
  await settle();
  app.client.updateMic("b");
  await settle();
  assert.equal(browser.asked.length, 2);
  fails();
  await assert.rejects(connecting, (error) => error === why);
  await settle();
  await settle();
  for (const stream of browser.gave) {
    assert.equal(stream.tracks[0]?.readyState, "ended");
  }
  assert.equal(app.client.state, "disconnected");
});

test("a state the transport is in is not told again", async () => {
  const { transport, under } = application();
  // Pipecat's client says what its transport is while it starts a
  // session, as often as it starts one.
  transport.state = "authenticating";
  transport.state = "authenticating";
  assert.deepEqual(under("onTransportStateChanged"), ["authenticating"]);
});

test("a client that connects again while its user is still asked for the microphone of the call it let go of asks again, and once", async () => {
  const app = application();
  const first = slowly();
  void app.client.initDevices();
  await settle();
  assert.equal(browser.asked.length, 1);
  await app.client.disconnect();
  // The application connects again while the browser's question for
  // the one before is still up.
  const second = slowly();
  const before = Socket.made.length;
  const connecting = app.client.connect(PARAMS);
  await settle();
  assert.equal(browser.asked.length, 2);
  // The first question is answered: what it gave is let go of.
  first();
  await settle();
  await settle();
  assert.equal(browser.gave[0]?.tracks[0]?.readyState, "ended");
  // The call is still waiting for its own, which is the one that is
  // asked for.
  app.client.enableMic(true);
  await settle();
  assert.equal(browser.asked.length, 2);
  second();
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  assert.equal(browser.asked.length, 2);
  assert.equal(app.asked[0]?.options.voice.microphone, browser.gave[1]);
  assert.equal(browser.gave[1]?.tracks[0]?.readyState, "live");
  assert.equal(app.client.isMicEnabled, true);
});

test("a microphone that came for a call that was let go of takes nothing from the call after it", async () => {
  const { client } = await connected({ client: { enableMic: false } });
  const first = slowly();
  client.enableMic(true);
  await settle();
  await client.disconnect();
  // The next call asks for a microphone of its own and is made with
  // it, while the question of the one before is still up.
  browser.waits = undefined;
  const before = Socket.made.length;
  const connecting = client.connect(PARAMS);
  const socket = await dialled(before);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  const voice = /** @type {any} */ (client.transport)._voice;
  const [mine] = /** @type {Track[]} */ (browser.gave[0]?.tracks);
  first();
  await settle();
  await settle();
  // What came late is let go of, and the call's own goes on.
  assert.equal(browser.gave[1]?.tracks[0]?.readyState, "ended");
  assert.equal(mine?.readyState, "live");
  assert.equal(client.tracks().local.audio, mine);
  assert.deepEqual(voice.heard, []);
  assert.equal(client.isMicEnabled, true);
});

test("a microphone that is chosen while a call is made is given to no call that is made after that one was let go of", async () => {
  const app = application();
  const first = Socket.made.length;
  void app.client.connect(PARAMS).catch(() => {});
  const abandoned = await dialled(first);
  // Another is chosen while the call is made, and the client is let
  // go of and connects again before that call is made.
  app.client.updateMic("b");
  await settle();
  await app.client.disconnect();
  const second = Socket.made.length;
  const connecting = app.client.connect(PARAMS);
  const socket = await dialled(second);
  socket.opens();
  socket.says(WELCOMED);
  await connecting;
  const voice = /** @type {Voice} */ (app.voices.at(-1));
  const mine = app.client.tracks().local.audio;
  // The call that was let go of is made after all, and said goodbye
  // to: the microphone chosen for it goes to no call.
  abandoned.opens();
  abandoned.says(WELCOMED);
  await settle();
  await settle();
  assert.deepEqual(voice.heard, []);
  assert.equal(browser.gave[1]?.tracks[0]?.device, "b");
  assert.equal(browser.gave[1]?.tracks[0]?.readyState, "ended");
  assert.equal(app.client.tracks().local.audio, mine);
  assert.equal(/** @type {Track | undefined} */ (mine)?.readyState, "live");
  assert.deepEqual(abandoned.said.at(-1), { type: "bye" });
});

test("the package says the version it has", () => {
  const manifest = JSON.parse(readFileSync(join(import.meta.dirname, "../package.json"), "utf8"));
  assert.equal(VERSION, manifest.version);
});
