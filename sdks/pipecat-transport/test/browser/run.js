// @ts-check
// Pipecat's client on the transport of this package, in a browser,
// against a daemon: what an application sees that calls a Waveport
// daemon over the daemon's own signalling.
//
//   node test/browser/run.js --daemon <stand_in> [--chrome <chrome>] [--notes] [--only <words>]
//   node test/browser/run.js --can-run
//
// The client is `@pipecat-ai/client-js` as it is published, and the
// transport is `src/index.js`: `app.js` is all there is of a page,
// bundled here with esbuild as an application's build would. It is
// served from another address than the daemon's, as an application is.
//
// The daemon is `apps/waveportd/examples/stand_in.rs`, the real daemon
// with stand-ins for its providers, and the browser a Chrome that is
// driven over its pipe (`sdks/js/test/support/browser.js`): no sound is
// made, no microphone is opened, and nothing beyond this machine is
// asked for anything. What the application is held to is what it is
// held to with the transport of Pipecat's own
// (`sdks/js/test/support/pipecat.js`), and then what only this
// transport does: a call that comes back, one that goes another way,
// and a client that leaves its session and returns to it.
//
// `--notes` prints what the page wrote to its console, `--only` runs
// the steps whose names have `<words>` in them, and `--can-run` says
// whether there is what the test needs and runs nothing.

import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

import { build } from "esbuild";

import { Chrome, NODE, calledAt, chrome, daemon } from "../../../js/test/support/browser.js";
import {
  Application,
  QUESTION,
  RTVI,
  SAID_BY_AN_AGENT,
  WRITTEN,
  follows,
  hasSessions,
  makes,
  served,
} from "../../../js/test/support/pipecat.js";

/** How long the whole of it may take. */
const ALL_WITHIN = 240_000;

const { values: asked } = parseArgs({
  options: {
    daemon: { type: "string" },
    chrome: { type: "string" },
    notes: { type: "boolean" },
    only: { type: "string" },
    "can-run": { type: "boolean" },
  },
});

/** Where the package is, and the client it is a transport of. */
const HERE = join(import.meta.dirname, "../..");
const CLIENT = "@pipecat-ai/client-js";

/** Where the page serves `worklet.js` of the client of the session. */
const WORKLET = "/audio/worklet.js";

/** Who answers that a client is ready: the mapping is done in the page. */
const LIBRARY = "@waveport/pipecat-transport";

/** The version of `name` that is installed. @param {string} name */
function installed(name) {
  return JSON.parse(readFileSync(join(HERE, "node_modules", name, "package.json"), "utf8")).version;
}

/**
 * The page, bundled as an application's build would bundle it, at an
 * address of its own.
 */
async function page() {
  const bundled = await build({
    entryPoints: [join(HERE, "test/browser/app.js")],
    bundle: true,
    format: "esm",
    platform: "browser",
    write: false,
    logLevel: "silent",
  });
  const script = bundled.outputFiles[0]?.contents;
  assert.ok(script !== undefined, "the page was not bundled");
  return served({
    "/": ["text/html; charset=utf-8", await readFile(join(HERE, "test/browser/index.html"))],
    "/app.js": ["text/javascript; charset=utf-8", script],
    // What a call over a WebSocket plays and hears with is fetched by
    // the browser itself, and this bundler leaves it behind: the page
    // serves it, as an application has to, and its transport is told
    // where.
    [WORKLET]: ["text/javascript; charset=utf-8", await readFile(join(HERE, "../js/src/worklet.js"))],
  });
}

/**
 * Keeps what the page asks the daemon (`window.asked`: how, where and
 * what was answered), every call it makes (`window.peers`) with what
 * it says on it (`window.calls`), what it says on a WebSocket
 * (`window.said`), and how often it asks for a microphone
 * (`window.microphones`). Where `window.ways` is `"none"`, no way is
 * left to a call that is offered: what the daemon answered is taken
 * with none of the ways it named.
 */
const KEEPS_WHAT_IS_ASKED = `(() => {
  window.asked = [];
  window.peers = [];
  window.calls = [];
  window.said = [];
  window.microphones = 0;
  const devices = navigator.mediaDevices;
  if (devices !== undefined) {
    const microphone = devices.getUserMedia;
    devices.getUserMedia = function (asked) {
      window.microphones += 1;
      return microphone.call(this, asked);
    };
  }
  const asks = window.fetch;
  window.fetch = async function (at, how) {
    // What is asked is given as an address and how, or as one thing
    // that holds both.
    const whole = at instanceof Request ? at : undefined;
    const answered = await asks.call(this, at, how);
    const { pathname } = new URL(whole?.url ?? String(at), location.href);
    window.asked.push({ method: how?.method ?? whole?.method ?? "GET", path: pathname, status: answered.status });
    return answered;
  };
  const Peer = window.RTCPeerConnection;
  window.RTCPeerConnection = class extends Peer {
    constructor(...of) {
      super(...of);
      window.peers.push(this);
    }
  };
  const send = WebSocket.prototype.send;
  WebSocket.prototype.send = function (data) {
    if (typeof data === "string") {
      window.said.push(JSON.parse(data));
    }
    return send.call(this, data);
  };
  const makes = Peer.prototype.createDataChannel;
  Peer.prototype.createDataChannel = function (...of) {
    const channel = makes.apply(this, of);
    const call = { said: [] };
    window.calls.push(call);
    const says = channel.send;
    channel.send = function (data) {
      if (typeof data === "string") {
        call.said.push(JSON.parse(data));
      }
      return says.call(this, data);
    };
    return channel;
  };
  const takes = Peer.prototype.setRemoteDescription;
  Peer.prototype.setRemoteDescription = function (answer) {
    if (window.ways !== "none" || typeof answer?.sdp !== "string") {
      return takes.call(this, answer);
    }
    const kept = answer.sdp.split("\\r\\n").filter((line) => !line.startsWith("a=candidate:"));
    return takes.call(this, { type: answer.type, sdp: kept.join("\\r\\n") });
  };
})()`;

/**
 * How a client starts a session at the daemon itself and connects to
 * it: the daemon answers with the token, and is where the session is.
 *
 * @param {string} address
 */
const started = (address) => `window.app.client.startBotAndConnect({
  endpoint: ${JSON.stringify(`${address}/v1/sessions`)},
  requestData: { agent: "desk" },
})`;

/**
 * What the page asked the daemon: how, where and what was answered.
 *
 * @param {import("../../../js/test/support/browser.js").Browser} browser
 * @returns {Promise<[string, string, number][]>}
 */
async function asks(browser) {
  /** @type {{ method: string, path: string, status: number }[]} */
  const all = await browser.does("window.asked");
  return all.map(({ method, path, status }) => [method, path.replace(/^(\/v1\/webrtc\/)[0-9a-f]+$/, "$1(call)"), status]);
}

/**
 * The tracks the application was told of, as they began and stopped:
 * what was told, and whether the track is the application's own.
 *
 * @param {Application} app
 * @param {number} [since] How much it had been told before.
 * @returns {Promise<[string, boolean][]>}
 */
function tracks(app, since = 0) {
  return app.browser.does(
    `window.app.told.slice(${since}).filter(([name]) => name.startsWith("onTrack")).map(([name, , local]) => [name, local])`,
  );
}

/**
 * The agent was heard on a call: sound arrived on it that was not
 * silence, and the application had it to play.
 *
 * @param {import("../../../js/test/support/browser.js").Browser} browser
 */
async function wasHeardOnACall(browser) {
  const heard = await browser.does(`(async () => {
    const stats = await window.peers.at(-1).getStats();
    for (const one of stats.values()) {
      if (one.type === "inbound-rtp" && one.kind === "audio") {
        return { packets: one.packetsReceived, energy: one.totalAudioEnergy };
      }
    }
    return undefined;
  })()`);
  assert.ok(heard !== undefined && heard.packets > 10 && heard.energy > 0, JSON.stringify(heard));
  assert.ok((await browser.does("window.app.loudest")) > 0, "the application was given silence to play");
}

/**
 * A call that is spoken, by a client that starts its session at the
 * daemon itself: nothing says what the call is made over, and it is
 * made over WebRTC, which gets through here.
 *
 * @param {Application} app
 * @param {string} address
 */
async function spoken(app, address) {
  const { browser } = app;
  await browser.does("window.app.begin({ mic: true })");
  const ready = await app.comes(started(address), "a session, and a call to it");
  await app.isReady(ready, LIBRARY);
  // An application reaches its transport through its client.
  assert.equal(await browser.does("window.app.client.transport.over"), "webrtc");
  assert.equal(await browser.does("window.app.client.transport.state"), "ready");
  await app.wasGreeted();
  await wasHeardOnACall(browser);
  // The recording asks, and what was recognised of it is told as it
  // is and as the older message has it.
  await browser.until(app.told("onUserStoppedSpeaking"), "the end of the question");
  await app.wasAnsweredAndLeft(address);
  const { inputs, transcripts } = await app.turns();
  assert.equal(inputs.at(-1)?.text, QUESTION, JSON.stringify(inputs));
  assert.equal(inputs.at(-1)?.input_type, "transcription");
  assert.equal(transcripts.at(-1)?.text, QUESTION, JSON.stringify(transcripts));
  // The application was given its own track and the agent's, and both
  // were over with the call.
  assert.deepEqual(await tracks(app), [
    ["onTrackStarted", true],
    ["onTrackStarted", false],
    ["onTrackStopped", false],
    ["onTrackStopped", true],
  ]);
  assert.equal(await browser.does("window.microphones"), 1);
  // The session was made and one call offered, and nobody told the
  // daemon that the far end is gone: the agent ended the session.
  assert.deepEqual(await asks(browser), [
    ["POST", "/v1/sessions", 201],
    ["POST", "/v1/webrtc", 201],
  ]);
  // The page said where in the call's audio it had played to as it
  // played, and never back: more than once for a response that lasts,
  // since a session that is interrupted has to know how far its far
  // end had heard.
  /** @type {{ type: string, ts?: number }[][]} */
  const said = await browser.does("window.calls.map((call) => call.said)");
  assert.equal(said.length, 1);
  assert.equal(said[0]?.[0]?.type, "hello");
  const played = (said[0] ?? []).filter((message) => message.type === "played_rtp");
  assert.ok(played.length >= 8, `where it had played to was said ${played.length} times`);
  // Nothing of it went over a WebSocket.
  assert.deepEqual(await browser.does("window.said"), []);
}

/**
 * A page that was given a client token, as the page of an application
 * is whose own server made the session. Its call drops, as the client
 * sees it, and the client comes back to its session on another call by
 * itself: the application is told of the track of the new call, and
 * nothing else. It writes there, and is answered.
 *
 * @param {Application} app
 * @param {string} address
 */
async function dropped(app, address) {
  const { browser } = app;
  const { session: named, token } = await makes(address);
  await browser.does("window.app.begin({ mic: false })");
  const connects = `window.app.client.connect({ url: ${JSON.stringify(address)}, token: ${JSON.stringify(token)} })`;
  const ready = await app.comes(connects, "a call");
  await app.isReady(ready, LIBRARY);
  await app.wasGreeted();
  // It is on the session its token was made for, and asked for no
  // microphone.
  const [session] = await hasSessions(address, 1);
  assert.equal(session.session, named);
  assert.equal(await browser.does("window.microphones"), 0);
  assert.deepEqual(await tracks(app), [["onTrackStarted", false]]);

  // The agent was heard out first: a session cuts what it is saying
  // where it was heard when its call drops, and says it again.
  const before = (await app.names()).length;
  await browser.does(`(() => {
    window.before = window.app.transport.client.welcome;
    window.app.transport.client.reconnect();
  })()`);
  await browser.until(
    `window.app.transport.client?.status === "open" && window.app.transport.client.welcome !== window.before
      && window.peers.length === 2 && window.peers[1].connectionState === "connected"`,
    "the call again",
  );
  const back = await browser.does("(({ resumed, session }) => ({ resumed, session }))(window.app.transport.client.welcome)");
  assert.deepEqual(back, { resumed: true, session: named });
  assert.deepEqual(
    (await hasSessions(address, 1)).map((one) => one.session),
    [named],
  );
  assert.equal(await browser.does("window.app.client.state"), "ready");
  // The application is told that the track it played is over and of
  // the one of the new call. Nothing the agent said is told again,
  // and it is not connected or ready a second time: it never was not.
  await browser.until(`window.app.told.slice(${before}).some(([name]) => name === "onTrackStarted")`, "the new track");
  await new Promise((resolve) => setTimeout(resolve, 300));
  const since = (await app.names()).slice(before);
  assert.deepEqual(
    since.filter((name) => SAID_BY_AN_AGENT.includes(name)),
    [],
    JSON.stringify(since),
  );
  assert.deepEqual(since, ["onTrackStopped", "onTrackStarted"]);
  assert.deepEqual(await tracks(app, before), [
    ["onTrackStopped", false],
    ["onTrackStarted", false],
  ]);

  // What it writes is a turn, told back by the id of what it sent and
  // not as something that was recognised.
  const id = await browser.does(`window.app.client.sendText(${JSON.stringify(WRITTEN)})`);
  await app.wasAnsweredAndLeft(address);
  const { inputs, transcripts } = await app.turns();
  assert.equal(inputs.length, 1, JSON.stringify(inputs));
  assert.equal(inputs[0].text, WRITTEN);
  assert.equal(inputs[0].input_type, "chat");
  assert.equal(inputs[0].msg_id, id);
  assert.deepEqual(transcripts, []);
  // Each call was offered once and answered.
  assert.deepEqual(await asks(browser), [
    ["POST", "/v1/webrtc", 201],
    ["POST", "/v1/webrtc", 201],
  ]);
}

/**
 * A call that does not get through: the daemon answers the offer, and
 * none of the ways it names is left. The client is given less than a
 * second for a call to be there, and makes it over a WebSocket, with
 * the token it has. The application is given the agent's voice to play
 * as it is on a call, and is told the same.
 *
 * @param {Application} app
 * @param {string} address
 */
async function unreached(app, address) {
  const { browser } = app;
  await browser.does(`(() => {
    window.ways = "none";
    window.app.begin({ mic: true, transport: { worklet: ${JSON.stringify(WORKLET)}, client: { callWithinMs: 800 } } });
  })()`);
  const ready = await app.comes(started(address), "a session, and a line to it");
  await app.isReady(ready, LIBRARY);
  assert.equal(await browser.does("window.app.client.transport.over"), "websocket");
  await app.wasGreeted();
  // No call carries it, and the application has it to play all the same.
  assert.ok((await browser.does("window.app.loudest")) > 0, "the application was given silence to play");
  // The recording went on while the call was waited for, and the
  // question is in it after three seconds.
  await browser.until(app.told("onUserStoppedSpeaking"), "the end of the question");
  await app.wasAnsweredAndLeft(address);
  const { inputs } = await app.turns();
  assert.equal(inputs.at(-1)?.text, QUESTION, JSON.stringify(inputs));
  assert.deepEqual(await tracks(app), [
    ["onTrackStarted", true],
    ["onTrackStarted", false],
    ["onTrackStopped", false],
    ["onTrackStopped", true],
  ]);
  // One microphone, which went from the call that was not made to the
  // line that was.
  assert.equal(await browser.does("window.microphones"), 1);
  // A call was offered first, and nothing was said on it. The daemon
  // was told that nobody comes for it, where it said the call is.
  assert.deepEqual(await browser.does("window.calls"), [{ said: [] }]);
  assert.deepEqual(await asks(browser), [
    ["POST", "/v1/sessions", 201],
    ["POST", "/v1/webrtc", 201],
    ["DELETE", "/v1/webrtc/(call)", 200],
  ]);
  // The hello went over the line, and the page said what it played as
  // it played it.
  /** @type {{ type: string }[]} */
  const said = await browser.does("window.said.map(({ type }) => ({ type }))");
  assert.equal(said[0]?.type, "hello");
  assert.ok(said.filter((message) => message.type === "played").length >= 8, JSON.stringify(said));
}

/**
 * Keys that are pressed are a turn of keys, as a telephone's are, on
 * the session whose token the daemon's own answer names.
 *
 * @param {Application} app
 * @param {string} address
 */
async function pressed(app, address) {
  const { browser } = app;
  const { session: named, token } = await makes(address);
  await browser.does("window.app.begin({ mic: false })");
  const connects = `window.app.client.connect({ url: ${JSON.stringify(address)}, client_token: ${JSON.stringify(token)} })`;
  const ready = await app.comes(connects, "a call");
  await app.isReady(ready, LIBRARY);
  await app.wasGreeted();
  await hasSessions(address, 1);
  const followed = follows(address, named, '"keys_committed"');
  await browser.does(`window.app.client.sendDTMF("12#")`);
  // The hash ends what was keyed, and is no part of it.
  assert.match(await followed, /"kind":"keys_committed"[^\n]*"keys":"12"/);
  await app.wasAnsweredAndLeft(address);
  // Keys are not words: nothing is told of them as of something said.
  assert.deepEqual((await app.turns()).inputs, []);
}

/**
 * A client that has its bot leave is told that it left. One that
 * leaves by itself is not, and its session is over all the same.
 *
 * @param {Application} app
 * @param {string} address
 */
async function dismissed(app, address) {
  const { browser } = app;
  await browser.does("window.app.begin({ mic: false })");
  await app.isReady(await app.comes(started(address), "a call"), LIBRARY);
  await app.wasGreeted();
  await hasSessions(address, 1);
  await browser.does("window.app.client.disconnectBot()");
  await browser.until(app.told("onDisconnected"), "the end of the call");
  let order = await app.names();
  assert.ok(order.indexOf("onBotDisconnected") >= 0, JSON.stringify(order));
  assert.ok(order.indexOf("onBotDisconnected") < order.indexOf("onDisconnected"), JSON.stringify(order));
  assert.deepEqual(await app.tellings("onError"), []);
  assert.equal(await browser.does("window.app.client.state"), "disconnected");
  await hasSessions(address, 0);

  await browser.does("window.app.begin({ mic: false })");
  await app.isReady(await app.comes(started(address), "a call"), LIBRARY);
  await app.wasGreeted();
  await hasSessions(address, 1);
  await app.comes("window.app.client.disconnect()", "the end of the call");
  order = await app.names();
  assert.equal(order.filter((name) => name === "onDisconnected").length, 1, JSON.stringify(order));
  assert.equal(order.includes("onBotDisconnected"), false, JSON.stringify(order));
  assert.deepEqual(await app.tellings("onError"), []);
  assert.equal(await browser.does("window.app.client.state"), "disconnected");
  await hasSessions(address, 0);
  // It took the end of neither call for a network that failed: it
  // made no other. Each goodbye was said on the call and where the
  // call was offered, since one on a call can be lost with the call,
  // and the one that came second was answered as the first: a browser
  // shows whoever looks every request that was not.
  await new Promise((resolve) => setTimeout(resolve, 1_500));
  assert.deepEqual(await asks(browser), [
    ["POST", "/v1/sessions", 201],
    ["POST", "/v1/webrtc", 201],
    ["DELETE", "/v1/webrtc/(call)", 200],
    ["POST", "/v1/sessions", 201],
    ["POST", "/v1/webrtc", 201],
    ["DELETE", "/v1/webrtc/(call)", 200],
  ]);
}

/**
 * A client that wants no microphone asks the browser for none, and the
 * agent greets a far end that sends nothing. When the application has
 * the microphone heard, the browser is asked, the call sends it from
 * then on, and the question in the recording is heard.
 *
 * @param {Application} app
 * @param {string} address
 */
async function later(app, address) {
  const { browser } = app;
  await browser.does("window.app.begin({ mic: false })");
  await app.isReady(await app.comes(started(address), "a call"), LIBRARY);
  await app.wasGreeted();
  assert.equal(await browser.does("window.microphones"), 0);
  assert.equal(await browser.does("window.app.client.isMicEnabled"), false);
  await browser.does("window.app.client.enableMic(true)");
  await browser.until(app.told("onTrackStarted", 2), "the microphone");
  assert.equal(await browser.does("window.microphones"), 1);
  assert.equal(await browser.does("window.app.client.isMicEnabled"), true);
  await browser.until(app.told("onUserStoppedSpeaking"), "the end of the question");
  await app.wasAnsweredAndLeft(address);
  const { inputs } = await app.turns();
  assert.equal(inputs.at(-1)?.text, QUESTION, JSON.stringify(inputs));
  // One call, with nothing agreed anew for the microphone.
  assert.equal(await browser.does("window.peers.length"), 1);
}

/**
 * A client that was made to keep its session disconnects, and the
 * session goes on without it. Another client comes back to it with
 * where the first was, is told nothing again of what the agent said
 * before, and is answered there.
 *
 * @param {Application} app
 * @param {string} address
 */
async function returned(app, address) {
  const { browser } = app;
  const { session: named, token } = await makes(address);
  await browser.does("window.app.begin({ mic: false, transport: { keepsSession: true } })");
  const connects = `window.app.client.connect({ url: ${JSON.stringify(address)}, token: ${JSON.stringify(token)} })`;
  await app.isReady(await app.comes(connects, "a call"), LIBRARY);
  await app.wasGreeted();
  await app.comes("window.app.client.disconnect()", "the end of the call");
  assert.equal(await browser.does("window.app.client.state"), "disconnected");
  const order = await app.names();
  assert.equal(order.includes("onBotDisconnected"), false, JSON.stringify(order));
  // The session is there, and nobody told the daemon to end its call.
  assert.deepEqual(
    (await hasSessions(address, 1)).map((one) => one.session),
    [named],
  );
  assert.deepEqual(await asks(browser), [["POST", "/v1/webrtc", 201]]);

  // Where the first client was is what the second connects with.
  await browser.does(`(() => {
    window.resume = window.app.client.transport.resume;
    window.app.begin({ mic: false });
  })()`);
  assert.equal(await browser.does("typeof window.resume?.token"), "string");
  const returns = `window.app.client.connect({ url: ${JSON.stringify(address)}, resume: window.resume })`;
  await app.isReady(await app.comes(returns, "a call to the session there was"), LIBRARY);
  const back = await browser.does("(({ resumed, session }) => ({ resumed, session }))(window.app.transport.client.welcome)");
  assert.deepEqual(back, { resumed: true, session: named });
  await new Promise((resolve) => setTimeout(resolve, 300));
  const since = await app.names();
  assert.deepEqual(
    since.filter((name) => SAID_BY_AN_AGENT.includes(name)),
    [],
    JSON.stringify(since),
  );
  await browser.does(`window.app.client.sendText(${JSON.stringify(WRITTEN)})`);
  await app.wasAnsweredAndLeft(address);
  const { inputs } = await app.turns();
  assert.equal(inputs.length, 1, JSON.stringify(inputs));
  assert.equal(inputs[0].text, WRITTEN);
}

async function main() {
  const program = chrome(asked.chrome);
  if (asked["can-run"] === true) {
    const node = Number(process.versions.node.split(".")[0]);
    if (node < NODE) {
      console.error(`this is Node ${process.versions.node}: the test needs ${NODE} or later`);
      process.exitCode = 1;
    }
    if (program === undefined) {
      console.error("there is no Chrome here: --chrome, or CHROME_BIN, names one");
      process.exitCode = 1;
    }
    return;
  }
  if (asked.daemon === undefined || !existsSync(asked.daemon)) {
    throw new Error("--daemon names the stand-in daemon, which `cargo build -p waveportd --example stand_in` makes");
  }
  if (program === undefined) {
    throw new Error("there is no Chrome here: --chrome, or CHROME_BIN, names one");
  }
  console.log(`${CLIENT} ${installed(CLIENT)} on ${LIBRARY}`);
  const folder = await mkdtemp(join(tmpdir(), "waveport-transport-"));
  /** @type {import("../../../js/test/support/browser.js").Started | undefined} */
  let served_by;
  /** @type {Chrome | undefined} */
  let browser;
  /** @type {{ address: string, close: () => Promise<void> } | undefined} */
  let at;
  /** What the page asked of anybody but this machine. @type {string[]} */
  const elsewhere = [];
  const late = setTimeout(() => {
    console.error(`the test took longer than ${ALL_WITHIN / 1000} s`);
    process.exit(1);
  }, ALL_WITHIN);
  try {
    const pages = await page();
    at = pages;
    const question = join(folder, "question.wav");
    // The daemon is told of the page's address: a page from anywhere
    // else may ask it nothing.
    const more = `allowed_origins = ["${pages.address}"]\n${calledAt("127.0.0.1")}`;
    const { address, ...begun } = await daemon(asked.daemon, question, more);
    served_by = begun;
    // No name leads anywhere: what the page asks is asked of this
    // machine, or of nobody.
    const driven = new Chrome(program, join(folder, "profile"), question, [
      "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
    ]);
    browser = driven;
    const app = new Application(driven, "window.app");
    driven.shows = app.shown;
    await driven.open(KEEPS_WHAT_IS_ASKED);
    driven.on("Network.requestWillBeSent", ({ request }) => {
      const to = new URL(request.url);
      if (to.hostname !== "127.0.0.1" && to.protocol !== "data:" && to.protocol !== "blob:") {
        elsewhere.push(to.origin);
      }
    });
    await driven.ask("Network.enable");
    /** @type {[string, () => Promise<void>][]} */
    const steps = [
      ["a call that is spoken", () => spoken(app, address)],
      ["a call that drops, is come back to and is written to", () => dropped(app, address)],
      ["a call that does not get through, and is made over a WebSocket", () => unreached(app, address)],
      ["keys that are pressed", () => pressed(app, address)],
      ["a bot that is told to leave, and a client that leaves", () => dismissed(app, address)],
      ["a client that listens first, and has its microphone heard later", () => later(app, address)],
      ["a client that leaves its session, and one that returns to it", () => returned(app, address)],
    ];
    for (const [name, step] of steps) {
      if (asked.only !== undefined && !name.includes(asked.only)) {
        continue;
      }
      // Every step is a page of its own, as an application that is
      // opened again is.
      await driven.goes(`${pages.address}/`);
      assert.equal(await driven.does("window.app.speaks"), RTVI);
      const began = Date.now();
      await step();
      console.log(`ok  ${name} (${Date.now() - began} ms)`);
    }
    // Nothing went wrong on the page, and it asked nobody but this
    // machine anything: this transport brings nothing that would.
    const wrong = driven.noted.filter((line) => /^(thrown|error)/.test(line));
    assert.deepEqual(wrong, []);
    assert.deepEqual([...new Set(elsewhere)], []);
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    // Where the page was, for whoever reads this.
    const shown = await browser?.does(`JSON.stringify(${browser.shows}, null, 1)`).catch(() => undefined);
    console.error(`--- the page was at ---\n${shown ?? ""}`);
    console.error(`--- the daemon said ---\n${served_by?.said.join("") ?? ""}`);
    process.exitCode = 1;
  } finally {
    clearTimeout(late);
    if (asked.notes === true) {
      console.log(browser?.noted.join("\n") ?? "");
    }
    await browser?.close();
    served_by?.child.kill("SIGTERM");
    await at?.close();
    for (let tries = 0; tries < 10 && existsSync(folder); tries += 1) {
      await rm(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }).catch(() => {});
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
}

await main();
