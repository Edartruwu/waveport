// The stock client of Pipecat's in a browser, against a daemon: what an
// application that was written for a Pipecat server sees of a Waveport
// daemon when it is given the daemon's address and nothing else.
//
//   node test/run.js --daemon <stand_in> [--chrome <chrome>] [--notes] [--only <words>]
//   node test/run.js --can-run
//
// The client is `@pipecat-ai/client-js` with
// `@pipecat-ai/small-webrtc-transport`, as published: `page/stock.js`
// is all there is of a page, bundled here with esbuild as an
// application's build would. It is served from another address than
// the daemon's, as an application is, so the daemon answers a page from
// elsewhere that it was told of.
//
// The daemon is `apps/waveportd/examples/stand_in.rs`, the real daemon
// with stand-ins for its providers, and the browser a Chrome that is
// driven over its pipe (`sdks/js/test/support/browser.js`): no sound is
// made, no microphone is opened, and nothing beyond this machine is
// asked for anything. The browser is told that no name leads anywhere,
// so that what the client's packages would ask elsewhere of their own
// accord is not asked, and what they tried is counted.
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

import { Chrome, NODE, calledAt, chrome, daemon } from "../../js/test/support/browser.js";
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
} from "../../js/test/support/pipecat.js";

/** How long the whole of it may take. */
const ALL_WITHIN = 180_000;

const { values: asked } = parseArgs({
  options: {
    daemon: { type: "string" },
    chrome: { type: "string" },
    notes: { type: "boolean" },
    only: { type: "string" },
    "can-run": { type: "boolean" },
  },
});

/** Where the package is, and the packages it is a test of. */
const HERE = join(import.meta.dirname, "..");
const CLIENT = "@pipecat-ai/client-js";
const TRANSPORT = "@pipecat-ai/small-webrtc-transport";

/** The version of `name` that is installed. */
function installed(name) {
  return JSON.parse(readFileSync(join(HERE, "node_modules", name, "package.json"), "utf8")).version;
}

/**
 * The page, bundled as an application's build would bundle it, at an
 * address of its own.
 */
async function page() {
  const bundled = await build({
    entryPoints: [join(HERE, "page/stock.js")],
    bundle: true,
    format: "esm",
    platform: "browser",
    write: false,
    logLevel: "silent",
  });
  return served({
    "/": ["text/html; charset=utf-8", await readFile(join(HERE, "page/index.html"))],
    "/stock.js": ["text/javascript; charset=utf-8", bundled.outputFiles[0].contents],
  });
}

/**
 * Keeps what the page asks the daemon (`window.asked`: how, where, what
 * was answered, and what an offer said of a call there was), and every
 * call it makes (`window.peers`).
 */
const KEEPS_WHAT_IS_ASKED = `(() => {
  window.asked = [];
  window.peers = [];
  const asks = window.fetch;
  window.fetch = async function (at, how) {
    // What is asked is given as an address and how, or as one thing
    // that holds both.
    const whole = at instanceof Request ? at : undefined;
    const body = whole === undefined ? how?.body : await whole.clone().text();
    const answered = await asks.call(this, at, how);
    const { pathname, search } = new URL(whole?.url ?? String(at), location.href);
    let said;
    try {
      said = JSON.parse(body);
    } catch {
      said = undefined;
    }
    window.asked.push({
      method: how?.method ?? whole?.method ?? "GET",
      path: pathname + search,
      status: answered.status,
      call: said?.pc_id ?? null,
      restart: said?.restart_pc ?? null,
    });
    return answered;
  };
  const Peer = window.RTCPeerConnection;
  window.RTCPeerConnection = class extends Peer {
    constructor(...of) {
      super(...of);
      window.peers.push(this);
    }
  };
})()`;

/** What the page asked the daemon: how, where and what was answered. */
const asks = (browser) => browser.does("window.asked");

/**
 * The agent was heard: sound arrived on the call, and was not silence.
 *
 * @param {Chrome} browser
 */
async function wasHeard(browser) {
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
}

/**
 * The client took the end of its call for what it was, and not for a
 * network that failed: it let go of its call, and made no other.
 *
 * @param {Chrome} browser
 * @param {number} offers How many offers it had made by then.
 */
async function calledNoMore(browser, offers) {
  await new Promise((resolve) => setTimeout(resolve, 2_500));
  const offered = (await asks(browser)).filter((one) => one.method === "POST" && one.path.includes("/api/offer"));
  assert.equal(offered.length, offers, JSON.stringify(offered));
}

/**
 * A call that is spoken, at the address a client is given when it is
 * given one: the daemon has one agent, and nobody need say which.
 *
 * @param {Application} app
 * @param {string} address
 */
async function spoken(app, address) {
  const { browser } = app;
  await browser.does("window.stock.begin({ mic: true })");
  const offered = `window.stock.client.connect({
    webrtcRequestParams: { endpoint: ${JSON.stringify(`${address}/api/offer`)} },
  })`;
  const ready = await app.comes(offered, "a call");
  await app.isReady(ready, "waveport");
  await app.wasGreeted();
  await wasHeard(browser);
  // The recording asks, and what was recognised of it is told as it
  // is and as the older message has it.
  await browser.until(app.told("onUserStoppedSpeaking"), "the end of the question");
  await app.wasAnsweredAndLeft(address);
  await calledNoMore(browser, 1);
  const inputs = (await app.tellings("onUserInput")).filter((input) => input.final === true);
  assert.equal(inputs.at(-1)?.text, QUESTION, JSON.stringify(inputs));
  assert.equal(inputs.at(-1)?.input_type, "transcription");
  const transcripts = (await app.tellings("onUserTranscript")).filter((transcript) => transcript.final === true);
  assert.equal(transcripts.at(-1)?.text, QUESTION, JSON.stringify(transcripts));
  // One offer, and where the browser was is said after it, as it
  // finds out: every one of those is taken.
  const asked = await asks(browser);
  assert.deepEqual(
    asked.filter((one) => one.method === "POST").map((one) => [one.path, one.status, one.call, one.restart]),
    [["/api/offer", 200, null, false]],
    JSON.stringify(asked),
  );
  const trickled = asked.filter((one) => one.method === "PATCH");
  assert.ok(trickled.length > 0, JSON.stringify(asked));
  assert.ok(
    trickled.every((one) => one.status === 200 && one.call !== null),
    JSON.stringify(asked),
  );
}

/**
 * A session that is started first, as an application does that has a
 * server start its bot: the call is made under the name it is given.
 * Its network then fails, as the client sees it, and it comes back on
 * another call to the session it was on. It writes there, and is
 * answered.
 *
 * @param {Application} app
 * @param {string} address
 */
async function started(app, address) {
  const { browser } = app;
  await browser.does("window.stock.begin({ mic: false })");
  const begun = `window.stock.client.startBotAndConnect({
    endpoint: ${JSON.stringify(`${address}/start`)},
    requestData: { transport: "webrtc" },
  })`;
  const ready = await app.comes(begun, "a session that is started, and a call to it");
  await app.isReady(ready, "waveport");
  await app.wasGreeted();
  const [session] = await hasSessions(address, 1);
  let asked = await asks(browser);
  const posted = asked.filter((one) => one.method === "POST");
  assert.deepEqual(posted[0], { method: "POST", path: "/start", status: 200, call: null, restart: null });
  const under = /^\/sessions\/([0-9a-f]{32})\/api\/offer$/.exec(posted[1]?.path);
  assert.ok(under !== null && posted[1].status === 200 && posted.length === 2, JSON.stringify(posted));
  // The name is not the session, which stays the daemon's to know.
  assert.notEqual(under[1], session.session);

  // What the client does when its network has failed: it makes another
  // call in the place of the one it names.
  const first = await browser.does("window.stock.transport.pc_id");
  const before = (await app.names()).length;
  await browser.does("void window.stock.transport.attemptReconnection(true)");
  await browser.until(
    `window.peers.length === 2 && window.peers[1].connectionState === "connected" && window.stock.transport.pc_id !== ${JSON.stringify(first)}`,
    "the call in the place of the first",
  );
  asked = await asks(browser);
  const again = asked.filter((one) => one.method === "POST").at(-1);
  assert.deepEqual([again?.path, again?.status, again?.call, again?.restart], [posted[1].path, 200, first, true]);
  // It is on the session it was on, and is still ready there.
  assert.deepEqual(
    (await hasSessions(address, 1)).map((one) => one.session),
    [session.session],
  );
  assert.equal(await browser.does("window.stock.client.state"), "ready");
  // Nothing the agent said is told again: it was said before the call.
  // (No turn was taken before it either, so this does not hold that a
  // turn is not told twice: the daemon's own tests do.)
  await new Promise((resolve) => setTimeout(resolve, 300));
  const since = (await app.names()).slice(before);
  assert.deepEqual(
    since.filter((name) => SAID_BY_AN_AGENT.includes(name)),
    [],
    JSON.stringify(since),
  );

  // What it writes is a turn, told back as what it sent and not as
  // something that was recognised. (The stand-in for the recogniser
  // says its words to whatever it is sent, which here is the silence
  // of a microphone that is off: words in passing are told, and no
  // turn comes of them.)
  await browser.does(`window.stock.client.sendText(${JSON.stringify(WRITTEN)})`);
  await app.wasAnsweredAndLeft(address);
  await calledNoMore(browser, 2);
  const inputs = (await app.tellings("onUserInput")).filter((input) => input.final === true);
  assert.equal(inputs.length, 1, JSON.stringify(inputs));
  assert.equal(inputs[0].text, WRITTEN);
  assert.equal(inputs[0].input_type, "chat");
  assert.equal(typeof inputs[0].msg_id, "string");
  const transcripts = (await app.tellings("onUserTranscript")).filter((transcript) => transcript.final === true);
  assert.deepEqual(transcripts, []);
}

/**
 * A page that was given a client token, as the page of an application
 * is whose own server made the session: it says the token with what it
 * asks, and is on that session. Keys that are pressed there are a turn
 * of keys, as a telephone's are.
 *
 * @param {Application} app
 * @param {string} address
 */
async function pressed(app, address) {
  const { browser } = app;
  const json = { "Content-Type": "application/json" };
  const { session: named, token } = await makes(address);
  await browser.does("window.stock.begin({ mic: false })");
  const offered = `window.stock.client.connect({
    webrtcRequestParams: {
      endpoint: ${JSON.stringify(`${address}/api/offer`)},
      headers: new Headers({ Authorization: ${JSON.stringify(`Bearer ${token}`)} }),
    },
  })`;
  const ready = await app.comes(offered, "a call");
  await app.isReady(ready, "waveport");
  await app.wasGreeted();
  // It is on the session its token was made for, and no other was
  // made. The token was used up by its coming: it starts nothing more.
  const [session] = await hasSessions(address, 1);
  assert.equal(session.session, named);
  const again = await fetch(`${address}/start`, {
    method: "POST",
    headers: { ...json, Authorization: `Bearer ${token}` },
    body: '{"transport":"webrtc"}',
  });
  assert.equal(again.status, 401);
  const followed = follows(address, session.session, '"keys_committed"');
  await browser.does(`window.stock.client.sendDTMF("12#")`);
  // The hash ends what was keyed, and is no part of it.
  const said = await followed;
  assert.match(said, /"kind":"keys_committed"[^\n]*"keys":"12"/);
  await app.wasAnsweredAndLeft(address);
  await calledNoMore(browser, 1);
  // Keys are not words: nothing is told of them as of something said.
  const inputs = (await app.tellings("onUserInput")).filter((input) => input.final === true);
  assert.deepEqual(inputs, []);
}

/**
 * A client that has its bot leave is told that it left, and makes no
 * other call.
 *
 * @param {Application} app
 * @param {string} address
 */
async function dismissed(app, address) {
  const { browser } = app;
  await browser.does("window.stock.begin({ mic: false })");
  const offered = `window.stock.client.connect({
    webrtcRequestParams: { endpoint: ${JSON.stringify(`${address}/api/offer?agent=desk`)} },
  })`;
  const ready = await app.comes(offered, "a call");
  await app.isReady(ready, "waveport");
  await app.wasGreeted();
  await hasSessions(address, 1);
  await browser.does("window.stock.client.disconnectBot()");
  await browser.until(app.told("onDisconnected"), "the end of the call");
  const order = await app.names();
  assert.ok(order.indexOf("onBotDisconnected") >= 0, JSON.stringify(order));
  assert.deepEqual(await app.tellings("onError"), []);
  await hasSessions(address, 0);
  await new Promise((resolve) => setTimeout(resolve, 2_500));
  const posted = (await asks(browser)).filter((one) => one.method === "POST");
  assert.equal(posted.length, 1, JSON.stringify(posted));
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
  console.log(`${CLIENT} ${installed(CLIENT)} with ${TRANSPORT} ${installed(TRANSPORT)}`);
  const folder = await mkdtemp(join(tmpdir(), "waveport-stock-"));
  /** @type {import("../../js/test/support/browser.js").Started | undefined} */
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
    const chrome = new Chrome(program, join(folder, "profile"), question, [
      "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
    ]);
    browser = chrome;
    const app = new Application(chrome, "window.stock");
    chrome.shows = app.shown;
    await chrome.open(KEEPS_WHAT_IS_ASKED);
    chrome.on("Network.requestWillBeSent", ({ request }) => {
      const to = new URL(request.url);
      if (to.hostname !== "127.0.0.1" && to.protocol !== "data:" && to.protocol !== "blob:") {
        elsewhere.push(to.origin);
      }
    });
    await chrome.ask("Network.enable");
    /** @type {[string, () => Promise<void>][]} */
    const steps = [
      ["a call that is spoken", () => spoken(app, address)],
      ["a session that is started, comes back on another call and is written to", () => started(app, address)],
      ["a client token, and keys that are pressed", () => pressed(app, address)],
      ["a bot that is told to leave", () => dismissed(app, address)],
    ];
    for (const [name, step] of steps) {
      if (asked.only !== undefined && !name.includes(asked.only)) {
        continue;
      }
      // Every step is a page of its own, as an application that is
      // opened again is.
      await chrome.goes(`${pages.address}/`);
      assert.equal(await chrome.does("window.stock.speaks"), RTVI);
      const began = Date.now();
      await step();
      console.log(`ok  ${name} (${Date.now() - began} ms)`);
    }
    // Nothing went wrong on the page.
    const wrong = chrome.noted.filter((line) => /^(thrown|error)/.test(line));
    assert.deepEqual(wrong, []);
    if (elsewhere.length > 0) {
      const places = [...new Set(elsewhere)].join(", ");
      console.log(`the client's packages asked ${places}, and were let ask nobody`);
    }
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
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
